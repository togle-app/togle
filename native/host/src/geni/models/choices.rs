//! Project only identifiers and display names from the active connection.
//! Provider response metadata, account details and keys stay on the host.
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::BTreeSet;
use togle_session::models::ModelOption;

#[derive(Default)]
pub(crate) struct Choices {
    seen: BTreeSet<String>,
    rows: Vec<ModelOption>,
    bytes: usize,
}

#[derive(Clone, Copy)]
pub(crate) enum Provider {
    Api,
    Codex,
    /// A service that names its models for people.
    Named,
}

pub(crate) fn appropriate(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 240
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_/.:".contains(&b))
        && !crate::credentials::contains_secret(id)
        && !id.to_ascii_lowercase().split(['-', '/']).any(|part| {
            matches!(
                part,
                "embeddings"
                    | "embedding"
                    | "embed"
                    | "imagen"
                    | "veo"
                    | "aqa"
                    | "speech"
                    | "whisper"
                    | "tts"
                    | "dall"
                    | "image"
                    | "transcribe"
                    | "moderation"
                    | "audio"
                    | "realtime"
                    | "sora"
            )
        })
}

impl Choices {
    pub(crate) fn extend(&mut self, page: &Value, provider: Provider) -> Result<()> {
        let records = page["data"].as_array().context("Missing model list")?;
        for record in records {
            if self.full() {
                break;
            }
            let codex = matches!(provider, Provider::Codex);
            if codex
                && (record.get("hidden").is_some_and(|hidden| hidden != false)
                    || record.get("inputModalities").is_some_and(|values| {
                        !values
                            .as_array()
                            .is_some_and(|items| items.iter().any(|value| value == "text"))
                    }))
            {
                continue;
            }
            let id = if codex {
                record.get("model").unwrap_or(&record["id"])
            } else {
                &record["id"]
            };
            let Some(id) = id.as_str().filter(|id| appropriate(id)) else {
                continue;
            };
            if !self.seen.insert(id.to_owned()) {
                continue;
            }
            let name = match provider {
                Provider::Codex => &record["displayName"],
                Provider::Named if record["display_name"].is_string() => &record["display_name"],
                Provider::Named => &record["name"],
                Provider::Api => &Value::Null,
            };
            let label = name
                .as_str()
                .map(str::trim)
                .filter(|name| {
                    !name.is_empty()
                        && name.len() <= 240
                        && name
                            .chars()
                            .all(|c| c.is_alphanumeric() || " -.,()+_/:".contains(c))
                        && !crate::credentials::contains_secret(name)
                })
                .unwrap_or(id);
            self.bytes += id.len() + label.len() + 32;
            self.rows.push(ModelOption {
                id: id.into(),
                label: label.into(),
            });
        }
        Ok(())
    }

    pub(crate) fn full(&self) -> bool {
        self.rows.len() >= 500 || self.bytes >= 96 * 1024
    }

    pub(crate) fn finish(self) -> Vec<ModelOption> {
        self.rows
    }
}
