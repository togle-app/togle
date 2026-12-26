//! What a computer tells about a session besides its messages: the model, the
//! usage, the first request, YOLO and why its agent can't go on.
use super::{ChatLine, DeviceChat, DeviceTask};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use togle_session::whole::Refusal;

/// A limit of the account that the agent works with.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLimit {
    pub label: String,
    pub used_percent: f64,
    /// In milliseconds.
    #[serde(default)]
    pub resets_at: Option<u64>,
}

/// What the session used, in the words of its computer.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct SessionUsage {
    pub readings: Vec<String>,
    pub limits: Vec<UsageLimit>,
}

impl SessionUsage {
    fn is_valid(&self) -> bool {
        let words = |text: &str, most| {
            !text.trim().is_empty()
                && text.encode_utf16().count() <= most
                && !text.chars().any(char::is_control)
        };
        self.readings.len() <= 24
            && self.readings.iter().all(|line| words(line, 180))
            && self.limits.len() <= 12
            && self.limits.iter().all(|limit| {
                words(&limit.label, 80)
                    && limit.used_percent.is_finite()
                    && limit.used_percent >= 0.
            })
    }
}

/// It stands for one state of the switch. Another one makes it worthless.
pub type YoloToken = [u8; 43];

/// Whether the agent may act without asking. This phone can change it only
/// with a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceYolo {
    pub enabled: bool,
    pub token: Option<YoloToken>,
}

/// None of these may hide a conversation when this version can't read them.
pub(super) fn usage<'de, D: Deserializer<'de>>(input: D) -> Result<Option<SessionUsage>, D::Error> {
    let usage = serde_json::from_value::<SessionUsage>(Value::deserialize(input)?);
    Ok(usage.ok().filter(SessionUsage::is_valid))
}

/// What this phone may do there. Anything else than a full record says nothing.
pub(super) fn rights<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<togle_session::PairedPhone>, D::Error> {
    let rights: Result<togle_session::PairedPhone, _> =
        serde_json::from_value(Value::deserialize(input)?);
    let named = |name: &str| name.len() <= 256 && !name.chars().any(char::is_control);
    Ok(rights.ok().filter(|phone| named(&phone.name)))
}

pub(super) fn yolo<'de, D: Deserializer<'de>>(input: D) -> Result<Option<DeviceYolo>, D::Error> {
    let yolo = Value::deserialize(input)?;
    let token = yolo["token"].as_str().and_then(|token| {
        let known = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        let token: YoloToken = token.as_bytes().try_into().ok()?;
        token.iter().copied().all(known).then_some(token)
    });
    let enabled = yolo["enabled"].as_bool();
    Ok(enabled.map(|enabled| DeviceYolo { enabled, token }))
}

/// Why this phone can only refuse what the agent waits with.
pub(super) fn refusal<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Refusal>, D::Error> {
    let refusal = serde_json::from_value::<Refusal>(Value::deserialize(input)?);
    Ok(refusal.ok().filter(Refusal::valid))
}

/// The request that the session began with. It has no kind of its own.
pub(super) fn prompt<'de, D: Deserializer<'de>>(input: D) -> Result<Option<ChatLine>, D::Error> {
    let mut prompt = Value::deserialize(input)?;
    if let Some(prompt) = prompt.as_object_mut() {
        prompt.insert("kind".into(), json!("you"));
    }
    let prompt = serde_json::from_value::<ChatLine>(prompt).ok();
    Ok(prompt.filter(|prompt| !prompt.text.trim().is_empty()))
}

impl DeviceChat {
    /// The request that the session began with, until its messages are here.
    pub fn opening(&self) -> Option<&ChatLine> {
        let asked = |row: &ChatLine| row.kind == "you" && !row.queued;
        let waits = !self.activity.iter().any(asked);
        self.prompt.as_ref().filter(|_| waits)
    }
}

impl DeviceTask {
    /// The last line that its computer shares without a conversation.
    pub fn line(&self) -> Option<&str> {
        let line = self.line.as_deref()?;
        (!line.trim().is_empty()).then_some(line)
    }

    /// The agent stopped because its program is too old for the request.
    pub fn upgrade(&self) -> Option<String> {
        if !matches!(self.state.as_str(), "failed" | "error") {
            return None;
        }
        let line: String = self.line()?.chars().take(4096).collect();
        let low = line.to_ascii_lowercase();
        let says = |words: &[&str]| words.iter().any(|words| low.contains(words));
        let agent = self.agent.to_ascii_lowercase();
        if agent.contains("codex") {
            let old = says(&[
                "require a newer version of codex",
                "requires a newer version of codex",
                "codex needs an update",
                "codex is out of date",
                "codex version is too old",
                "update codex to ",
                "update codex before ",
                "upgrade codex to ",
                "upgrade codex before ",
            ]);
            return old.then(|| match codex_model(&line, &low) {
                Some(model) => format!("Codex needs an update to use {model}."),
                None => "Codex needs an update.".to_owned(),
            });
        }
        let old = agent.contains("claude")
            && says(&[
                "claude code needs an update",
                "claude code is out of date",
                "claude code is outdated",
                "claude code is too old",
                "claude code is no longer supported",
                "claude code has expired",
                "claude code version is too old",
                "please update claude code",
                "please upgrade claude code",
            ]);
        old.then(|| "Claude Code needs an update.".to_owned())
    }
}

/// The model that this version of Codex does not know. `low` is `line` in
/// small letters.
fn codex_model<'a>(line: &'a str, low: &str) -> Option<&'a str> {
    let quote = |letter: char| letter == '\'' || letter == '"';
    let before = ["model requires a newer", "model require a newer"];
    let quoted = before.iter().find_map(|words| {
        let end = low.find(words)?;
        let name = line[..end].trim_end().strip_suffix(quote)?;
        Some(&name[name.rfind(quote)? + 1..])
    });
    let named = || {
        let words = "codex needs an update to use ";
        let rest = &line[low.find(words)? + words.len()..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest[..end].strip_suffix('.')
    };
    quoted.or_else(named).filter(|name| {
        let mut letters = name.chars();
        name.len() <= 64
            && letters.next().is_some_and(|c| c.is_ascii_alphanumeric())
            && letters.all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(extra: Value) -> DeviceChat {
        let mut chat = json!({"task": "7", "activity": []});
        let fields = extra.as_object().unwrap().clone();
        chat.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(chat).expect("the conversation still opens")
    }

    #[test]
    fn a_reading_that_makes_no_sense_never_hides_the_conversation() {
        let usage = json!({"readings": ["12.3K tokens", "$0.42"],
            "limits": [{"label": "5h", "usedPercent": 81.96, "resetsAt": 1_790_000_000_000_u64}]});
        let read = chat(json!({"model": "Opus", "usage": usage}))
            .usage
            .unwrap();
        assert_eq!(read.readings, ["12.3K tokens", "$0.42"]);
        assert_eq!(read.limits[0].label, "5h");
        assert_eq!(read.limits[0].resets_at, Some(1_790_000_000_000));
        for usage in [
            json!(null),
            json!([]),
            json!({"readings": []}),
            json!({"readings": ["a\nb"], "limits": []}),
            json!({"readings": [], "limits": [{"label": "", "usedPercent": 1}]}),
            json!({"readings": [], "limits": [{"label": "5h", "usedPercent": -1}]}),
            json!({"readings": vec!["x"; 25], "limits": []}),
        ] {
            assert!(
                chat(json!({"usage": usage.clone()})).usage.is_none(),
                "{usage}"
            );
        }
    }

    #[test]
    fn the_first_request_stands_in_until_the_messages_are_here() {
        let prompt = json!({"text": "Build it", "at": 1_790_000_000_000_u64});
        let read = chat(json!({"prompt": prompt}));
        assert_eq!(read.opening().unwrap().text, "Build it");
        let agent = json!([{"kind": "agent", "text": "Hi"},
            {"kind": "you", "text": "Later", "queued": true}]);
        let read = chat(json!({"prompt": prompt, "activity": agent}));
        assert!(read.opening().is_some());
        let mine = json!([{"kind": "you", "text": "Build it"}]);
        let read = chat(json!({"prompt": prompt, "activity": mine}));
        assert!(read.opening().is_none());
        for prompt in [json!(null), json!("Build it"), json!({"text": " "})] {
            assert!(chat(json!({"prompt": prompt})).opening().is_none());
        }
    }

    fn task(extra: Value) -> DeviceTask {
        let mut row = json!({"key": "7", "title": "CLI", "folder": "", "state": "idle"});
        let fields = extra.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(row).expect("a session")
    }

    #[test]
    fn yolo_changes_only_with_the_token_of_its_state() {
        let token = "a".repeat(43);
        let row = task(json!({"yolo": {"enabled": true, "token": token}}));
        let yolo = row.yolo.unwrap();
        assert!(yolo.enabled && yolo.token == Some([b'a'; 43]));
        for token in [json!("a".repeat(42)), json!("ä".repeat(43)), json!(7)] {
            let row = task(json!({"yolo": {"enabled": false, "token": token}}));
            assert_eq!(row.yolo.unwrap().token, None);
        }
        assert!(task(json!({"yolo": {"token": token}})).yolo.is_none());
        assert!(task(json!({"yolo": null})).yolo.is_none());
    }

    #[test]
    fn a_command_that_this_phone_can_only_refuse_stays_until_it_is_gone() {
        let refusal = json!({"request": "8", "why": "hidden", "token": "t".repeat(43)});
        let mut row = task(json!({"canRead": true, "nativeRefusal": refusal}));
        let why = row.refusal.as_ref().map(|refusal| refusal.why);
        assert_eq!(why, Some(togle_session::whole::Unseen::Hidden));
        assert!(row.waits_with("8") && !row.waits_with("9"));
        let mut kept = DeviceChat::unread("7");
        kept.follow_session(&row);
        assert!(kept.waits_with("8"));
        // The agent went on.
        let report = |extra: Value| {
            let mut report = chat(json!({"pending": []}));
            report.task = "7".into();
            report.refusal = task(extra).refusal;
            report
        };
        let still = report(json!({"nativeRefusal": refusal}));
        still.update_session(std::slice::from_mut(&mut row));
        assert!(row.waits_with("8"));
        report(json!({})).update_session(std::slice::from_mut(&mut row));
        assert!(!row.waits_with("8"));
        // One that this version can't read hides no session.
        for wrong in [json!(null), json!({"request": "8"}), json!("no")] {
            assert!(task(json!({"nativeRefusal": wrong})).refusal.is_none());
        }
    }

    #[test]
    fn an_agent_that_is_too_old_says_which_model_it_misses() {
        let says = |agent: &str, state: &str, line: &str| {
            task(json!({"agent": agent, "state": state, "line": line})).upgrade()
        };
        let line = "The 'gpt-9.1-codex' model requires a newer version of Codex. Please upgrade.";
        let needs = |model: &str| Some(format!("Codex needs an update to use {model}."));
        assert_eq!(says("Codex", "failed", line), needs("gpt-9.1-codex"));
        let line = "Codex needs an update to use o9-mini.";
        assert_eq!(says("codex", "failed", line), needs("o9-mini"));
        let line = "Please upgrade Codex to continue";
        let update = Some("Codex needs an update.".to_owned());
        assert_eq!(says("codex", "failed", line), update);
        assert_eq!(says("codex", "idle", line), None, "only a failed one");
        assert_eq!(says("claude", "failed", line), None);
        let line = "Your version of Claude Code is no longer supported.";
        let update = Some("Claude Code needs an update.".to_owned());
        assert_eq!(says("Claude Code", "failed", line), update);
        assert_eq!(says("claude", "failed", "The tests failed."), None);
    }
}
