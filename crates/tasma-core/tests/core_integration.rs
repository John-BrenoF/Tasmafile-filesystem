use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use tasma_core::archive::extract_archive;
use tasma_core::copy_move::{copy_path, move_into, remove_tree, ConflictPolicy, CopyOptions};
use tasma_core::entry::FolderColorId;
use tasma_core::name_validation::{unique_name_in, validate_name};
use tasma_core::organization::OrganizationStore;
use tasma_core::scanner::scan_dir_sync;
use tasma_core::trash::{
    delete_trashed_permanently, empty_trash, list_trash, move_to_trash, restore,
};
use tasma_core::view::{sort_entries, SortKey, SortParams};

fn tempdir(tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("tasma-core-test-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn cancel() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn scan_lists_entries_including_non_utf8_and_hidden() {
    let dir = tempdir("scan");
    fs::write(dir.join("visivel.txt"), b"x").unwrap();
    fs::write(dir.join(".oculto"), b"x").unwrap();
    let bad = PathBuf::from(std::ffi::OsString::from_vec(vec![b'a', 0xFF, b'b']));
    fs::write(dir.join(&bad), b"x").unwrap();
    fs::create_dir(dir.join("subpasta")).unwrap();

    let mut entries = scan_dir_sync(&dir).unwrap();
    assert_eq!(entries.len(), 4);
    entries.iter_mut().for_each(|e| e.load_metadata());
    let bad_entry = entries
        .iter()
        .find(|e| e.name.as_encoded_bytes() == b"a\xffb")
        .unwrap();
    assert_eq!(bad_entry.display_name(), "a\u{fffd}b");
    assert!(entries.iter().any(|e| e.is_hidden()));
    assert!(entries
        .iter()
        .any(|e| e.kind == tasma_core::EntryKind::Directory));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn copy_tree_recreates_symlink_and_preserves_content() {
    let dir = tempdir("copy");
    let src = dir.join("origem");
    fs::create_dir_all(src.join("pasta")).unwrap();
    fs::write(src.join("pasta/f.txt"), b"conteudo").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("pasta/f.txt", src.join("link-rel")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hostname", src.join("link-abs")).unwrap();

    let dest = dir.join("destino");
    let report = copy_path(&src, &dest, &CopyOptions::default(), &cancel(), &mut |_| {}).unwrap();
    assert!(report.ok(), "failed: {:?}", report.failed);
    assert_eq!(fs::read(dest.join("pasta/f.txt")).unwrap(), b"conteudo");
    #[cfg(unix)]
    {
        let target = fs::read_link(dest.join("link-rel")).unwrap();
        assert_eq!(target, Path::new("pasta/f.txt"));
        assert!(dest
            .join("link-abs")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn move_force_copy_deletes_source_only_after_verify() {
    let dir = tempdir("move");
    let src = dir.join("mover.txt");
    fs::write(&src, b"dados").unwrap();
    let dest_dir = dir.join("dest");
    fs::create_dir(&dest_dir).unwrap();
    let opts = CopyOptions {
        force_copy: true,
        ..Default::default()
    };
    let out = move_into(&src, &dest_dir, &opts, &cancel(), &mut |_| {}).unwrap();
    assert_eq!(fs::read(&out).unwrap(), b"dados");
    assert!(!src.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cancelled_copy_keeps_source_intact() {
    let dir = tempdir("cancel");
    let src = dir.join("grande.bin");
    fs::write(&src, vec![7u8; 3 * 1024 * 1024]).unwrap();
    let cancelled = AtomicBool::new(true);
    let dest = dir.join("copia.bin");
    let res = copy_path(
        &src,
        &dest,
        &CopyOptions::default(),
        &cancelled,
        &mut |_| {},
    );
    assert!(matches!(res, Err(tasma_core::AppError::Cancelled)));
    assert_eq!(fs::metadata(&src).unwrap().len(), 3 * 1024 * 1024);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn trash_move_restore_and_collision() {
    let dir = tempdir("trash");
    let trash_root = dir.join("Trash");
    let work = dir.join("trabalho");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("relatorio.pdf"), b"v1").unwrap();

    move_to_trash(&work.join("relatorio.pdf"), &trash_root).unwrap();
    assert!(!work.join("relatorio.pdf").exists());

    // second file with same name collides -> "relatorio (2).pdf" in files/
    fs::write(work.join("relatorio.pdf"), b"v2").unwrap();
    move_to_trash(&work.join("relatorio.pdf"), &trash_root).unwrap();

    let items = list_trash(&trash_root).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items
        .iter()
        .all(|i| i.original == Some(work.join("relatorio.pdf"))));
    assert!(items.iter().all(|i| i.deleted.is_some()));

    // restore the (2) one: original path free again -> exact name back
    let second = items
        .iter()
        .find(|i| i.entry.display_name().contains("(2)"))
        .unwrap();
    let restored = restore(&trash_root, &second.file_name).unwrap();
    assert_eq!(restored, work.join("relatorio.pdf"));
    assert_eq!(fs::read(&restored).unwrap(), b"v2");
    assert_eq!(list_trash(&trash_root).unwrap().len(), 1);

    // restore where destination is occupied -> (2) name, occupant untouched
    fs::write(work.join("relatorio.pdf"), b"ocupante").unwrap();
    let remaining = list_trash(&trash_root).unwrap().remove(0);
    let restored2 = restore(&trash_root, &remaining.file_name).unwrap();
    assert_eq!(restored2.file_name().unwrap(), "relatorio (2).pdf");
    assert_eq!(fs::read(work.join("relatorio.pdf")).unwrap(), b"ocupante");

    // permanent delete + empty
    move_to_trash(&restored2, &trash_root).unwrap();
    let item = list_trash(&trash_root).unwrap().remove(0);
    delete_trashed_permanently(&trash_root, &item.file_name).unwrap();
    assert!(list_trash(&trash_root).unwrap().is_empty());
    fs::write(work.join("x.txt"), b"x").unwrap();
    move_to_trash(&work.join("x.txt"), &trash_root).unwrap();
    empty_trash(&trash_root).unwrap();
    assert!(list_trash(&trash_root).unwrap().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hostile_zip_cannot_escape_destination() {
    let dir = tempdir("zipslip");
    let zip_path = dir.join("hostil.zip");
    {
        let f = fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        w.start_file("../evil.txt", opts).unwrap();
        w.write_all(b"evil").unwrap();
        w.start_file("/abs.txt", opts).unwrap();
        w.write_all(b"abs").unwrap();
        w.start_file("ok.txt", opts).unwrap();
        w.write_all(b"ok").unwrap();
        // symlink entry pointing outside (S_IFLNK)
        w.add_symlink("link-fora", "/etc", opts).unwrap();
        w.start_file("link-fora/passwd", opts).unwrap();
        w.write_all(b"pwned").unwrap();
        w.finish().unwrap();
    }
    let dest = dir.join("extraido");
    let report = extract_archive(&zip_path, &dest, &cancel(), &mut |_| {}).unwrap();
    assert_eq!(fs::read(dest.join("ok.txt")).unwrap(), b"ok");
    assert!(
        !dir.join("evil.txt").exists(),
        "zip-slip wrote outside dest"
    );
    assert!(!Path::new("/abs.txt").exists());
    assert!(!dest.join("passwd").exists());
    assert!(
        dest.join("link-fora").symlink_metadata().is_err(),
        "external symlink entry must not be created"
    );
    assert!(
        report.skipped_entries.len() >= 3,
        "skipped: {:?}",
        report.skipped_entries
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tar_gz_roundtrip() {
    let dir = tempdir("targz");
    let src = dir.join("src");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.txt"), b"tar conteudo").unwrap();
    let tar_path = dir.join("pacote.tar.gz");
    {
        let f = fs::File::create(&tar_path).unwrap();
        let gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        builder.append_dir_all("raiz", &src).unwrap();
        builder.finish().unwrap();
    }
    let dest = dir.join("destino");
    let report = extract_archive(&tar_path, &dest, &cancel(), &mut |_| {}).unwrap();
    assert_eq!(
        fs::read(dest.join("raiz/sub/a.txt")).unwrap(),
        b"tar conteudo"
    );
    assert!(report.created.len() >= 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn name_validation_rules_and_conflict_naming() {
    use std::ffi::OsStr;
    assert!(validate_name(OsStr::new("")).is_err());
    assert!(validate_name(OsStr::new("..")).is_err());
    assert!(validate_name(OsStr::new("a/b")).is_err());
    // 200 multibyte chars = 400 bytes > 255 must fail (bytes, not chars)
    let long = "é".repeat(200);
    assert!(validate_name(OsStr::new(&long)).is_err());
    assert!(validate_name(OsStr::new("-rf")).is_ok());
    assert!(validate_name(OsStr::new("arquivo (2).txt")).is_ok());

    let dir = tempdir("names");
    fs::write(dir.join("backup.tar.gz"), b"x").unwrap();
    assert_eq!(unique_name_in(&dir, "backup.tar.gz"), "backup (2).tar.gz");
    fs::write(dir.join("backup (2).tar.gz"), b"x").unwrap();
    assert_eq!(unique_name_in(&dir, "backup.tar.gz"), "backup (3).tar.gz");
    assert_eq!(unique_name_in(&dir, "livre.txt"), "livre.txt");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn conflict_policy_rename_automatic_on_copy() {
    let dir = tempdir("conflict");
    let a = dir.join("a");
    let b = dir.join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(a.join("f.txt"), b"novo").unwrap();
    fs::write(b.join("f.txt"), b"antigo").unwrap();
    let opts = CopyOptions {
        conflict: ConflictPolicy::RenameAutomatic,
        ..Default::default()
    };
    let out = move_into(&a.join("f.txt"), &b, &opts, &cancel(), &mut |_| {}).unwrap();
    assert_eq!(out.file_name().unwrap(), "f (2).txt");
    assert_eq!(fs::read(b.join("f.txt")).unwrap(), b"antigo");
    assert_eq!(fs::read(&out).unwrap(), b"novo");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn organization_colors_tags_pins_and_remap() {
    let dir = tempdir("org");
    let store_path = dir.join("organizacao.json");
    let mut store = OrganizationStore::load(&store_path);
    let proj = dir.join("Projetos");
    let sub = proj.join("app");
    store.set_color(&sub, Some(FolderColorId::Blue), Some((10, 20)));
    assert_eq!(
        store.color_for(&sub, Some((10, 20))),
        Some(FolderColorId::Blue)
    );
    // recreated folder at same path with different inode loses the color
    assert_eq!(store.color_for(&sub, Some((10, 99))), None);

    let tag = store.add_tag("cliente-x", None);
    store.add_tag_to(&proj.join("contrato.pdf"), tag.id);
    assert!(store.pin(&proj, Some((10, 11))));
    assert!(
        !store.pin(&proj, Some((10, 11))),
        "duplicate pin must be a no-op"
    );

    store.remap_prefix(&proj, &dir.join("Movidos"));
    assert_eq!(
        store.color_for(&dir.join("Movidos/app"), Some((10, 20))),
        Some(FolderColorId::Blue)
    );
    assert_eq!(
        store.tags_for(&dir.join("Movidos/contrato.pdf")),
        vec![tag.id]
    );
    assert!(store.is_pinned(&dir.join("Movidos")));

    store.save_atomic(&store_path).unwrap();
    let loaded = OrganizationStore::load(&store_path);
    assert_eq!(
        loaded.color_for(&dir.join("Movidos/app"), Some((10, 20))),
        Some(FolderColorId::Blue)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sorting_folders_first_and_selection_by_path() {
    let dir = tempdir("sort");
    fs::write(dir.join("b.txt"), b"12345").unwrap();
    fs::write(dir.join("a.txt"), b"1").unwrap();
    fs::create_dir(dir.join("pasta")).unwrap();
    let mut entries = scan_dir_sync(&dir).unwrap();
    entries.iter_mut().for_each(|e| e.load_metadata());
    sort_entries(&mut entries, SortParams::default());
    assert_eq!(entries[0].kind, tasma_core::EntryKind::Directory);
    assert_eq!(entries[0].name, "pasta");
    sort_entries(
        &mut entries,
        SortParams {
            key: SortKey::Size,
            ascending: false,
            folders_first: false,
        },
    );
    assert_eq!(entries[0].name, "b.txt");

    // selection survives reordering because identity is the path
    let mut sel = tasma_core::SelectionState::default();
    let visible: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
    sel.select_only(dir.join("b.txt"));
    sort_entries(&mut entries, SortParams::default());
    assert!(sel.selected.contains(&dir.join("b.txt")));
    let visible2: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
    sel.select_range(&visible2, &dir.join("a.txt"));
    assert_eq!(
        sel.len(),
        2,
        "range anchor..target in visual order (pasta, a.txt, b.txt)"
    );
    let _ = visible;
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn remove_tree_handles_nested_and_readonly_dir() {
    let dir = tempdir("rm");
    let tree = dir.join("arvore");
    fs::create_dir_all(tree.join("sub")).unwrap();
    fs::write(tree.join("sub/f.txt"), b"x").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(tree.join("sub"), fs::Permissions::from_mode(0o555)).unwrap();
    }
    let report = remove_tree(&tree, &cancel(), &mut |_| {}).unwrap();
    assert!(report.failed.is_empty(), "failed: {:?}", report.failed);
    assert!(!tree.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compress_zip_roundtrip_preserves_tree_and_symlink() {
    let dir = tempdir("zipout");
    let src = dir.join("pasta");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.txt"), b"alice").unwrap();
    fs::write(src.join("b.txt"), b"bob").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("b.txt", src.join("atalho")).unwrap();

    let dest = dir.join("saida.zip");
    let report = tasma_core::archive::compress::compress_paths(
        std::slice::from_ref(&src),
        &dest,
        tasma_core::archive::ArchiveFormat::Zip,
        &cancel(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.failed.is_empty(), "failed: {:?}", report.failed);
    assert!(dest.exists());

    let out = dir.join("extraido");
    let extracted = extract_archive(&dest, &out, &cancel(), &mut |_| {}).unwrap();
    assert_eq!(fs::read(out.join("pasta/sub/a.txt")).unwrap(), b"alice");
    assert_eq!(fs::read(out.join("pasta/b.txt")).unwrap(), b"bob");
    #[cfg(unix)]
    {
        let link = out.join("pasta/atalho");
        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(fs::read_link(&link).unwrap(), std::path::Path::new("b.txt"));
    }
    assert!(extracted.created.len() >= 3);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compress_tar_gz_roundtrip() {
    let dir = tempdir("tarout");
    let src = dir.join("projeto");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(src.join("src/main.rs"), b"fn main(){}").unwrap();

    let dest = dir.join("projeto.tar.gz");
    let report = tasma_core::archive::compress::compress_paths(
        std::slice::from_ref(&src),
        &dest,
        tasma_core::archive::ArchiveFormat::TarGz,
        &cancel(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.failed.is_empty(), "failed: {:?}", report.failed);
    assert!(dest.exists() && fs::metadata(&dest).unwrap().len() > 0);

    let out = dir.join("extraido");
    extract_archive(&dest, &out, &cancel(), &mut |_| {}).unwrap();
    assert_eq!(
        fs::read(out.join("projeto/src/main.rs")).unwrap(),
        b"fn main(){}"
    );
    let _ = fs::remove_dir_all(&dir);
}
