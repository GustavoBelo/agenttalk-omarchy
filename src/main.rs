//! CLI entry point for `agenttalk-overlay`.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use agenttalk_omarchy::bindings::{self, BindOptions};
use agenttalk_omarchy::session::{self, SessionConfig};
use agenttalk_omarchy::simulator::{self, OutputFormat, SimulatorConfig};

enum Mode {
    Run,
    Toggle,
    Status,
    SetStt(String),
    SetEngine(String),
    Browser(String),
    SimulateEngine {
        format: OutputFormat,
    },
    BindHypr {
        path: PathBuf,
        key_combo: String,
        command: String,
        replace_existing: bool,
        dry_run: bool,
    },
    UnbindHypr {
        path: PathBuf,
        dry_run: bool,
    },
}

fn print_usage() {
    println!(
        "\
Usage: agenttalk-overlay [mode] [options]

Modes:
  --toggle               Toggle the Quickshell overlay via IPC (or launch it)
  --status               Query running overlay status via Quickshell IPC
  --set-stt <location>   Set STT location on the running overlay
  --set-engine <engine>  Set the engine on the running overlay
  --run                  Run the voice session controller (default)
  --simulate-engine      Run the built-in simulated voice executable directly
  --browser <url>        Internal BROWSER hook for HTTPS auth URLs
  --bind-hypr <path>     Reversibly install a managed binding in bindings.lua
  --unbind-hypr <path>   Reversibly remove the managed binding from bindings.lua

Session options:
  --simulate             Use the built-in simulated voice engine
  --sim-step-ms <ms>     Step interval in milliseconds for simulation
  --sim-cycles <n>       Number of listen/process/speak cycles (0 = loop)
  --events <jsonl|text>  Output format for --simulate-engine (default: text)
  --voice-cmd <cmd>      Command to start agenttalk-voice (overrides AGENTTALK_VOICE_CMD)
  --app-id <id>          PipeWire/PulseAudio application.id for ducking exclusion
  --duck-factor <float>  Playback volume multiplier while listening (default: 0.55)
  --no-duck              Disable playback audio ducking while listening

Binding options (for --bind-hypr / --unbind-hypr):
  --key <combo>          Hyprland key combo (default: \"SUPER + E\")
  --bind-cmd <cmd>       Command string for the binding
  --replace-existing     Comment out an existing binding for the same key reversibly
  --dry-run              Preview binding changes without writing files
  -h, --help             Show this help message"
    );
}

fn next_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("Missing value for {flag}"))
}

fn parse_u64(val: &str, flag: &str) -> Result<u64, String> {
    val.parse::<u64>()
        .map_err(|_| format!("Invalid integer for {flag}: {val}"))
}

fn run_cli() -> Result<i32, String> {
    let mut args = env::args().skip(1);
    let mut mode: Option<Mode> = None;
    let mut config = SessionConfig::default();
    let mut sim_format = OutputFormat::Text;

    let mut hypr_key = "SUPER + E".to_string();
    let mut hypr_cmd: Option<String> = None;
    let mut replace_existing = false;
    let mut dry_run = false;
    let mut bind_path: Option<PathBuf> = None;
    let mut unbind_path: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                return Ok(0);
            }
            "--toggle" => mode = Some(Mode::Toggle),
            "--status" => mode = Some(Mode::Status),
            "--set-stt" => mode = Some(Mode::SetStt(next_arg(&mut args, "--set-stt")?)),
            "--set-engine" => mode = Some(Mode::SetEngine(next_arg(&mut args, "--set-engine")?)),
            "--run" => mode = Some(Mode::Run),
            "--browser" => {
                let url = next_arg(&mut args, "--browser")?;
                mode = Some(Mode::Browser(url));
            }
            "--simulate-engine" => mode = Some(Mode::SimulateEngine { format: sim_format }),
            "--bind-hypr" => {
                bind_path = Some(PathBuf::from(next_arg(&mut args, "--bind-hypr")?));
            }
            "--unbind-hypr" => {
                unbind_path = Some(PathBuf::from(next_arg(&mut args, "--unbind-hypr")?));
            }
            "--simulate" => config.simulate = true,
            "--sim-step-ms" | "--step-ms" => {
                let raw = next_arg(&mut args, &arg)?;
                config.sim_step_ms = Some(parse_u64(&raw, &arg)?);
            }
            "--sim-cycles" | "--cycles" => {
                let raw = next_arg(&mut args, &arg)?;
                config.sim_cycles = Some(parse_u64(&raw, &arg)?);
            }
            "--events" => {
                let raw = next_arg(&mut args, "--events")?;
                sim_format = match raw.as_str() {
                    "jsonl" => OutputFormat::Jsonl,
                    "text" => OutputFormat::Text,
                    _ => return Err(format!("Unsupported --events format: {raw}")),
                };
            }
            "--voice-cmd" => config.voice_cmd = Some(next_arg(&mut args, "--voice-cmd")?),
            "--app-id" => config.app_id = next_arg(&mut args, "--app-id")?,
            "--duck-factor" => {
                let raw = next_arg(&mut args, "--duck-factor")?;
                config.duck_factor = raw
                    .parse::<f64>()
                    .map_err(|_| format!("Invalid float for --duck-factor: {raw}"))?;
            }
            "--no-duck" => config.no_duck = true,
            "--key" => hypr_key = next_arg(&mut args, "--key")?,
            "--bind-cmd" => hypr_cmd = Some(next_arg(&mut args, "--bind-cmd")?),
            "--replace-existing" => replace_existing = true,
            "--dry-run" => dry_run = true,
            unknown => return Err(format!("Unknown option: {unknown}")),
        }
    }

    if let Some(path) = bind_path {
        let command = hypr_cmd.unwrap_or_else(|| {
            if config.simulate {
                "agenttalk-overlay --toggle --simulate".to_string()
            } else {
                "agenttalk-overlay --toggle".to_string()
            }
        });
        mode = Some(Mode::BindHypr {
            path,
            key_combo: hypr_key,
            command,
            replace_existing,
            dry_run,
        });
    } else if let Some(path) = unbind_path {
        mode = Some(Mode::UnbindHypr { path, dry_run });
    } else if let Some(Mode::SimulateEngine { .. }) = mode {
        mode = Some(Mode::SimulateEngine { format: sim_format });
    }

    let code = match mode.unwrap_or(Mode::Run) {
        Mode::Run => session::run_session(&config),
        Mode::Toggle => session::toggle_overlay(&config),
        Mode::Status => session::query_status(),
        Mode::SetStt(value) => session::send_ipc_command("set_stt_location", &value),
        Mode::SetEngine(value) => session::send_ipc_command("set_engine", &value),
        Mode::Browser(url) => session::run_browser_helper(&url),
        Mode::SimulateEngine { format } => {
            let step_ms = config
                .sim_step_ms
                .or_else(|| {
                    env::var("AGENTTALK_SIM_STEP_MS")
                        .ok()
                        .and_then(|v| v.parse().ok())
                })
                .unwrap_or(1800);
            let cycles = config
                .sim_cycles
                .or_else(|| {
                    env::var("AGENTTALK_SIM_CYCLES")
                        .ok()
                        .and_then(|v| v.parse().ok())
                })
                .unwrap_or(0);
            simulator::run(SimulatorConfig {
                format,
                step_ms,
                cycles,
            })
        }
        Mode::BindHypr {
            path,
            key_combo,
            command,
            replace_existing,
            dry_run,
        } => {
            let msg = bindings::install_binding(
                &path,
                &BindOptions {
                    key_combo,
                    command,
                    replace_existing,
                    dry_run,
                },
            )?;
            println!("{msg}");
            0
        }
        Mode::UnbindHypr { path, dry_run } => {
            let msg = bindings::uninstall_binding(&path, dry_run)?;
            println!("{msg}");
            0
        }
    };
    Ok(code)
}

fn main() -> ExitCode {
    match run_cli() {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(2)
        }
    }
}
