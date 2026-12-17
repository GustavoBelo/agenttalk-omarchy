use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_agenttalk-overlay")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "agenttalk-omarchy-it-{}-{nanos}-{label}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn simulated_session_emits_full_lifecycle() {
    let output = Command::new(bin_path())
        .args([
            "--run",
            "--simulate",
            "--sim-step-ms",
            "60",
            "--sim-cycles",
            "1",
            "--no-duck",
        ])
        .output()
        .expect("run agenttalk-overlay --run --simulate");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    let states: Vec<String> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let val: serde_json::Value = serde_json::from_str(line).unwrap();
            val["state"].as_str().map(str::to_string)
        })
        .collect();

    assert_eq!(
        states,
        vec!["starting", "listening", "processing", "speaking", "closing"]
    );
}

#[test]
fn browser_helper_allows_https_and_rejects_http() {
    let ok = Command::new(bin_path())
        .args(["--browser", "https://auth.example.invalid/device"])
        .output()
        .unwrap();
    assert!(ok.status.success());
    let stdout = String::from_utf8(ok.stdout).unwrap();
    assert_eq!(
        stdout.trim(),
        "AGENTTALK_OVERLAY_AUTH https://auth.example.invalid/device"
    );

    let bad = Command::new(bin_path())
        .args(["--browser", "http://auth.example.invalid/device"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
}

#[test]
fn reversible_install_and_uninstall_scripts_work_without_python() {
    let tmp = unique_temp_dir("install");
    let hypr_dir = tmp.join(".config").join("hypr");
    fs::create_dir_all(&hypr_dir).unwrap();
    let bindings = hypr_dir.join("bindings.lua");
    let original = "o.bind(\"SUPER + E\", \"Existing\", \"existing-cmd --toggle\")\n";
    fs::write(&bindings, original).unwrap();

    let install_script = repo_root().join("scripts").join("install-omarchy.sh");
    let uninstall_script = repo_root().join("scripts").join("uninstall-omarchy.sh");

    let run_script = |script: &Path, extra_args: &[&str]| {
        Command::new(script)
            .args(extra_args)
            .env("HOME", &tmp)
            .env("XDG_CONFIG_HOME", tmp.join(".config"))
            .env("XDG_DATA_HOME", tmp.join(".local/share"))
            .env("XDG_BIN_HOME", tmp.join(".local/bin"))
            .env("AGENTTALK_OVERLAY_BIN_SRC", bin_path())
            .env_remove("AGENTTALK_HYPR_BINDINGS")
            .output()
            .unwrap()
    };

    // Without --replace-existing, conflicting binding must fail safely.
    let conflict = run_script(&install_script, &["--bind-key"]);
    assert!(!conflict.status.success());
    assert_eq!(fs::read_to_string(&bindings).unwrap(), original);

    // With --replace-existing, installs binary + QML and updates bindings reversibly.
    let install = run_script(
        &install_script,
        &["--bind-key", "--replace-existing", "--simulate"],
    );
    assert!(
        install.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&install.stderr)
    );
    assert!(tmp.join(".local/bin/agenttalk-overlay").is_symlink());
    assert!(
        tmp.join(".local/share/agenttalk-omarchy/overlay/shell.qml")
            .is_file()
    );
    let updated = fs::read_to_string(&bindings).unwrap();
    assert!(updated.contains("-- >>> agenttalk-omarchy >>>"));
    assert!(updated.contains("-- [agenttalk-omarchy-replaced] "));

    // Uninstall restores bindings.lua verbatim and removes installed files.
    let uninstall = run_script(&uninstall_script, &[]);
    assert!(
        uninstall.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&uninstall.stderr)
    );
    assert!(!tmp.join(".local/bin/agenttalk-overlay").exists());
    assert!(!tmp.join(".local/share/agenttalk-omarchy").exists());
    assert_eq!(fs::read_to_string(&bindings).unwrap(), original);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn simulation_forwards_engine_and_worker_transitions() {
    let output = Command::new(bin_path())
        .args([
            "--run",
            "--simulate",
            "--sim-step-ms",
            "50",
            "--sim-cycles",
            "2",
            "--no-duck",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let events: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .filter(|event: &serde_json::Value| event["type"] == "meta")
        .collect();
    assert!(
        events
            .iter()
            .any(|e| e["engine"] == "gemini-live" && e["gemini_credit_remaining_usd"] == 1.25)
    );
    assert!(events.iter().any(|e| e["engine"] == "gpt-live-subscription"
        && e["fallback_reason"] == "gemini_credit_cap_reached"));
    assert!(
        events
            .iter()
            .any(|e| e["engine"] == "local-cascade" && e["stt_worker"] == "omarchy")
    );
    assert!(
        events
            .iter()
            .any(|e| e["engine"] == "local-cascade" && e["stt_worker"] == "mac")
    );
}

#[test]
fn session_sends_live_controls_to_voice_stdin() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;

    let dir = unique_temp_dir("control");
    let script = dir.join("voice.sh");
    let received = dir.join("received.jsonl");
    fs::write(&script, "#!/bin/sh\nIFS= read -r command\nprintf '%s\\n' \"$command\" > \"$CONTROL_CAPTURE\"\nprintf '%s\\n' '{\"type\":\"state\",\"state\":\"closing\"}'\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    let mut session = Command::new(bin_path())
        .args([
            "--run",
            "--no-duck",
            "--voice-cmd",
            script.to_str().unwrap(),
        ])
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("CONTROL_CAPTURE", &received)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    session
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"type\":\"cmd\",\"action\":\"set_engine\",\"value\":\"gemini-live\"}\n")
        .unwrap();
    assert!(session.wait_with_output().unwrap().status.success());
    let command: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(received).unwrap()).unwrap();
    assert_eq!(command["action"], "set_engine");
    assert_eq!(command["value"], "gemini-live");
    let config: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("config/agenttalk/voice.json")).unwrap())
            .unwrap();
    assert_eq!(config["voice"]["engine_preference"], "gemini-live");
    fs::remove_dir_all(dir).unwrap();
}
