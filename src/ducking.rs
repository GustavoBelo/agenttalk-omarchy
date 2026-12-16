//! Lower unrelated PipeWire/PulseAudio playback streams while listening.

use std::collections::{BTreeMap, HashMap};
use std::process::{Command, Stdio};

use serde::Deserialize;

pub const DEFAULT_APP_ID: &str = "dev.agenttalk.voice";
pub const DEFAULT_DUCK_FACTOR: f64 = 0.55;

pub trait PactlRunner {
    fn run(&mut self, args: &[&str]) -> Option<String>;
}

pub struct SystemPactl;

impl PactlRunner for SystemPactl {
    fn run(&mut self, args: &[&str]) -> Option<String> {
        let output = Command::new("pactl")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }
}

#[derive(Debug, Deserialize)]
struct SinkInput {
    index: u32,
    #[serde(default)]
    mute: bool,
    #[serde(default)]
    properties: HashMap<String, serde_json::Value>,
    #[serde(default)]
    volume: BTreeMap<String, ChannelVolume>,
}

#[derive(Debug, Deserialize)]
struct ChannelVolume {
    value: u32,
}

impl SinkInput {
    fn prop_str(&self, key: &str) -> &str {
        self.properties
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
    }

    fn key(&self) -> (u32, String) {
        let serial = match self.properties.get("object.serial") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        (self.index, serial)
    }

    fn volumes(&self) -> Vec<u32> {
        self.volume.values().map(|ch| ch.value).collect()
    }
}

/// Temporarily attenuates unrelated desktop playback streams during a voice session.
pub struct AudioDucking<R: PactlRunner = SystemPactl> {
    session_group: i32,
    app_id: String,
    factor: f64,
    node_prefixes: Vec<String>,
    runner: R,
    saved: HashMap<(u32, String), (Vec<u32>, Vec<u32>)>,
}

impl AudioDucking<SystemPactl> {
    pub fn new(
        session_group: i32,
        app_id: String,
        factor: f64,
        node_prefixes: Vec<String>,
    ) -> Self {
        Self::with_runner(session_group, app_id, factor, node_prefixes, SystemPactl)
    }
}

impl<R: PactlRunner> AudioDucking<R> {
    pub fn with_runner(
        session_group: i32,
        app_id: String,
        factor: f64,
        node_prefixes: Vec<String>,
        runner: R,
    ) -> Self {
        Self {
            session_group,
            app_id,
            factor: factor.clamp(0.0, 1.0),
            node_prefixes: node_prefixes
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect(),
            runner,
            saved: HashMap::new(),
        }
    }

    fn playback_streams(&mut self) -> Option<HashMap<(u32, String), SinkInput>> {
        let stdout = self.runner.run(&["-f", "json", "list", "sink-inputs"])?;
        let items: Vec<SinkInput> = serde_json::from_str(&stdout).ok()?;
        let mut map = HashMap::new();
        for item in items {
            if !item.volume.is_empty() {
                map.insert(item.key(), item);
            }
        }
        Some(map)
    }

    fn is_own_stream(&self, stream: &SinkInput) -> bool {
        if stream.prop_str("application.id") == self.app_id {
            return true;
        }
        let node = stream.prop_str("node.name");
        if node == "echo-cancel-playback"
            || self.node_prefixes.iter().any(|p| node.starts_with(p))
        {
            return true;
        }
        if let Ok(pid) = stream.prop_str("application.process.id").parse::<i32>() {
            // SAFETY: libc::getpgid is a read-only POSIX query for the process group ID.
            let pgid = unsafe { libc::getpgid(pid) };
            if pgid != -1 && pgid == self.session_group {
                return true;
            }
        }
        false
    }

    pub fn lower(&mut self) {
        if self.factor >= 1.0 {
            return;
        }
        let Some(streams) = self.playback_streams() else {
            return;
        };
        for (key, stream) in streams {
            if self.saved.contains_key(&key) || stream.mute || self.is_own_stream(&stream) {
                continue;
            }
            let original = stream.volumes();
            let lowered: Vec<u32> = original
                .iter()
                .map(|&v| ((v as f64) * self.factor).round() as u32)
                .collect();
            if original == lowered {
                continue;
            }
            let idx_str = key.0.to_string();
            let vol_strs: Vec<String> = lowered.iter().map(u32::to_string).collect();
            let mut args: Vec<&str> = Vec::with_capacity(2 + vol_strs.len());
            args.push("set-sink-input-volume");
            args.push(&idx_str);
            args.extend(vol_strs.iter().map(String::as_str));
            if self.runner.run(&args).is_some() {
                self.saved.insert(key, (original, lowered));
            }
        }
    }

    pub fn restore(&mut self) {
        if self.saved.is_empty() {
            return;
        }
        let streams = self.playback_streams().unwrap_or_default();
        let saved: Vec<_> = self.saved.drain().collect();
        for (key, (original, lowered)) in saved {
            if let Some(current) = streams.get(&key)
                && current.volumes() == lowered
            {
                let idx_str = key.0.to_string();
                let vol_strs: Vec<String> = original.iter().map(u32::to_string).collect();
                let mut args: Vec<&str> = Vec::with_capacity(2 + vol_strs.len());
                args.push("set-sink-input-volume");
                args.push(&idx_str);
                args.extend(vol_strs.iter().map(String::as_str));
                let _ = self.runner.run(&args);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakePactl {
        own_vol: [u32; 2],
        other_vol: [u32; 2],
    }

    impl PactlRunner for FakePactl {
        fn run(&mut self, args: &[&str]) -> Option<String> {
            if args == ["-f", "json", "list", "sink-inputs"] {
                let payload = serde_json::json!([
                    {
                        "index": 10,
                        "mute": false,
                        "properties": { "application.id": "dev.agenttalk.voice", "object.serial": "1" },
                        "volume": {
                            "front-left": { "value": self.own_vol[0] },
                            "front-right": { "value": self.own_vol[1] }
                        }
                    },
                    {
                        "index": 20,
                        "mute": false,
                        "properties": { "application.id": "org.music.player", "object.serial": "2" },
                        "volume": {
                            "front-left": { "value": self.other_vol[0] },
                            "front-right": { "value": self.other_vol[1] }
                        }
                    }
                ]);
                return Some(payload.to_string());
            }
            if args.len() == 4 && args[0] == "set-sink-input-volume" && args[1] == "20" {
                self.other_vol[0] = args[2].parse().ok()?;
                self.other_vol[1] = args[3].parse().ok()?;
                return Some(String::new());
            }
            None
        }
    }

    #[test]
    fn lowers_and_restores_only_unrelated_streams() {
        let fake = FakePactl {
            own_vol: [65536, 65536],
            other_vol: [60000, 60000],
        };
        let mut ducking = AudioDucking::with_runner(
            999_999,
            DEFAULT_APP_ID.to_string(),
            DEFAULT_DUCK_FACTOR,
            Vec::new(),
            fake,
        );

        ducking.lower();
        assert_eq!(ducking.runner.own_vol, [65536, 65536]);
        assert_eq!(ducking.runner.other_vol, [33000, 33000]);

        ducking.restore();
        assert_eq!(ducking.runner.other_vol, [60000, 60000]);
    }
}
