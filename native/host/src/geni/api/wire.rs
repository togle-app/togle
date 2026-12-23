//! One question to whichever service holds the connection. A question and its answer have the shape of OpenAI's
//! Responses API. Claude is asked on its Messages API and every other service on Chat Completions, with the same words.
use super::Credential;
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fmt,
    io::Read,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use togle_session::{
    geni_connections::{Service, State, host},
    models::ModelOption,
};

mod chat;
mod claude;
mod stream;
#[cfg(test)]
pub(in crate::geni) mod tests;

pub(crate) use stream::stream;

/// The most bytes of an answer that are read.
const MOST: u64 = 4 * 1_048_576;
pub(crate) const CHAT_ONLY: &str = "This model supports chat only. Choose a model that supports actions in AI settings, or use the controls in Togle.";

/// Why a service gave no answer. The state is what the settings page shows from now on.
#[derive(Debug)]
pub(crate) struct Failure {
    pub state: State,
    words: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words)
    }
}

impl std::error::Error for Failure {}

fn failure(state: State, words: impl Into<String>) -> anyhow::Error {
    Failure {
        state,
        words: words.into(),
    }
    .into()
}

/// How each account answered last, so that Settings can say what is wrong with one.
fn states() -> MutexGuard<'static, BTreeMap<String, State>> {
    static STATES: LazyLock<Mutex<BTreeMap<String, State>>> = LazyLock::new(Mutex::default);
    STATES.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(in crate::geni) fn state(context: &str) -> State {
    states().get(context).copied().unwrap_or(State::Connected)
}

fn noted<T>(to: &Credential, result: Result<T>) -> Result<T> {
    let state = match &result {
        Ok(_) => State::Connected,
        Err(error) => match error.downcast_ref::<Failure>() {
            Some(failure) => failure.state,
            None => return result,
        },
    };
    states().insert(to.context.clone(), state);
    result
}

/// Asks once and waits for the whole answer.
pub(crate) fn send(to: &Credential, request: &Value, time: Duration) -> Result<Value> {
    noted(to, answered(to, request, time))
}

fn answered(to: &Credential, request: &Value, time: Duration) -> Result<Value> {
    match to.service {
        Service::OpenAi => {
            let (status, text) = to.post("/responses", request, time)?;
            if status == 200 {
                parse(&text)
            } else {
                Err(to.refused(status, &text))
            }
        }
        Service::Claude => claude::send(to, request, time),
        _ => chat::send(to, request, time),
    }
}

/// The chat models that this key can use.
pub(crate) fn models(to: &Credential) -> Result<Vec<ModelOption>> {
    noted(to, listed(to))
}

fn listed(to: &Credential) -> Result<Vec<ModelOption>> {
    use crate::geni::models::choices::{Choices, Provider};
    let path = if to.service == Service::Claude {
        "/models?limit=100"
    } else {
        "/models"
    };
    let (status, text) = to.get(path, Duration::from_secs(15))?;
    if status != 200 {
        return Err(to.refused(status, &text));
    }
    let mut choices = Choices::default();
    let provider = if to.service == Service::OpenAi {
        Provider::Api
    } else {
        Provider::Named
    };
    choices.extend(&parse(&text)?, provider)?;
    Ok(choices.finish())
}

/// A quick, cheap model for a new key, and never one that only embeds, draws or speaks.
pub(crate) fn pick(rows: &[ModelOption]) -> Option<&ModelOption> {
    let quick = |id: &str| {
        // "gemini" would match "mini".
        let id = id.to_ascii_lowercase().replace("gemini", "");
        id.contains("flash") && !id.contains("flash-lite")
            || ["mini", "fast", "turbo", "haiku"]
                .iter()
                .any(|word| id.contains(word))
    };
    rows.iter()
        .find(|row| row.id == super::DEFAULT_MODEL)
        .or_else(|| rows.iter().find(|row| quick(&row.id)))
        .or_else(|| rows.first())
}

fn parse(text: &[u8]) -> Result<Value> {
    serde_json::from_slice(text).map_err(|_| anyhow!("Could not read the AI response"))
}

impl Credential {
    fn local(&self) -> bool {
        togle_session::geni_connections::local(&self.address)
    }

    /// A model on this computer can take its time.
    pub(crate) fn patience(&self) -> Duration {
        Duration::from_secs(match self.service {
            Service::OpenAi => 45,
            _ if self.local() => 110,
            _ => 75,
        })
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut headers = Vec::new();
        if self.service == Service::Claude {
            headers.push(("x-api-key", self.key.0.clone()));
            headers.push(("anthropic-version", claude::VERSION.into()));
        } else if !self.key.0.is_empty() {
            headers.push(("Authorization", format!("Bearer {}", self.key.0)));
        }
        if host(&self.address) == Some("openrouter.ai") {
            // OpenRouter lists which app asked.
            headers.push(("HTTP-Referer", "https://github.com/togle-app/togle".into()));
            headers.push(("X-Title", "Togle".into()));
        }
        headers
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.address)
    }

    fn post(&self, path: &str, body: &Value, time: Duration) -> Result<(u16, Vec<u8>)> {
        let (_, reply) = self.open(path, body, time)?;
        self.read(reply)
    }

    /// The answer can still arrive while the caller reads it.
    fn open(
        &self,
        path: &str,
        body: &Value,
        time: Duration,
    ) -> Result<(u16, ureq::http::Response<ureq::Body>)> {
        let mut request = crate::network::agent(time)
            .post(self.url(path))
            .config()
            .http_status_as_error(false)
            .build();
        for (name, value) in self.headers() {
            request = request.header(name, value);
        }
        let reply = request.send_json(body).map_err(|_| self.unreachable())?;
        Ok((reply.status().as_u16(), reply))
    }

    fn get(&self, path: &str, time: Duration) -> Result<(u16, Vec<u8>)> {
        let mut request = crate::network::agent(time)
            .get(self.url(path))
            .config()
            .http_status_as_error(false)
            .build();
        for (name, value) in self.headers() {
            request = request.header(name, value);
        }
        let reply = request.call().map_err(|_| self.unreachable())?;
        self.read(reply)
    }

    fn read(&self, mut reply: ureq::http::Response<ureq::Body>) -> Result<(u16, Vec<u8>)> {
        let status = reply.status().as_u16();
        let mut text = Vec::new();
        reply
            .body_mut()
            .as_reader()
            .take(MOST + 1)
            .read_to_end(&mut text)
            .map_err(|_| self.unreachable())?;
        anyhow::ensure!(text.len() as u64 <= MOST, "The AI response is too long");
        Ok((status, text))
    }

    fn unreachable(&self) -> anyhow::Error {
        let words = match self.service {
            Service::OpenAi => "Could not reach the configured AI model".into(),
            Service::Claude => "Can’t reach Anthropic. Check your internet connection.".into(),
            _ if self.local() => {
                "The model on this computer did not answer. Start its server and try again.".into()
            }
            _ => format!(
                "Can’t reach {}. Check your internet connection.",
                host(&self.address).unwrap_or("the AI service")
            ),
        };
        failure(State::Offline, words)
    }

    /// What a turned down request means for the person. The answer itself can repeat parts of the question.
    fn refused(&self, status: u16, text: &[u8]) -> anyhow::Error {
        let claude = self.service == Service::Claude;
        let own = self.service == Service::OpenAi;
        match status {
            401 | 403 if own => failure(State::KeyRefused, "Check the OpenAI API key in Settings"),
            401 | 403 if claude => failure(
                State::KeyRefused,
                "Anthropic turned down the API key. Check it in Settings.",
            ),
            401 | 403 => failure(
                State::KeyRefused,
                format!("The AI service turned down the API key ({status}). Check it in Settings."),
            ),
            402 => failure(
                State::Limited,
                "The AI service needs more credit before it answers.",
            ),
            404 if claude => failure(
                State::Connected,
                "Anthropic does not know that model. Choose another in Settings.",
            ),
            429 if own => failure(State::Limited, "The AI connection reached its usage limit"),
            429 if claude => failure(
                State::Limited,
                "Your Anthropic API key hit its rate limit. Try again in a moment.",
            ),
            429 => failure(
                State::Limited,
                "The AI service is at its limit right now. Try again in a moment.",
            ),
            529 if claude => failure(
                State::Connected,
                "Claude is overloaded right now. Try again in a moment.",
            ),
            500.. => failure(State::Connected, "The AI service had a problem. Try again."),
            _ => {
                let mut words = format!("The AI service turned the request down ({status})");
                match said(text) {
                    Some(said) => words += &format!(": {said}"),
                    None => words.push('.'),
                }
                failure(State::Connected, words)
            }
        }
    }
}

/// The reason in an error, as one short line.
fn said(text: &[u8]) -> Option<String> {
    let value: Option<Value> = serde_json::from_slice(text).ok();
    let words = value
        .as_ref()
        .and_then(|value| {
            value["error"]["message"]
                .as_str()
                .or_else(|| value["message"].as_str())
                .or_else(|| value["error"].as_str())
        })
        .map(str::to_owned)
        .or_else(|| {
            let page = String::from_utf8_lossy(text);
            let mut plain = String::new();
            let mut tag = false;
            for c in page.chars().take(4_000) {
                match c {
                    '<' => tag = true,
                    '>' => {
                        tag = false;
                        plain.push(' ');
                    }
                    _ if !tag => plain.push(c),
                    _ => {}
                }
            }
            Some(plain)
        })?;
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let line: String = line.chars().take(200).collect();
    (!line.is_empty() && !crate::credentials::contains_secret(&line)).then_some(line)
}

/// One step of the conversation in a question.
#[derive(Debug)]
enum Step<'a> {
    Words {
        person: bool,
        parts: Vec<Part<'a>>,
    },
    /// Claude's own notes. Only Claude reads them again.
    Thought(&'a Value),
    Call {
        id: &'a str,
        name: &'a str,
        input: &'a str,
    },
    Done {
        id: &'a str,
        output: &'a str,
    },
}

#[derive(Debug)]
enum Part<'a> {
    Text(&'a str),
    /// A data address, such as data:image/png;base64,…
    Image(&'a str),
}

fn steps(request: &Value) -> Result<Vec<Step<'_>>> {
    if let Some(text) = request["input"].as_str() {
        return Ok(vec![Step::Words {
            person: true,
            parts: vec![Part::Text(text)],
        }]);
    }
    let rows = request["input"].as_array().context("Enter a question.")?;
    let mut steps = Vec::with_capacity(rows.len());
    for row in rows {
        let text = |key: &str| row[key].as_str().unwrap_or_default();
        steps.push(match row["type"].as_str() {
            Some("function_call") => Step::Call {
                id: text("call_id"),
                name: text("name"),
                input: text("arguments"),
            },
            Some("function_call_output") => Step::Done {
                id: text("call_id"),
                output: text("output"),
            },
            Some("reasoning") => match row.get("claude") {
                Some(block) => Step::Thought(block),
                None => continue,
            },
            _ => {
                let parts = match row["content"].as_array() {
                    None => vec![Part::Text(text("content"))],
                    Some(parts) => parts
                        .iter()
                        .filter_map(|part| match part["type"].as_str() {
                            Some("input_image") => part["image_url"].as_str().map(Part::Image),
                            _ => part["text"].as_str().map(Part::Text),
                        })
                        .collect(),
                };
                Step::Words {
                    person: row["role"] == "user",
                    parts,
                }
            }
        });
    }
    Ok(steps)
}

fn tools(request: &Value) -> &[Value] {
    request["tools"].as_array().map_or(&[], Vec::as_slice)
}

/// The form that the answer has to have.
fn format(request: &Value) -> Option<&Value> {
    request["text"]["format"]
        .as_object()
        .filter(|format| format.get("type").is_some_and(|kind| kind == "json_schema"))
        .map(|_| &request["text"]["format"])
}

fn in_words(format: &Value) -> String {
    format!(
        "\n\nAnswer with one JSON object and nothing else. It has to match this JSON schema:\n{}",
        format["schema"]
    )
}

/// The object in an answer that came with a code fence or a sentence around it.
fn object(text: &str) -> &str {
    let text = text.trim();
    match (text.find('{'), text.rfind('}')) {
        (Some(start), Some(end)) if start < end => &text[start..=end],
        _ => text,
    }
}

fn words(text: impl Into<String>) -> Value {
    json!({"type": "message", "role": "assistant",
        "content": [{"type": "output_text", "text": text.into()}]})
}

fn call(id: &str, name: &str, input: impl Into<String>) -> Value {
    json!({"type": "function_call", "call_id": id, "name": name, "arguments": input.into()})
}

fn answer(output: Vec<Value>, complete: bool, used: [u64; 3]) -> Value {
    let [input, cached, written] = used;
    json!({
        "status": if complete { "completed" } else { "incomplete" },
        "output": output,
        "usage": {
            "input_tokens": input,
            "input_tokens_details": {"cached_tokens": cached},
            "output_tokens": written,
        },
    })
}
