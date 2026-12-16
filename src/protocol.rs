//! Normalized JSONL state protocol between `agenttalk-voice` and the overlay.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayState {
    Starting,
    Listening,
    Processing,
    Speaking,
    Authorize,
    Error,
    Closing,
}

impl OverlayState {
    pub fn normalize(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "starting" => Some(Self::Starting),
            "listening" => Some(Self::Listening),
            "processing" | "thinking" => Some(Self::Processing),
            "speaking" | "replying" => Some(Self::Speaking),
            "authorize" => Some(Self::Authorize),
            "error" => Some(Self::Error),
            "closing" => Some(Self::Closing),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Listening => "listening",
            Self::Processing => "processing",
            Self::Speaking => "speaking",
            Self::Authorize => "authorize",
            Self::Error => "error",
            Self::Closing => "closing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StateEvent {
    #[serde(rename = "type")]
    pub event_type: &'static str,
    pub state: OverlayState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl StateEvent {
    pub fn new(state: OverlayState) -> Self {
        Self {
            event_type: "state",
            state,
            message: None,
            url: None,
        }
    }

    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        let msg = message.into();
        let trimmed = msg.trim();
        if !trimmed.is_empty() {
            self.message = Some(trimmed.to_string());
        }
        self
    }

    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        let u = url.into();
        let trimmed = u.trim();
        if !trimmed.is_empty() {
            self.url = Some(trimmed.to_string());
        }
        self
    }

    pub fn to_jsonl(&self) -> String {
        serde_json::to_string(self).expect("StateEvent serialization cannot fail")
    }
}

#[derive(Deserialize)]
struct RawEvent {
    #[serde(rename = "type")]
    event_type: Option<String>,
    state: Option<String>,
    message: Option<String>,
    url: Option<String>,
}

/// Parse one stdout line from `agenttalk-voice` into a normalized `StateEvent`.
pub fn parse_event_line(line: &str) -> Option<StateEvent> {
    let text = line.trim();
    if !text.starts_with('{') {
        return None;
    }
    let raw: RawEvent = serde_json::from_str(text).ok()?;
    if let Some(ref kind) = raw.event_type
        && kind != "state"
    {
        return None;
    }
    let state = OverlayState::normalize(raw.state.as_deref()?)?;
    let mut event = StateEvent::new(state);
    if let Some(msg) = raw.message {
        event = event.with_message(msg);
    }
    if let Some(url) = raw.url {
        event = event.with_url(url);
    }
    Some(event)
}

/// Allow only HTTPS authorization URLs, optionally pinned to one `host[:port]`.
pub fn is_allowed_auth_url(url: &str, allowed_host: Option<&str>) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if authority.chars().any(char::is_whitespace) {
        return false;
    }
    if let Some(expected) = allowed_host.map(str::trim).filter(|s| !s.is_empty()) {
        return authority.eq_ignore_ascii_case(expected);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_canonical_and_alias_states() {
        assert_eq!(
            OverlayState::normalize("listening"),
            Some(OverlayState::Listening)
        );
        assert_eq!(
            OverlayState::normalize("thinking"),
            Some(OverlayState::Processing)
        );
        assert_eq!(
            OverlayState::normalize("replying"),
            Some(OverlayState::Speaking)
        );
        assert_eq!(OverlayState::normalize("unknown"), None);
    }

    #[test]
    fn parses_full_and_shorthand_jsonl() {
        let ev1 = parse_event_line(r#"{"type":"state","state":"processing","message":"Working"}"#);
        assert_eq!(
            ev1,
            Some(StateEvent::new(OverlayState::Processing).with_message("Working"))
        );

        let ev2 = parse_event_line(r#"{"state":"replying"}"#);
        assert_eq!(ev2, Some(StateEvent::new(OverlayState::Speaking)));

        assert_eq!(parse_event_line("plain log line"), None);
        assert_eq!(
            parse_event_line(r#"{"type":"metric","state":"listening"}"#),
            None
        );
        assert_eq!(
            parse_event_line(r#"{"type":"state","state":"bogus"}"#),
            None
        );
    }

    #[test]
    fn formats_event_and_validates_auth_urls() {
        let encoded = StateEvent::new(OverlayState::Authorize)
            .with_url("https://auth.example.invalid/device")
            .to_jsonl();
        let parsed: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(parsed["type"], "state");
        assert_eq!(parsed["state"], "authorize");
        assert_eq!(parsed["url"], "https://auth.example.invalid/device");

        assert!(is_allowed_auth_url(
            "https://auth.example.invalid/device",
            None
        ));
        assert!(is_allowed_auth_url(
            "https://auth.example.invalid/device",
            Some("auth.example.invalid")
        ));
        assert!(!is_allowed_auth_url(
            "http://auth.example.invalid/device",
            None
        ));
        assert!(!is_allowed_auth_url(
            "https://evil.example.invalid/device",
            Some("auth.example.invalid")
        ));
        assert!(!is_allowed_auth_url(
            "https://user@auth.example.invalid/device",
            Some("auth.example.invalid")
        ));
    }
}
