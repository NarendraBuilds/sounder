//! JSON framing helpers: decode client frames (with enough detail to answer bad ones) and encode
//! server messages.

use axum::extract::ws::Utf8Bytes;
use serde_json::Value;
use sounder_model::deck::{ClientMsg, ErrorCode, ServerMsg};

/// Every `op` defined by protocol v1.
const KNOWN_OPS: &[&str] = &[
    "hello",
    "pair",
    "ping",
    "play",
    "release",
    "stop",
    "stopAll",
    "panic",
    "setPreset",
    "setFx",
    "setMicMuted",
    "setVolume",
    "toggleFavorite",
    "reorderFavorites",
    "query",
    "preview",
    "requestSnapshot",
];

/// Longest client-supplied string echoed back in an error message.
const MAX_ECHO: usize = 64;

/// Sent if a [`ServerMsg`] cannot be serialized (cannot happen with the model types).
const ENCODE_FAILED: &str = r#"{"ev":"error","code":"internal","message":"encoding failed","requestId":null}"#;

/// A decoded client frame.
#[derive(Debug)]
pub(crate) enum Incoming {
    /// A well-formed message.
    Msg(ClientMsg),
    /// Not a valid message; what could be salvaged from it.
    Invalid(Invalid),
}

/// What is known about a frame that failed to decode.
#[derive(Debug, Default)]
pub(crate) struct Invalid {
    /// The `op` field, if the frame was a JSON object with a string `op`.
    pub op: Option<String>,
    /// The `proto` field, if present and numeric.
    pub proto: Option<u64>,
    /// The `requestId` field, if present and a string.
    pub request_id: Option<String>,
    /// Human-readable reason, safe to send back.
    pub reason: String,
}

impl Invalid {
    /// The frame is a `hello`/`pair` from a client speaking another protocol version.
    pub(crate) fn is_other_protocol_auth(&self) -> bool {
        self.is_auth() && self.proto.is_some_and(|p| p != u64::from(sounder_model::DECK_PROTOCOL_VERSION))
    }

    /// The frame claims to be `hello` or `pair`.
    pub(crate) fn is_auth(&self) -> bool {
        matches!(self.op.as_deref(), Some("hello" | "pair"))
    }
}

/// Decode a text frame.
pub(crate) fn parse(text: &str) -> Incoming {
    let err = match serde_json::from_str::<ClientMsg>(text) {
        Ok(msg) => return Incoming::Msg(msg),
        Err(e) => e,
    };
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(text) else {
        return Incoming::Invalid(Invalid { reason: "not a JSON object".into(), ..Invalid::default() });
    };
    let op = obj.get("op").and_then(Value::as_str).map(|s| truncate(s, MAX_ECHO));
    let proto = obj.get("proto").and_then(Value::as_u64);
    let request_id = obj.get("requestId").and_then(Value::as_str).map(str::to_owned);
    let reason = match op.as_deref() {
        None => "missing \"op\"".to_owned(),
        Some(op) if KNOWN_OPS.contains(&op) => format!("invalid \"{op}\" message: {err}"),
        Some(op) => format!("unknown op \"{op}\""),
    };
    Incoming::Invalid(Invalid { op, proto, request_id, reason })
}

/// Serialize a server message into a text frame.
pub(crate) fn encode(msg: &ServerMsg) -> Utf8Bytes {
    match serde_json::to_string(msg) {
        Ok(json) => Utf8Bytes::from(json),
        Err(e) => {
            tracing::error!(error = %e, "could not serialize deck message");
            Utf8Bytes::from_static(ENCODE_FAILED)
        }
    }
}

/// Build an `error` event.
pub(crate) fn error(code: ErrorCode, message: impl Into<String>, request_id: Option<String>) -> ServerMsg {
    ServerMsg::Error { code, message: message.into(), request_id }
}

/// The `requestId` of a request/response style command.
pub(crate) fn request_id(msg: &ClientMsg) -> Option<String> {
    match msg {
        ClientMsg::Query { request_id, .. } | ClientMsg::Preview { request_id, .. } => Some(request_id.clone()),
        _ => None,
    }
}

/// The longest prefix of `s` with at most `max` chars.
fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invalid(text: &str) -> Invalid {
        match parse(text) {
            Incoming::Invalid(i) => i,
            Incoming::Msg(m) => panic!("unexpectedly valid: {m:?}"),
        }
    }

    #[test]
    fn valid_messages_decode_and_unknown_fields_are_ignored() {
        match parse(r#"{"op":"play","clipId":"c_1","extra":true}"#) {
            Incoming::Msg(ClientMsg::Play { clip_id }) => assert_eq!(clip_id, "c_1"),
            other => panic!("{other:?}"),
        }
        match parse(r#"{"op":"query","requestId":"r1","query":{}}"#) {
            Incoming::Msg(ClientMsg::Query { request_id, .. }) => assert_eq!(request_id, "r1"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_op_is_reported() {
        let i = invalid(r#"{"op":"fly","requestId":"r9"}"#);
        assert_eq!(i.op.as_deref(), Some("fly"));
        assert_eq!(i.request_id.as_deref(), Some("r9"));
        assert_eq!(i.reason, "unknown op \"fly\"");
        assert!(!i.is_auth());
    }

    #[test]
    fn malformed_known_op_is_reported() {
        let i = invalid(r#"{"op":"play"}"#);
        assert!(i.reason.starts_with("invalid \"play\" message"), "{}", i.reason);
    }

    #[test]
    fn garbage_is_reported() {
        assert_eq!(invalid("not json").reason, "not a JSON object");
        assert_eq!(invalid("[1,2]").reason, "not a JSON object");
        assert_eq!(invalid(r#"{"x":1}"#).reason, "missing \"op\"");
    }

    #[test]
    fn future_protocol_hello_is_detected() {
        // A v2 hello may have a different shape; it must still be recognised as a version mismatch.
        let i = invalid(r#"{"op":"hello","proto":2,"session":"x"}"#);
        assert!(i.is_other_protocol_auth());
        let i = invalid(r#"{"op":"hello","proto":1}"#);
        assert!(i.is_auth() && !i.is_other_protocol_auth());
    }

    #[test]
    fn long_ops_are_truncated() {
        let i = invalid(&format!(r#"{{"op":"{}"}}"#, "x".repeat(1000)));
        assert_eq!(i.op.map(|o| o.len()), Some(MAX_ECHO));
    }

    #[test]
    fn encode_produces_tagged_json() {
        let text = encode(&ServerMsg::Pong { ts: 5, server_ts: 6 });
        assert_eq!(text.as_str(), r#"{"ev":"pong","ts":5,"serverTs":6}"#);
        let v: Value = serde_json::from_str(ENCODE_FAILED).expect("fallback is valid JSON");
        assert_eq!(v["ev"], "error");
    }
}
