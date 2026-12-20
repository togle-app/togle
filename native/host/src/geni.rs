use anyhow::{Result, bail, ensure};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use togle_session::{GeniChatMessage, GeniConnection, GeniResponse, Reply, SecretText};

#[cfg(feature = "geni-api")]
pub(crate) mod api;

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

pub struct Geni {
    root: PathBuf,
    next_ticket: u64,
    answers: BTreeMap<(u64, u64), Receiver<Result<GeniResponse>>>,
}

impl Geni {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            next_ticket: 0,
            answers: BTreeMap::new(),
        }
    }

    pub fn connection(&self) -> Result<GeniConnection> {
        #[cfg(feature = "geni-api")]
        {
            let selection = self.selection()?;
            let (model, context) = if selection.profile.is_some() {
                (None, Some(selection.context))
            } else if let Some(credential) = api::load(&self.root)? {
                (Some(credential.model), Some(credential.context))
            } else {
                (None, None)
            };
            Ok(GeniConnection {
                available: true,
                model,
                profile: selection.profile,
                context,
            })
        }
        #[cfg(not(feature = "geni-api"))]
        {
            Ok(GeniConnection {
                available: false,
                model: None,
                profile: None,
                context: None,
            })
        }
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
        #[cfg(feature = "geni-api")]
        {
            use anyhow::Context;
            Ok(api::load(&self.root)?
                .context("Connect an OpenAI API model in Settings")?
                .context)
        }
        #[cfg(not(feature = "geni-api"))]
        {
            bail!("Connect a model in a Native Dev desktop host")
        }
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
            crate::local::profile(togle_session::Provider::Codex, &profile)?;
            self.save_profile_choice(Some(&profile))?;
            self.connection()
        }
        #[cfg(not(feature = "geni-api"))]
        {
            let _ = profile;
            bail!("Connect a model in a Native Dev desktop host")
        }
    }

    pub fn ask(
        &mut self,
        client: u64,
        messages: Vec<GeniChatMessage>,
        meeting: bool,
        profiles: &mut crate::codex::Profiles,
    ) -> Result<u64> {
        #[cfg(feature = "geni-api")]
        {
            use anyhow::Context;
            ensure!(
                !self.answers.keys().any(|(owner, _)| *owner == client),
                "Geni is still answering"
            );
            ensure!(self.answers.len() < 8, "Geni is busy");
            ensure!(
                messages.len() <= 13
                    && messages.last().is_some_and(|message| message.user)
                    && messages
                        .iter()
                        .all(|message| !message.text.trim().is_empty()
                            && message.text.len() <= 8_000),
                "Enter a message up to 8 KB"
            );
            let profile = if meeting {
                None
            } else {
                self.selection()?
                    .profile
                    .map(|id| profiles.geni(&id))
                    .transpose()?
            };
            let credential = if profile.is_none() {
                Some(api::load(&self.root)?.context("Connect an OpenAI API model in Settings")?)
            } else {
                None
            };
            let (answer, response) = std::sync::mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let result = if let Some(profile) = profile {
                    profile.ask(messages, meeting)
                } else if let Some(credential) = credential {
                    api::ask(credential, messages, meeting)
                } else {
                    unreachable!("A Geni connection was selected")
                };
                let _ = answer.send(result);
            });
            self.next_ticket += 1;
            self.answers.insert((client, self.next_ticket), response);
            Ok(self.next_ticket)
        }
        #[cfg(not(feature = "geni-api"))]
        {
            let _ = (client, messages, meeting, profiles, self.next_ticket);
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
        match response.unwrap().try_recv() {
            Ok(outcome) => {
                self.answers.remove(&key);
                Ok(Reply::GeniAnswer(outcome?))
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
    }

    pub fn busy(&self) -> bool {
        !self.answers.is_empty()
    }
}
