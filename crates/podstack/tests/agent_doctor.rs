// SPDX-License-Identifier: GPL-3.0-or-later
//! `podstack agent doctor` deve refletir `ok:false` no exit code.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "podstack-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn base_cmd(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_podstack"));
    cmd.args(args)
        .env_clear()
        .env("HOME", root.join("home"))
        .env("USER", "test")
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"));
    cmd
}

#[test]
fn doctor_exits_nonzero_when_report_not_ok() {
    let dir = TempDir::new("doctor-bad");
    let root = dir.path();
    fs::create_dir_all(root.join("home")).unwrap();
    fs::create_dir_all(root.join("runtime")).unwrap();
    let token_dir = root.join("data/podstack/agent/tokens");
    fs::create_dir_all(&token_dir).unwrap();
    fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
    // Token com modo errado deixa o relatório não saudável.
    let token = token_dir.join("claude-code.token");
    fs::write(&token, "tok\n").unwrap();
    fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();

    let output = base_cmd(root, &["agent", "doctor", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ok"], serde_json::json!(false));

    let text_output = base_cmd(root, &["agent", "doctor"]).output().unwrap();
    assert_eq!(text_output.status.code(), Some(1));
}

#[test]
fn doctor_exits_zero_when_healthy() {
    let dir = TempDir::new("doctor-ok");
    let root = dir.path();
    fs::create_dir_all(root.join("home")).unwrap();
    fs::create_dir_all(root.join("runtime/podstack")).unwrap();
    let token_dir = root.join("data/podstack/agent/tokens");
    fs::create_dir_all(&token_dir).unwrap();
    fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("runtime/podstack/agent.sock"), b"sock").unwrap();

    let output = base_cmd(root, &["agent", "doctor", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ok"], serde_json::json!(true));
}
