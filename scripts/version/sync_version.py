#!/usr/bin/env python3
import argparse
import pathlib
import re


def root_dir() -> pathlib.Path:
    return pathlib.Path(__file__).resolve().parents[2]


def read_version(cargo_toml: pathlib.Path) -> str:
    text = cargo_toml.read_text(encoding="utf-8")
    match = re.search(r'(?m)^version\s*=\s*"([^"]+)"', text)
    if not match:
        raise SystemExit(f"versao nao encontrada em {cargo_toml}")
    return match.group(1).strip()


def sync_appdata(root: pathlib.Path, version: str) -> bool:
    appdata = root / "flatpak" / "io.github.JohnBrenoF.tasmafile.appdata.xml"
    if not appdata.exists():
        return False
    text = appdata.read_text(encoding="utf-8")
    updated, count = re.subn(
        r'<release version="[^"]+"', f'<release version="{version}"', text, count=1
    )
    if count and updated != text:
        appdata.write_text(updated, encoding="utf-8")
        return True
    return False


def sync_lock(root: pathlib.Path, version: str) -> bool:
    lock = root / "Cargo.lock"
    if not lock.exists():
        return False
    text = lock.read_text(encoding="utf-8")
    pattern = re.compile(
        r'(\[\[package\]\]\nname = "tasmafile"\nversion = )"[^"]+"', re.MULTILINE
    )
    updated, count = pattern.subn(rf'\g<1>"{version}"', text, count=1)
    if count and updated != text:
        lock.write_text(updated, encoding="utf-8")
        return True
    return False


def main() -> int:
    parser = argparse.ArgumentParser(description="Sincroniza a versao do app no painel Sobre.")
    parser.add_argument("--check", action="store_true", help="so confere, sem escrever")
    args = parser.parse_args()

    root = root_dir()
    cargo = root / "apps" / "tasmafile" / "Cargo.toml"
    version = read_version(cargo)
    appdata = root / "flatpak" / "io.github.JohnBrenoF.tasmafile.appdata.xml"
    lock = root / "Cargo.lock"
    appdata_ok = appdata.exists() and f'version="{version}"' in appdata.read_text(encoding="utf-8")
    lock_text = lock.read_text(encoding="utf-8") if lock.exists() else ""
    lock_ok = f'name = "tasmafile"\nversion = "{version}"' in lock_text

    if args.check:
        print(f"Cargo: {version}")
        print(f"Appdata: {'ok' if appdata_ok else 'divergente'} (version=\"{version}\")")
        print(f"Cargo.lock: {'ok' if lock_ok else 'divergente'}")
        print(f"Sobre: APP_VERSION via build.rs ({version})")
        return 0 if (appdata_ok and lock_ok) else 1

    changed = []
    if sync_appdata(root, version):
        changed.append("flatpak/io.github.JohnBrenoF.tasmafile.appdata.xml")
    if sync_lock(root, version):
        changed.append("Cargo.lock")
    for path in changed:
        print(f"sincronizado: {path} -> {version}")
    print(f"versao: {version}")
    print("Sobre: APP_VERSION via build.rs (fonte unica no Cargo.toml)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
