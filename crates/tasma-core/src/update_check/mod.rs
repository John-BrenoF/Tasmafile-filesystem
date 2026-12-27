use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

pub const SCRIPT: &str = include_str!("check_update.py");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    UpToDate,
    UpdateAvailable,
    Snoozed,
    DismissedToday,
    Opened,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub state: UpdateState,
    #[serde(default)]
    pub current_version: String,
    #[serde(default)]
    pub latest_version: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub snooze_until: String,
    #[serde(default)]
    pub dismissed_until: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub actions: Vec<String>,
}

impl UpdateStatus {
    pub fn unavailable(error: impl Into<String>) -> Self {
        Self {
            state: UpdateState::Unavailable,
            current_version: String::new(),
            latest_version: String::new(),
            url: String::new(),
            snooze_until: String::new(),
            dismissed_until: String::new(),
            error: error.into(),
            actions: Vec::new(),
        }
    }

    pub fn has(&self, action: &str) -> bool {
        self.actions.iter().any(|a| a == action)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateAction {
    Open,
    Snooze,
    DismissToday,
    Check,
}

impl UpdateAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            UpdateAction::Open => "open",
            UpdateAction::Snooze => "snooze",
            UpdateAction::DismissToday => "dismiss-today",
            UpdateAction::Check => "check",
        }
    }
}

pub struct UpdateChecker {
    repo: String,
    current_version: String,
    script_path: PathBuf,
    state_file: PathBuf,
}

impl UpdateChecker {
    pub fn new(repo: impl Into<String>, current_version: impl Into<String>) -> Self {
        let state_file = default_state_file();
        let script_path = write_script().unwrap_or_else(|_| PathBuf::from("check_update.py"));
        Self {
            repo: repo.into(),
            current_version: current_version.into(),
            script_path,
            state_file,
        }
    }

    pub fn with_paths(
        repo: impl Into<String>,
        current_version: impl Into<String>,
        script_path: PathBuf,
        state_file: PathBuf,
    ) -> Self {
        Self {
            repo: repo.into(),
            current_version: current_version.into(),
            script_path,
            state_file,
        }
    }

    pub fn check(&self) -> UpdateStatus {
        if let Ok(text) = std::fs::read_to_string(&self.state_file) {
            if text.contains("\"snooze_until\":\"snooze-24h\"")
                || text.contains("\"dismissed_until\":\"end-of-day\"")
            {
                if let Ok(s) = serde_json::from_str::<UpdateStatus>(&text) {
                    if s.state == UpdateState::Snoozed || s.state == UpdateState::DismissedToday {
                        return s;
                    }
                }
            }
        }
        self.run(&["check"])
    }

    pub fn apply(&self, action: UpdateAction) -> UpdateStatus {
        self.run(&[action.as_str()])
    }

    fn run_without_python(&self, extra: &[&str]) -> Option<UpdateStatus> {
        let is_snooze = extra.contains(&"snooze");
        let is_dismiss = extra.contains(&"dismiss-today");
        if !is_snooze && !is_dismiss {
            return None;
        }
        let until = if is_snooze {
            "snooze-24h".to_string()
        } else {
            "end-of-day".to_string()
        };
        let mut status = UpdateStatus {
            state: if is_snooze {
                UpdateState::Snoozed
            } else {
                UpdateState::DismissedToday
            },
            current_version: self.current_version.clone(),
            latest_version: String::new(),
            url: String::new(),
            snooze_until: if is_snooze {
                until.clone()
            } else {
                String::new()
            },
            dismissed_until: if is_dismiss { until } else { String::new() },
            error: String::new(),
            actions: vec!["check".to_string()],
        };
        status.error.clear();
        let payload = serde_json::to_string(&status).ok()?;
        if let Some(parent) = self.state_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.state_file, payload);
        Some(status)
    }

    fn cached_status(&self) -> Option<UpdateStatus> {
        let text = std::fs::read_to_string(&self.state_file).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let latest = value.get("latest_version")?.as_str()?.trim();
        let url = value
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if latest.is_empty() {
            return None;
        }
        let available = version_gt(latest, &self.current_version);
        Some(UpdateStatus {
            state: if available {
                UpdateState::UpdateAvailable
            } else {
                UpdateState::UpToDate
            },
            current_version: self.current_version.clone(),
            latest_version: latest.to_string(),
            url: url.to_string(),
            snooze_until: value
                .get("snooze_until")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            dismissed_until: value
                .get("dismissed_until")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            error: String::new(),
            actions: if available {
                vec![
                    "open".to_string(),
                    "snooze".to_string(),
                    "dismiss-today".to_string(),
                    "check".to_string(),
                ]
            } else {
                Vec::new()
            },
        })
    }

    fn run_curl_fast(&self) -> Option<UpdateStatus> {
        if self.repo.trim().is_empty() || self.current_version.trim().is_empty() {
            return None;
        }
        let url = format!(
            "https://api.github.com/repos/{}/releases/latest",
            self.repo.trim().trim_matches('/')
        );
        let out = Command::new("curl")
            .args([
                "-s",
                "--fail",
                "--max-time",
                "2",
                "-H",
                "Accept: application/vnd.github+json",
                "-H",
                "User-Agent: tasmafile-update-check",
                &url,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let body = String::from_utf8_lossy(&out.stdout).into_owned();
        let value: serde_json::Value = serde_json::from_str(&body).ok()?;
        let latest_version = value.get("tag_name")?.as_str()?.trim().to_string();
        let url = value
            .get("html_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let available = version_gt(&latest_version, &self.current_version);
        Some(UpdateStatus {
            state: if available {
                UpdateState::UpdateAvailable
            } else {
                UpdateState::UpToDate
            },
            current_version: self.current_version.clone(),
            latest_version,
            url,
            snooze_until: String::new(),
            dismissed_until: String::new(),
            error: String::new(),
            actions: if available {
                vec![
                    "open".to_string(),
                    "snooze".to_string(),
                    "dismiss-today".to_string(),
                    "check".to_string(),
                ]
            } else {
                Vec::new()
            },
        })
    }

    fn persist_curl_status(&self, status: &UpdateStatus) -> std::io::Result<()> {
        if let Some(parent) = self.state_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut minimal = status.clone();
        minimal.actions.clear();
        minimal.error.clear();
        if minimal.state != UpdateState::UpdateAvailable {
            minimal.latest_version.clear();
            minimal.url.clear();
        }
        let text = serde_json::to_string_pretty(&minimal)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&self.state_file, text)
    }

    fn run(&self, extra: &[&str]) -> UpdateStatus {
        if extra.contains(&"check") {
            if let Some(cached) = self.cached_status() {
                return cached;
            }
        }
        if extra.contains(&"snooze") || extra.contains(&"dismiss-today") {
            if let Some(s) = self.run_without_python(extra) {
                return s;
            }
        }
        if extra.contains(&"check") {
            if let Some(status) = self.run_curl_fast() {
                let _ = self.persist_curl_status(&status);
                return status;
            }
        }
        let python = match find_python() {
            Some(p) => p,
            None => return UpdateStatus::unavailable("python3 nao encontrado"),
        };
        let mut cmd = Command::new(&python);
        cmd.arg(&self.script_path)
            .arg("--repo")
            .arg(&self.repo)
            .arg("--current-version")
            .arg(&self.current_version)
            .arg("--state-file")
            .arg(&self.state_file)
            .arg("--action")
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = match cmd.output() {
            Ok(o) => o,
            Err(e) => return UpdateStatus::unavailable(format!("falha ao executar python: {e}")),
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return UpdateStatus::unavailable(if err.is_empty() {
                "verificacao de atualizacao falhou".to_string()
            } else {
                err
            });
        }
        let text = String::from_utf8_lossy(&out.stdout);
        match serde_json::from_str::<UpdateStatus>(text.trim()) {
            Ok(s) => s,
            Err(e) => UpdateStatus::unavailable(format!("resposta invalida do verificador: {e}")),
        }
    }
}

fn version_gt(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split('.')
            .map(|part| {
                let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u64>().unwrap_or(0)
            })
            .collect()
    };
    let (mut va, mut vb) = (parse(a), parse(b));
    let len = va.len().max(vb.len());
    va.resize(len, 0);
    vb.resize(len, 0);
    va > vb
}

fn find_python() -> Option<PathBuf> {
    for cand in ["python3", "python"] {
        if let Ok(out) = Command::new(cand).arg("--version").output() {
            if out.status.success() {
                return Some(PathBuf::from(cand));
            }
        }
    }
    None
}

fn default_state_file() -> PathBuf {
    if let Some(state) = std::env::var_os("XDG_STATE_HOME") {
        if !state.is_empty() {
            return PathBuf::from(state)
                .join("tasmafile")
                .join("update-check.json");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("tasmafile")
            .join("update-check.json");
    }
    PathBuf::from("update-check.json")
}

fn write_script() -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("tasmafile-update-check");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("check_update.py");
    std::fs::write(&path, SCRIPT)?;
    Ok(path)
}

pub fn repo_from_remote_url(url: &str) -> String {
    let u = url.trim();
    let marker = "github.com/";
    let Some(start) = u.find(marker) else {
        return String::new();
    };
    let rest = &u[start + marker.len()..];
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
        format!("{}/{}", parts[0], parts[1])
    } else {
        String::new()
    }
}

pub fn current_repo() -> String {
    if let Ok(url) = std::env::var("TASMAFILE_GITHUB_REPO") {
        let v = url
            .trim()
            .trim_start_matches("https://github.com/")
            .to_string();
        if v.contains('/') {
            return v;
        }
    }
    let out = Command::new("git")
        .args(["config", "--get", "remote.origin.url"])
        .output();
    match out {
        Ok(o) if o.status.success() => repo_from_remote_url(&String::from_utf8_lossy(&o.stdout)),
        _ => String::new(),
    }
}
