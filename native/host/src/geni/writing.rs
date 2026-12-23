//! Long private texts from the connected AI, such as the notes of a call. A writer keeps the connection it was made with,
//! so that a change of account never sends the rest of a call somewhere else. It has no tools and stores nothing.
use super::{Geni, api};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::time::Duration;
use togle_session::geni_connections::Job;

pub(crate) struct Writing<'a> {
    pub system: &'a str,
    pub input: String,
    /// The most characters the answer may have.
    pub most: usize,
    pub time: Duration,
}

/// The answer that a test gives in place of the AI.
#[cfg(test)]
pub(crate) type Pretend = Box<dyn Fn(&Writing<'_>) -> Result<String> + Send>;

pub(crate) enum Writer {
    Key(Box<api::Credential>),
    Plan(crate::codex::GeniProfile, Option<String>),
    #[cfg(test)]
    Pretend(Pretend),
}

impl Writer {
    pub fn write(&self, writing: &Writing<'_>) -> Result<String> {
        ensure!(
            writing.time >= Duration::from_secs(1),
            "The AI did not finish in time. Try again."
        );
        match self {
            Self::Key(credential) => with_key(credential, writing),
            Self::Plan(profile, model) => profile.write(writing, model.as_deref()),
            #[cfg(test)]
            Self::Pretend(answer) => answer(writing),
        }
    }

    /// How the page names the connection that wrote a text.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Key(_) => "key",
            Self::Plan(..) => "plan",
            #[cfg(test)]
            Self::Pretend(_) => "key",
        }
    }
}

impl Geni {
    pub(crate) fn writer(&self, profiles: &mut crate::codex::Profiles) -> Result<Writer> {
        let (active, credential) = self.active()?;
        ensure!(active.connected(), "Connect an AI model in Settings");
        let engine = self.engine(Job::Replies, &active, credential)?;
        if let Some(id) = engine.profile {
            return Ok(Writer::Plan(profiles.geni(&id)?, engine.model));
        }
        let mut credential = engine
            .credential
            .context("Connect an AI model in Settings")?;
        if let Some(model) = engine.model {
            credential.model = model;
        }
        Ok(Writer::Key(Box::new(credential)))
    }
}

fn request(model: &str, writing: &Writing<'_>) -> Value {
    json!({
        "model": model,
        "store": false,
        // Models that think first spend a part of this on thinking.
        "max_output_tokens": if writing.most > 8_000 { 24_000 } else { 2_000 },
        "instructions": writing.system,
        "input": [{"role": "user", "content": writing.input}],
        "tools": [],
    })
}

fn with_key(credential: &api::Credential, writing: &Writing<'_>) -> Result<String> {
    let request = request(&credential.model, writing);
    let value = api::wire::send(credential, &request, writing.time)?;
    answer(&value, writing.most)
}

fn answer(value: &Value, most: usize) -> Result<String> {
    ensure!(
        value["status"] != "incomplete",
        "The AI stopped before its answer was complete. Try again."
    );
    let mut text = String::new();
    for item in value["output"].as_array().into_iter().flatten() {
        if item["type"] != "message" {
            continue;
        }
        for part in item["content"].as_array().into_iter().flatten() {
            text.push_str(part["text"].as_str().unwrap_or_default());
        }
    }
    ensure!(
        !text.trim().is_empty() && text.chars().count() <= most,
        "The model returned no usable answer"
    );
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_asked_for_without_tools_and_refused_when_it_is_cut() {
        let writing = Writing {
            system: "Write notes.",
            input: "{\"transcript\":\"[0:01] You: Hello\"}".into(),
            most: 60_000,
            time: Duration::from_secs(180),
        };
        let request = request("fixture", &writing);
        assert_eq!(request["store"], false);
        assert_eq!(request["tools"], json!([]));
        assert_eq!(request["instructions"], "Write notes.");
        assert_eq!(request["input"][0]["content"], writing.input);
        let reply = |status: &str, text: &str| {
            json!({"status": status, "output": [
                {"type": "reasoning", "summary": []},
                {"type": "message", "content": [{"type": "output_text", "text": text}]},
            ]})
        };
        assert_eq!(answer(&reply("completed", "# Plan"), 20).unwrap(), "# Plan");
        assert!(answer(&reply("incomplete", "# Pl"), 20).is_err());
        assert!(answer(&reply("completed", "  "), 20).is_err());
        assert!(answer(&reply("completed", "# A longer plan"), 5).is_err());
    }
}
