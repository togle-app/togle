use anyhow::{Result, bail, ensure};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use togle_session::{GeniChatMessage, GeniConnection, GeniResponse, Reply, SecretText};

#[cfg(feature = "geni-api")]
pub(crate) mod account;
#[cfg(feature = "geni-api")]
pub(crate) mod api;
#[cfg(feature = "geni-api")]
mod assistant;
#[cfg(feature = "geni-api")]
pub(crate) mod checks;
#[cfg(feature = "geni-api")]
pub(crate) mod goals;
#[cfg(feature = "geni-api")]
mod history;
#[cfg(feature = "geni-api")]
mod memory;
#[cfg(feature = "geni-api")]
pub(crate) mod models;
#[cfg(feature = "geni-api")]
mod skills;
#[cfg(feature = "geni-api")]
pub(crate) mod subjects;
#[cfg(feature = "geni-api")]
pub(crate) mod workspace;

#[cfg(feature = "geni-api")]
#[derive(serde::Deserialize, serde::Serialize)]
struct Selection {
    profile: Option<String>,
    context: String,
}

#[cfg(feature = "geni-api")]
fn new_context() -> Result<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random)
        .map_err(|_| anyhow::anyhow!("Could not prepare the Geni connection"))?;
    Ok(format!("{:032x}", u128::from_le_bytes(random)))
}

/// Only the desktop assistant may propose navigation. Other conversations
/// receive no UI tools, including when the selected provider is Codex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AskMode {
    Desktop,
    #[cfg(feature = "geni-api")]
    Workspace,
    #[cfg(feature = "geni-api")]
    Goal,
    #[cfg(feature = "geni-api")]
    Subjects,
    Skill,
    Meeting,
    #[cfg(feature = "geni-api")]
    Inbox {
        service: togle_session::Service,
        draft: bool,
    },
    #[cfg(feature = "reach-setup")]
    Phone,
}

#[cfg(feature = "geni-api")]
impl AskMode {
    fn uses_chat_model(self) -> bool {
        match self {
            Self::Desktop | Self::Workspace | Self::Goal | Self::Skill => true,
            #[cfg(feature = "reach-setup")]
            Self::Phone => true,
            Self::Meeting | Self::Subjects | Self::Inbox { .. } => false,
        }
    }
}

/// Only clients that have loaded a conversation submit its revision.
/// Legacy requests and private meeting turns carry no chat revision.
#[derive(Default)]
pub(crate) struct ChatOptions {
    pub history: Option<String>,
    pub skill: Option<togle_session::skills::SkillRevision>,
}

/// Only an answer collected in its original session can teach a habit.
/// Dropping a pending turn also drops its observation.
#[derive(Debug)]
pub(crate) struct Turn {
    pub answer: Receiver<Result<GeniResponse>>,
    #[cfg(feature = "geni-api")]
    pub workspace: Option<workspace::Plan>,
    #[cfg(feature = "geni-api")]
    observation: Option<memory::Observation>,
    #[cfg(feature = "geni-api")]
    history: Option<history::Pending>,
}

impl Turn {
    pub fn delivered(
        &self,
        _geni: &Geni,
        _answer: &str,
    ) -> Result<Option<togle_session::geni_history::Receipt>> {
        #[cfg(feature = "geni-api")]
        {
            // A read-only or unavailable store must not lose an answer.
            // Clearing a pending chat also discards its learning signal.
            let receipt = match &self.history {
                Some(turn) => turn.record(_geni, _answer)?,
                None => None,
            };
            if let Some(observation) = &self.observation {
                let _ = observation.record(_geni);
            }
            Ok(receipt)
        }
        #[cfg(not(feature = "geni-api"))]
        Ok(None)
    }

    #[cfg(all(test, feature = "reach-setup"))]
    pub fn fixture(answer: Receiver<Result<GeniResponse>>) -> Self {
        Self {
            answer,
            #[cfg(feature = "geni-api")]
            workspace: None,
            #[cfg(feature = "geni-api")]
            observation: None,
            #[cfg(feature = "geni-api")]
            history: None,
        }
    }
}

pub struct Geni {
    #[cfg(feature = "geni-api")]
    catalog: models::Catalog,
    #[cfg(feature = "geni-api")]
    expiry: memory::Expiry,
    root: PathBuf,
    next_ticket: u64,
    #[cfg(feature = "geni-api")]
    plans: goals::Plans,
    #[cfg(all(feature = "geni-api", feature = "reach-setup"))]
    shared: goals::remote::Pending,
    answers: BTreeMap<(u64, u64), Turn>,
    /// Stopped questions whose model request may still be running.
    stopped: Vec<Receiver<Result<GeniResponse>>>,
}

impl Geni {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            next_ticket: 0,
            #[cfg(feature = "geni-api")]
            plans: goals::Plans::default(),
            #[cfg(all(feature = "geni-api", feature = "reach-setup"))]
            shared: goals::remote::Pending::default(),
            #[cfg(feature = "geni-api")]
            catalog: models::Catalog::default(),
            #[cfg(feature = "geni-api")]
            expiry: memory::Expiry::default(),
            answers: BTreeMap::new(),
            stopped: Vec::new(),
        }
    }

    #[cfg(feature = "geni-api")]
    fn active(&self) -> Result<(GeniConnection, Option<api::Credential>)> {
        let selection = self.selection()?;
        let credential = if selection.profile.is_some() {
            None
        } else {
            api::load(&self.root)?
        };
        let context = if selection.profile.is_some() {
            Some(selection.context)
        } else {
            credential.as_ref().map(|value| value.context.clone())
        };
        let mut connection = GeniConnection {
            available: true,
            memory: context.is_some(),
            history: context.is_some(),
            model: credential.as_ref().map(|value| value.model.clone()),
            profile: selection.profile,
            context,
            chat_model: None,
            assistant: None,
        };
        if connection.connected() {
            connection.assistant = Some(assistant::current(&self.root, &connection)?);
        }
        Ok((connection, credential))
    }

    pub fn connection(&self) -> Result<GeniConnection> {
        #[cfg(feature = "geni-api")]
        {
            let (mut connection, _) = self.active()?;
            if connection.connected() {
                connection.chat_model = Some(models::current(&self.root, &connection)?);
            }
            Ok(connection)
        }
        #[cfg(not(feature = "geni-api"))]
        {
            Ok(GeniConnection {
                available: false,
                memory: false,
                history: false,
                model: None,
                profile: None,
                context: None,
                assistant: None,
                chat_model: None,
            })
        }
    }

    #[cfg(not(feature = "geni-api"))]
    pub(crate) fn skills(
        &self,
        _: togle_session::skills::SkillCommand,
    ) -> Result<togle_session::skills::SkillResult> {
        bail!("Skills are unavailable on this host.")
    }

    #[cfg(not(feature = "geni-api"))]
    pub(crate) fn expand_skill(
        &self,
        _: &togle_session::skills::SkillRevision,
        _: &mut [GeniChatMessage],
    ) -> Result<()> {
        bail!("Skills are unavailable on this host.")
    }

    pub fn save(&self, model: String, key: SecretText) -> Result<GeniConnection> {
        #[cfg(feature = "geni-api")]
        {
            ensure!(
                !self.busy(),
                "Finish the current Geni request before switching connections"
            );
            api::save(&self.root, model, key)?;
            self.save_profile_choice(None)?;
            self.connection()
        }
        #[cfg(not(feature = "geni-api"))]
        {
            let _ = (&self.root, model, key);
            bail!("Connect a model in a Native Dev desktop host")
        }
    }

    #[cfg(feature = "geni-api")]
    fn selection(&self) -> Result<Selection> {
        use std::fs::File;
        match File::open(self.root.join("geni-connection.json")) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Selection {
                profile: None,
                context: "default-api".into(),
            }),
            Err(error) => Err(error.into()),
        }
    }

    pub fn meeting_context(&self) -> Result<String> {
        use anyhow::Context;
        self.connection()?
            .context
            .context("Connect an AI model in Settings")
    }

    #[cfg(feature = "geni-api")]
    fn save_profile_choice(&self, profile: Option<&str>) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        let selection = Selection {
            profile: profile.map(str::to_owned),
            context: new_context()?,
        };
        serde_json::to_writer(file.as_file_mut(), &selection)?;
        file.as_file().sync_all()?;
        file.persist(self.root.join("geni-connection.json"))?;
        Ok(())
    }

    pub fn use_profile(&self, profile: String) -> Result<GeniConnection> {
        #[cfg(feature = "geni-api")]
        {
            ensure!(
                !self.busy(),
                "Finish the current Geni request before switching connections"
            );
            account::profile(&self.root, &profile)?;
            self.save_profile_choice(Some(&profile))?;
            self.connection()
        }
        #[cfg(not(feature = "geni-api"))]
        {
            let _ = profile;
            bail!("Connect a model in a Native Dev desktop host")
        }
    }

    pub(crate) fn begin_chat(
        &self,
        mut messages: Vec<GeniChatMessage>,
        mode: AskMode,
        context: Option<&str>,
        options: ChatOptions,
        profiles: &mut crate::codex::Profiles,
    ) -> Result<Turn> {
        #[cfg(feature = "geni-api")]
        let pending = if let Some(at) = options.history.as_deref() {
            let context =
                context.ok_or_else(|| anyhow::anyhow!(togle_session::geni_history::CHANGED))?;
            let question = messages
                .last()
                .filter(|m| m.user)
                .ok_or_else(|| anyhow::anyhow!("Enter a question."))?;
            let (pending, transcript) =
                history::Pending::prepare(self, context, at, &question.text)?;
            // The desktop owns every earlier turn, also for older clients
            // that still include a transcript with their last question.
            messages = transcript;
            Some(pending)
        } else {
            None
        };
        #[cfg(not(feature = "geni-api"))]
        let _ = options.history;
        let mode = if let Some(skill) = options.skill.as_ref() {
            self.expand_skill(skill, &mut messages)?;
            AskMode::Skill
        } else {
            mode
        };
        let turn = self.start(
            messages,
            mode,
            context,
            profiles,
            #[cfg(feature = "geni-api")]
            memory::Source {
                skill: options.skill.as_ref(),
                pending: pending.as_ref(),
            },
        )?;
        Ok(Turn {
            #[cfg(feature = "geni-api")]
            history: pending,
            ..turn
        })
    }

    pub(crate) fn ask(
        &mut self,
        client: u64,
        options: ChatOptions,
        messages: Vec<GeniChatMessage>,
        mode: AskMode,
        context: Option<&str>,
        profiles: &mut crate::codex::Profiles,
    ) -> Result<u64> {
        self.available(client)?;
        let response = self.begin_chat(messages, mode, context, options, profiles)?;
        Ok(self.enqueue(client, response))
    }

    fn available(&mut self, client: u64) -> Result<()> {
        self.stopped
            .retain(|answer| matches!(answer.try_recv(), Err(TryRecvError::Empty)));
        ensure!(
            !self.answers.keys().any(|(owner, _)| *owner == client),
            "Geni is still answering"
        );
        ensure!(self.answers.len() + self.stopped.len() < 8, "Geni is busy");
        Ok(())
    }

    /// The answer to a stopped question is never saved, learned from or
    /// turned into an action.
    pub fn cancel(&mut self, client: u64, ticket: u64) {
        if let Some(turn) = self.answers.remove(&(client, ticket)) {
            self.stopped.push(turn.answer);
        }
    }

    fn enqueue(&mut self, client: u64, response: Turn) -> u64 {
        self.next_ticket += 1;
        self.answers.insert((client, self.next_ticket), response);
        self.next_ticket
    }

    /// Bind the check to the exact credential or profile moved into the worker.
    /// A change of provider must never forward an existing conversation.
    fn start(
        &self,
        messages: Vec<GeniChatMessage>,
        mode: AskMode,
        context: Option<&str>,
        profiles: &mut crate::codex::Profiles,
        #[cfg(feature = "geni-api")] source: memory::Source<'_>,
    ) -> Result<Turn> {
        #[cfg(feature = "geni-api")]
        {
            use anyhow::Context;
            validate_messages(&messages)?;
            if mode.uses_chat_model() {
                ensure!(
                    !messages
                        .iter()
                        .any(|m| m.user && crate::credentials::contains_secret(&m.text)),
                    togle_session::credentials::PRIVATE_PROMPT
                );
            }
            let (active, credential) = self.active()?;
            let actual = active
                .context
                .as_deref()
                .context("Connect an AI model in Settings")?;
            ensure!(
                context.is_none_or(|wanted| wanted == actual),
                "The Geni connection changed. Open Ask Geni again to continue."
            );
            let name = active
                .assistant
                .as_ref()
                .context("Assistant settings are unavailable.")?
                .name
                .clone();
            let model = if mode.uses_chat_model() {
                models::current(&self.root, &active)?.id
            } else {
                None
            };
            let mut messages = messages;
            let observation = context.and_then(|_| {
                memory::prepare(&self.root, &active, mode, &mut messages, source)
                    .ok()
                    .flatten()
            });
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            if let Some(id) = active.profile {
                let profile = profiles.geni(&id)?;
                std::thread::spawn(move || {
                    let _ = send.send(profile.ask(messages, mode, model, &name));
                });
            } else {
                let mut credential = credential.context("Connect an AI model in Settings")?;
                if let Some(id) = model {
                    credential.model = id;
                }
                std::thread::spawn(move || {
                    let _ = send.send(api::ask(credential, messages, mode, &name));
                });
            }
            Ok(Turn {
                answer: receive,
                workspace: None,
                observation,
                history: None,
            })
        }
        #[cfg(not(feature = "geni-api"))]
        {
            let _ = (messages, mode, context, profiles);
            bail!("Connect a model in a Native Dev desktop host")
        }
    }

    pub fn answer(&mut self, client: u64, ticket: u64) -> Result<Reply> {
        let key = (client, ticket);
        let response = self.answers.get(&key);
        ensure!(
            response.is_some(),
            "This Geni response is no longer available"
        );
        match response.unwrap().answer.try_recv() {
            Ok(outcome) => {
                let turn = self.answers.remove(&key);
                let response = outcome?;
                if let Some(turn) = turn
                    && let Some(receipt) = turn.delivered(self, &response.text)?
                {
                    return Ok(Reply::GeniSaved {
                        answer: response,
                        receipt,
                    });
                }
                Ok(Reply::GeniAnswer(response))
            }
            Err(TryRecvError::Empty) => Ok(Reply::GeniPending),
            Err(TryRecvError::Disconnected) => {
                self.answers.remove(&key);
                bail!("Geni did not return an answer")
            }
        }
    }

    pub fn disconnect(&mut self, client: u64) {
        self.answers.retain(|(owner, _), _| *owner != client);
        #[cfg(feature = "geni-api")]
        self.plans.disconnect(client);
        #[cfg(all(feature = "geni-api", feature = "reach-setup"))]
        self.shared.disconnect(client);
    }

    pub fn busy(&self) -> bool {
        #[cfg(feature = "geni-api")]
        if self.plans.busy() {
            return true;
        }
        #[cfg(all(feature = "geni-api", feature = "reach-setup"))]
        if self.shared.delivering() {
            return true;
        }
        !self.answers.is_empty()
    }
}

#[cfg(feature = "geni-api")]
fn validate_messages(messages: &[GeniChatMessage]) -> Result<()> {
    ensure!(
        messages.len() <= 13
            && messages.last().is_some_and(|message| message.user)
            && messages
                .iter()
                .all(|message| { !message.text.trim().is_empty() && message.text.len() <= 8_000 }),
        "Enter a message up to 8 KB"
    );
    Ok(())
}

#[cfg(all(test, feature = "geni-api", feature = "reach-setup"))]
mod tests {
    use super::*;

    #[test]
    fn changing_the_selected_profile_invalidates_paired_and_meeting_questions() -> Result<()> {
        let root = tempfile::tempdir()?;
        let geni = Geni::new(root.path().into());
        for id in ["profile-one", "profile-two"] {
            let home = root.path().join("codex").join(id);
            std::fs::create_dir_all(&home)?;
            std::fs::write(
                home.join("togle-profile.json"),
                serde_json::to_vec(&serde_json::json!({"provider":"codex", "id":id, "name":id}))?,
            )?;
        }
        assert!(geni.use_profile("missing".into()).is_err());
        geni.use_profile("profile-one".into())?;
        let previous = geni.meeting_context()?;
        assert_eq!(
            geni.connection()?.context.as_deref(),
            Some(previous.as_str())
        );
        geni.use_profile("profile-two".into())?;
        assert_ne!(
            geni.connection()?.context.as_deref(),
            Some(previous.as_str())
        );
        let mut profiles = crate::codex::Profiles::default();
        for mode in [AskMode::Meeting, AskMode::Phone, AskMode::Desktop] {
            let result = geni.start(
                vec![GeniChatMessage {
                    user: true,
                    text: "Private message".into(),
                }],
                mode,
                Some(&previous),
                &mut profiles,
                memory::Source::default(),
            );
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("connection changed")
            );
        }
        Ok(())
    }

    #[cfg(feature = "reach-setup")]
    #[test]
    fn a_stopped_question_never_answers_and_counts_until_its_request_ends() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut geni = Geni::new(root.path().into());
        let ask = |geni: &mut Geni, client| {
            let (answer, waiting) = std::sync::mpsc::channel();
            (answer, geni.enqueue(client, Turn::fixture(waiting)))
        };
        let (answer, ticket) = ask(&mut geni, 1);
        assert!(geni.available(1).is_err());
        // Another window cannot stop this question.
        geni.cancel(2, ticket);
        assert!(matches!(geni.answer(1, ticket)?, Reply::GeniPending));
        geni.cancel(1, ticket);
        assert!(geni.answer(1, ticket).is_err());
        assert!(geni.available(1).is_ok());
        assert!(answer.send(Err(anyhow::anyhow!("late"))).is_ok());
        assert!(geni.answer(1, ticket).is_err());
        // Requests that still run keep their place in the limit of eight.
        let mut running = Vec::new();
        for client in 1..=8 {
            geni.available(client)?;
            let (answer, ticket) = ask(&mut geni, client);
            geni.cancel(client, ticket);
            running.push(answer);
        }
        assert!(geni.available(9).is_err());
        running.pop();
        assert!(geni.available(9).is_ok());
        Ok(())
    }
}
