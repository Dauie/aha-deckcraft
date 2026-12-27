//! The standalone CLI serves headless MCP, without launcher consent or inherited control.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NO_OPTIONS: &str = "Launcher, control and profile options are not supported in this edition.";

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dc-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `args` in `dir` with an agent's first two messages waiting on stdin, the second of which saves a
/// presentation to `dir`. The process fails with `code` and `why`, answers nothing and writes nothing.
fn refused(dir: &Path, args: &[&str], code: i32, why: &str) {
    let mut child = Command::new(crate::deckcraft_cli())
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        let save = serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "save_presentation", "arguments": {"path": dir.join("saved.deckcraft")}}});
        // The process may be gone already: it does not wait for a message.
        let _ = writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18"}}}}"#);
        let _ = writeln!(stdin, "{save}");
    }
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(code), "{args:?}: {err}");
    assert!(err.contains(why), "{args:?}: {err}");
    assert!(out.stdout.is_empty(), "{args:?} answered: {}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0, "{args:?} wrote a file");
}

#[test]
fn mcp_works_headless_without_an_upstream_profile() {
    let dir = tmpdir("mcp-headless");
    let mut child = Command::new(crate::deckcraft_cli()).current_dir(&dir)
        .args(["mcp", "--headless"]).env("AHA_LIMELIGHT_CONFIG_DIR", "").env("DECKCRAFT_CONFIG_DIR", "missing")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18"}}}}"#).unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["id"], 1);
    assert!(answer["result"].is_object());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    refused(&dir, &["app", "slide.new"], 1, "Use an explicit mcp --connect");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_control_of_a_running_app_is_refused() {
    let dir = tmpdir("no-control");
    refused(&dir, &["mcp", "--connect=example.invalid:7979"], 1, "loopback address");
    refused(&dir, &["mcp", "--connect", "7979", "--automation-read-root", "."], 1, "cannot be combined");
    for args in [
        &["mcp", "--when-closed", "launch"][..],
        &["mcp", "--when-closed=error", "--sample"],
        &["app", "--control-token", "x", "slide.new"],
        &["app", "--control-token-file=token", "slide.new"],
    ] {
        refused(&dir, args, 2, NO_OPTIONS);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Settings of a launcher or a control channel in the environment are refused, whatever the command.
#[test]
fn inherited_control_settings_are_refused() {
    for name in ["DECKCRAFT_CONTROL_PORT", "DECKCRAFT_AUTOMATION_READ_ROOT", "AHA_LIMELIGHT_PROFILE_ROOT"] {
        let out = Command::new(crate::deckcraft_cli()).env(name, "7979").arg("--version").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{name}: {err}");
        assert!(err.contains(NO_OPTIONS) && out.stdout.is_empty(), "{name}: {err}");
    }
}
