//! Answers that end a request and leave the connection as it is.
use anyhow::Result;
use serde_json::Value;
use std::fmt;

/// The host read the request and said no, in its own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// The host does not share this conversation with this device, or it is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotShared;

impl fmt::Display for NotShared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("This session is no longer shared.")
    }
}

impl std::error::Error for NotShared {}

pub(super) fn accepted(reply: &Value) -> Result<()> {
    if reply["ok"] == true {
        return Ok(());
    }
    Err(Refused(message(reply).to_owned()).into())
}

pub(super) fn message(reply: &Value) -> &str {
    reply["message"]
        .as_str()
        .filter(|message| !message.trim().is_empty() && message.len() <= 1000)
        .unwrap_or("The computer declined this action")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_refusal_keeps_the_words_of_the_host() {
        assert!(accepted(&json!({"ok": true, "delivery": "queued"})).is_ok());
        let words = |reply: Value| {
            let error = accepted(&reply).expect_err("the host said no");
            error.downcast::<Refused>().expect("a typed refusal").0
        };
        let said = "The queue changed. Check it and try again.";
        assert_eq!(words(json!({"ok": false, "message": said})), said);
        let general = "The computer declined this action";
        for reply in [
            json!({"ok": false}),
            json!({"message": " "}),
            json!({"ok": false, "message": "x".repeat(1001)}),
        ] {
            assert_eq!(words(reply), general);
        }
    }
}
