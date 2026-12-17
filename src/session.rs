//! Overlay controller, Quickshell IPC wrapper, and voice session runner.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::ducking::{AudioDucking, DEFAULT_APP_ID, DEFAULT_DUCK_FACTOR};
use crate::protocol::{
    ControlCommand, OverlayState, StateEvent, is_allowed_auth_url, parse_event_line,
    parse_meta_line,
};

pub const AUTH_MARKER: &str = "AGENTTALK_OVERLAY_AUTH ";

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_stop_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub simulate: bool,
    pub sim_step_ms: Option<u64>,
    pub sim_cycles: Option<u64>,
    pub voice_cmd: Option<String>,
    pub app_id: String,
    pub duck_factor: f64,
    pub no_duck: bool,
}

impl Default for SessionConfig {
    fn default() -> Self {
        let app_id = env::var("AGENTTALK_APP_ID").unwrap_or_else(|_| DEFAULT_APP_ID.to_string());
        let duck_factor = env::var("AGENTTALK_DUCK_FACTOR")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(DEFAULT_DUCK_FACTOR);
        let no_duck = env::var("AGENTTALK_NO_DUCK").ok().as_deref() == Some("1");
        Self {
            simulate: false,
            sim_step_ms: None,
            sim_cycles: None,
            voice_cmd: None,
            app_id,
            duck_factor,
            no_duck,
        }
    }
}

pub fn emit_event(event: &StateEvent) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{}", event.to_jsonl());
    let _ = out.flush();
}

/// Split a shell-like command string honoring single quotes, double quotes, and escapes.
pub fn shell_split(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_token = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            has_token = true;
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => escaped = true,
                _ => current.push(ch),
            }
            has_token = true;
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                has_token = true;
            }
            '\'' => {
                in_single = true;
                has_token = true;
            }
            '"' => {
                in_double = true;
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            _ => {
                current.push(ch);
                has_token = true;
            }
        }
    }

    if escaped || in_single || in_double {
        return Err("Unterminated quote or escape in voice command".to_string());
    }
    if has_token {
        args.push(current);
    }
    Ok(args)
}

fn shell_quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '%' | '=')
        })
    {
        return arg.to_string();
    }
    format!("'{}'", arg.replace('\'', "'\"'\"'"))
}

pub fn resolve_shell_qml() -> Result<PathBuf, String> {
    if let Ok(root) = env::var("AGENTTALK_OMARCHY_ROOT") {
        let candidate = PathBuf::from(root).join("overlay").join("shell.qml");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    if let Ok(exe) = env::current_exe() {
        let canonical = exe.canonicalize().unwrap_or(exe);
        for ancestor in canonical.ancestors().skip(1).take(3) {
            let candidate = ancestor.join("overlay").join("shell.qml");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    if let Ok(data_home) = env::var("XDG_DATA_HOME") {
        let candidate = PathBuf::from(data_home)
            .join("agenttalk-omarchy")
            .join("overlay")
            .join("shell.qml");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    if let Ok(home) = env::var("HOME") {
        let candidate = PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("agenttalk-omarchy")
            .join("overlay")
            .join("shell.qml");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    let cwd_candidate = Path::new("overlay").join("shell.qml");
    if cwd_candidate.is_file() {
        return Ok(cwd_candidate.canonicalize().unwrap_or(cwd_candidate));
    }

    Err("Could not locate overlay/shell.qml. Set AGENTTALK_OMARCHY_ROOT.".to_string())
}

pub fn build_voice_command(config: &SessionConfig) -> Result<Vec<String>, String> {
    let simulate = config.simulate || env::var("AGENTTALK_SIMULATE").ok().as_deref() == Some("1");
    if simulate {
        let exe =
            env::current_exe().map_err(|e| format!("Failed to resolve current executable: {e}"))?;
        let mut cmd = vec![
            exe.to_string_lossy().into_owned(),
            "--simulate-engine".to_string(),
            "--events".to_string(),
            "jsonl".to_string(),
        ];
        if let Some(step_ms) = config.sim_step_ms {
            cmd.push("--sim-step-ms".to_string());
            cmd.push(step_ms.to_string());
        }
        if let Some(cycles) = config.sim_cycles {
            cmd.push("--sim-cycles".to_string());
            cmd.push(cycles.to_string());
        }
        return Ok(cmd);
    }

    let raw_cmd = config
        .voice_cmd
        .clone()
        .or_else(|| env::var("AGENTTALK_VOICE_CMD").ok())
        .unwrap_or_else(|| "agenttalk-voice --events jsonl".to_string());
    let parts = shell_split(&raw_cmd)?;
    if parts.is_empty() {
        return Err("Voice command is empty".to_string());
    }
    Ok(parts)
}

pub fn run_browser_helper(url: &str) -> i32 {
    let allowed_host = env::var("AGENTTALK_AUTH_HOST").ok();
    if !is_allowed_auth_url(url, allowed_host.as_deref()) {
        return 1;
    }
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{AUTH_MARKER}{}", url.trim());
    let _ = out.flush();
    0
}

fn terminate_process_group(child: &mut Child, pgid: i32) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    // SAFETY: pgid is the child's own session/process group created via setsid().
    unsafe {
        libc::killpg(pgid, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    // SAFETY: force-kill remaining processes in the child's process group after timeout.
    unsafe {
        libc::killpg(pgid, libc::SIGKILL);
    }
    let _ = child.wait();
}

fn voice_config_path() -> Result<PathBuf, String> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(dir).join("agenttalk/voice.json"));
    }
    env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".config/agenttalk/voice.json"))
        .ok_or_else(|| "HOME is not set".to_string())
}

fn update_voice_config(path: &Path, command: &ControlCommand) -> Result<(), String> {
    let mut config: serde_json::Value = match fs::read(path) {
        Ok(contents) => {
            serde_json::from_slice(&contents).map_err(|e| format!("Invalid voice config: {e}"))?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(format!("Cannot read voice config: {e}")),
    };
    let (section, key) = match command.action.as_str() {
        "set_stt_location" => ("stt", "location"),
        "set_engine" => ("voice", "engine_preference"),
        _ => return Err("Invalid command".into()),
    };
    let object = config
        .as_object_mut()
        .ok_or("Voice config must be an object")?;
    let group = object
        .entry(section)
        .or_insert_with(|| serde_json::json!({}));
    group
        .as_object_mut()
        .ok_or("Voice config section must be an object")?
        .insert(key.into(), command.value.clone().into());
    let target_path = if path.is_symlink() {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let dir = target_path.parent().ok_or("Invalid voice config path")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mode = fs::metadata(&target_path)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(0o600);
    let contents = serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?;
    static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..100 {
        let temp = dir.join(format!(
            ".voice.json.{}.{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&temp)
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        };
        let result = (|| -> io::Result<()> {
            file.set_permissions(fs::Permissions::from_mode(mode))?;
            file.write_all(&contents)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::rename(&temp, &target_path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result.map_err(|e| format!("Cannot update voice config: {e}"));
    }
    Err("Cannot create temporary voice config".into())
}

fn forward_controls(reader: impl BufRead, mut writer: impl Write, config_path: &Path) {
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let Some(command) = ControlCommand::parse(&line) else {
            continue;
        };
        if let Err(error) = update_voice_config(config_path, &command) {
            eprintln!("AgentTalk config persist failed: {error}");
        }
        if let Err(error) = command.write_jsonl(&mut writer) {
            eprintln!("AgentTalk control forward failed: {error}");
        }
    }
}

pub fn run_session(config: &SessionConfig) -> i32 {
    STOP_REQUESTED.store(false, Ordering::SeqCst);
    // SAFETY: handle_stop_signal only performs an async-signal-safe atomic store.
    unsafe {
        libc::signal(
            libc::SIGTERM,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGHUP,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
    }

    let voice_cmd = match build_voice_command(config) {
        Ok(cmd) => cmd,
        Err(err) => {
            emit_event(&StateEvent::new(OverlayState::Error).with_message(err));
            return 1;
        }
    };

    let exe_str = env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "agenttalk-overlay".to_string());
    let browser_hook = format!("{} --browser %s", shell_quote(&exe_str));

    let mut command = Command::new(&voice_cmd[0]);
    command
        .args(&voice_cmd[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("BROWSER", browser_hook)
        .env("PULSE_PROP", format!("application.id={}", config.app_id));

    // SAFETY: setsid() is async-signal-safe and isolates the child in its own process group.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            emit_event(&StateEvent::new(OverlayState::Error).with_message(format!(
                "Voice command not found: {}. Set AGENTTALK_VOICE_CMD or use --simulate.",
                voice_cmd[0]
            )));
            return 1;
        }
        Err(err) => {
            emit_event(&StateEvent::new(OverlayState::Error).with_message(format!(
                "Failed to start voice command {}: {err}",
                voice_cmd[0]
            )));
            return 1;
        }
    };

    let child_stdin = child.stdin.take().expect("child stdin was piped");
    match voice_config_path() {
        Ok(path) => {
            thread::spawn(move || forward_controls(io::stdin().lock(), child_stdin, &path));
        }
        Err(error) => eprintln!("AgentTalk control unavailable: {error}"),
    }
    let child_pgid = child.id() as i32;
    let stdout = child.stdout.take().expect("child stdout was piped");

    let (tx, rx) = mpsc::channel::<Option<String>>();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(text) => {
                    if tx.send(Some(text)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
    });

    let node_prefixes: Vec<String> = env::var("AGENTTALK_AUDIO_NODE_PREFIXES")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let mut ducking = AudioDucking::new(
        child_pgid,
        config.app_id.clone(),
        if config.no_duck {
            1.0
        } else {
            config.duck_factor
        },
        node_prefixes,
    );

    let allowed_host = env::var("AGENTTALK_AUTH_HOST").ok();
    let mut last_state = OverlayState::Starting;
    let mut last_error: Option<String> = None;
    let mut ducking_active = false;

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        if ducking_active {
            ducking.lower();
        }
        let line = match rx.recv_timeout(Duration::from_millis(350)) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };

        if let Some(raw_url) = line.strip_prefix(AUTH_MARKER) {
            let url = raw_url.trim();
            if is_allowed_auth_url(url, allowed_host.as_deref()) {
                last_state = OverlayState::Authorize;
                emit_event(&StateEvent::new(OverlayState::Authorize).with_url(url));
            }
            continue;
        }

        if let Some(meta) = parse_meta_line(&line) {
            if let Ok(json) = serde_json::to_string(&meta) {
                println!("{json}");
            }
            continue;
        }
        let Some(event) = parse_event_line(&line) else {
            continue;
        };

        last_state = event.state;
        match event.state {
            OverlayState::Listening => ducking_active = true,
            OverlayState::Closing | OverlayState::Error => ducking_active = false,
            _ => {}
        }
        if event.state == OverlayState::Error
            && let Some(ref msg) = event.message
        {
            last_error = Some(msg.clone());
        }
        emit_event(&event);
    }

    terminate_process_group(&mut child, child_pgid);
    ducking.restore();

    let stopped = STOP_REQUESTED.load(Ordering::SeqCst);
    if !stopped && !matches!(last_state, OverlayState::Closing | OverlayState::Error) {
        let code = child
            .try_wait()
            .ok()
            .flatten()
            .and_then(|s| s.code())
            .unwrap_or(0);
        if code != 0 {
            let msg =
                last_error.unwrap_or_else(|| format!("Voice session exited with code {code}."));
            emit_event(&StateEvent::new(OverlayState::Error).with_message(msg));
            return code;
        }
        emit_event(&StateEvent::new(OverlayState::Closing));
    }
    0
}

pub fn toggle_overlay(config: &SessionConfig) -> i32 {
    let shell_qml = match resolve_shell_qml() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };

    let ipc = Command::new("qs")
        .args(["-p"])
        .arg(&shell_qml)
        .args(["ipc", "call", "agenttalk", "toggle"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    if matches!(ipc, Ok(status) if status.success()) {
        return 0;
    }

    let mut cmd = Command::new("qs");
    cmd.args(["-n", "-d", "-p"]).arg(&shell_qml);

    if let Some(root) = shell_qml.parent().and_then(Path::parent) {
        cmd.env("AGENTTALK_OMARCHY_ROOT", root);
    }
    if let Ok(exe) = env::current_exe() {
        cmd.env("AGENTTALK_OVERLAY_BIN", exe);
    }
    if config.simulate {
        cmd.env("AGENTTALK_SIMULATE", "1");
    }
    if let Some(ref voice_cmd) = config.voice_cmd {
        cmd.env("AGENTTALK_VOICE_CMD", voice_cmd);
    }
    if config.no_duck {
        cmd.env("AGENTTALK_NO_DUCK", "1");
    }
    if let Some(step_ms) = config.sim_step_ms {
        cmd.env("AGENTTALK_SIM_STEP_MS", step_ms.to_string());
    }
    if let Some(cycles) = config.sim_cycles {
        cmd.env("AGENTTALK_SIM_CYCLES", cycles.to_string());
    }

    let err = cmd.exec();
    eprintln!("Failed to exec qs: {err}");
    1
}

pub fn send_ipc_command(action: &str, value: &str) -> i32 {
    let Some(command) = ControlCommand::new(action, value) else {
        eprintln!("Invalid value for {action}: {value}");
        return 2;
    };
    let shell = match resolve_shell_qml() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let method = if command.action == "set_engine" {
        "setEngine"
    } else {
        "setSttLocation"
    };
    match Command::new("qs")
        .arg("-p")
        .arg(shell)
        .args(["ipc", "call", "agenttalk", method, value])
        .status()
    {
        Ok(status) if status.success() => 0,
        _ => {
            eprintln!("Could not send command to the overlay");
            1
        }
    }
}

pub fn query_status() -> i32 {
    let shell_qml = match resolve_shell_qml() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };

    let result = Command::new("qs")
        .args(["-p"])
        .arg(&shell_qml)
        .args(["ipc", "call", "agenttalk", "status"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();

    match result {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if text.is_empty() {
                println!(r#"{{"running": true}}"#);
            } else {
                println!("{text}");
            }
            0
        }
        _ => {
            println!(r#"{{"running": false}}"#);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_update_config_and_forward_jsonl() {
        let dir = env::temp_dir().join(format!("agenttalk-control-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("voice.json");
        fs::write(
            &path,
            r#"{"other":{"preserve":true},"stt":{"model":"keep"},"voice":{"mode":"auto"}}"#,
        )
        .unwrap();
        let input = concat!(
            "{\"type\":\"cmd\",\"action\":\"set_stt_location\",\"value\":\"mac\"}\n",
            "{\"type\":\"cmd\",\"action\":\"set_engine\",\"value\":\"local-cascade\"}\n",
            "{\"type\":\"cmd\",\"action\":\"set_engine\",\"value\":\"invalid\"}\n"
        );
        let mut output = Vec::new();
        forward_controls(io::Cursor::new(input), &mut output, &path);
        let config: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(config["other"]["preserve"], true);
        assert_eq!(config["stt"]["model"], "keep");
        assert_eq!(config["stt"]["location"], "mac");
        assert_eq!(config["voice"]["mode"], "auto");
        assert_eq!(config["voice"]["engine_preference"], "local-cascade");
        assert_eq!(String::from_utf8(output).unwrap().lines().count(), 2);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn splits_quoted_voice_commands() {
        let parts =
            shell_split(r#"agenttalk-voice --config "/tmp/my config.json" --events 'jsonl'"#)
                .unwrap();
        assert_eq!(
            parts,
            vec![
                "agenttalk-voice",
                "--config",
                "/tmp/my config.json",
                "--events",
                "jsonl",
            ]
        );
        assert!(shell_split(r#"agenttalk-voice "unterminated"#).is_err());
    }
}
