//! Built-in simulated `agenttalk-voice` engine for terminal and overlay validation.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::protocol::{OverlayState, StateEvent};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_stop_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Jsonl,
    Text,
}

#[derive(Debug, Clone, Copy)]
pub struct SimulatorConfig {
    pub format: OutputFormat,
    pub step_ms: u64,
    pub cycles: u64,
}

fn emit(format: OutputFormat, state: OverlayState, message: Option<&str>) {
    let mut out = io::stdout().lock();
    match format {
        OutputFormat::Jsonl => {
            let mut event = StateEvent::new(state);
            if let Some(msg) = message {
                event = event.with_message(msg);
            }
            let _ = writeln!(out, "{}", event.to_jsonl());
        }
        OutputFormat::Text => match message {
            Some(msg) if !msg.is_empty() => {
                let _ = writeln!(out, "[agenttalk-sim] state={}: {msg}", state.as_str());
            }
            _ => {
                let _ = writeln!(out, "[agenttalk-sim] state={}", state.as_str());
            }
        },
    }
    let _ = out.flush();
}

fn sleep_interruptible(duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        let remaining = deadline - now;
        thread::sleep(remaining.min(Duration::from_millis(50)));
    }
    true
}

pub fn run(config: SimulatorConfig) -> i32 {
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

    let step = Duration::from_millis(config.step_ms.max(50));
    emit(config.format, OverlayState::Starting, None);
    if sleep_interruptible(step.min(Duration::from_millis(400))) {
        emit(config.format, OverlayState::Closing, None);
        return 0;
    }

    const CYCLE_STATES: [OverlayState; 3] = [
        OverlayState::Listening,
        OverlayState::Processing,
        OverlayState::Speaking,
    ];

    let mut completed: u64 = 0;
    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        for state in CYCLE_STATES {
            if STOP_REQUESTED.load(Ordering::SeqCst) {
                break;
            }
            emit(config.format, state, None);
            if sleep_interruptible(step) {
                break;
            }
        }
        completed += 1;
        if config.cycles > 0 && completed >= config.cycles {
            break;
        }
    }

    emit(config.format, OverlayState::Closing, None);
    0
}
