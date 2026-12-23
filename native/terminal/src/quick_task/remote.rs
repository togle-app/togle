//! Paired destinations use the host's serialized device requests. Discovery
//! can be discarded on a device switch. A send is never retried implicitly.
use super::{Call, Choice, Draft, PairedReceipt, view::Recipient};
use crate::agent_group::paired::Target;
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{SessionNames, is_agent_report};
use togle_session::SharedGroupChange;
use togle_session::{
    Action, AgentProfile, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup, Reply,
    SharedSession,
};

mod places;
pub(super) use places::FolderAsk;

enum Request {
    Sessions,
    Profiles,
    Folders,
    NewFolder,
    Start,
    Review(String),
    Sending(String, bool),
}

pub(super) struct Remote {
    pub device: String,
    pub name: String,
    target: Option<Target>,
    choose_profile: bool,
    sessions: Vec<SharedSession>,
    setup: Option<DeviceAgentSetup>,
    /// The first report is here. Later ones replace it without a gap.
    loaded: bool,
    pending: Option<(u64, Request)>,
    starting: Option<(String, Instant)>,
    checked: Option<Instant>,
    places: places::Places,
    pub error: Option<String>,
}

impl Remote {
    pub fn new(device: String, name: String) -> Self {
        Self {
            device,
            name,
            target: None,
            choose_profile: false,
            sessions: vec![],
            setup: None,
            loaded: false,
            pending: None,
            starting: None,
            checked: None,
            places: places::Places::default(),
            error: None,
        }
    }

    pub fn for_group(target: Target) -> Self {
        let mut remote = Self::new(target.device.clone(), target.host.clone());
        remote.target = Some(target);
        remote.choose_profile = true;
        remote
    }

    pub fn group_name(&self) -> Option<&str> {
        self.target
            .as_ref()
            .map(|target| target.group.name.as_str())
    }

    pub fn sending(&self) -> bool {
        self.starting.is_some()
            || matches!(
                self.pending,
                Some((
                    _,
                    Request::Start | Request::Review(_) | Request::Sending(..)
                ))
            )
    }

    pub fn can_create_tasks(&self) -> bool {
        self.setup.as_ref().is_some_and(|setup| setup.create_tasks)
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some() && !self.loaded
    }

    /// The agents that take a message now.
    pub fn recipients(&self) -> Vec<Recipient> {
        let names = SessionNames::paired(&self.sessions);
        let open = self.sessions.iter().filter(|row| {
            self.target.is_none()
                && is_agent_report(&row.agent, row.can_read)
                && row.can_send
                && row.can_read
                && !matches!(row.state.as_str(), "stopped" | "ended" | "offline")
        });
        super::view::shared_recipients(open, &names)
    }

    /// The accounts of agents that are installed there.
    pub fn profiles(&self) -> Vec<&AgentProfile> {
        let Some(setup) = &self.setup else {
            return Vec::new();
        };
        let installed = |profile: &&AgentProfile| {
            let mut agents = setup.agents.iter();
            agents.any(|agent| agent.provider == profile.provider && agent.installed)
        };
        setup.profiles.iter().filter(installed).collect()
    }

    pub fn offers(&self, choice: &Choice) -> bool {
        let mut profiles = self.profiles().into_iter().map(Choice::profile);
        let mut recipients = self.recipients().into_iter();
        profiles.any(|one| one == *choice) || recipients.any(|one| one.choice == *choice)
    }

    fn list(&self) -> Action {
        Action::StartDeviceRead {
            device: self.device.clone(),
            task: None,
            include_setup: true,
            rich_chat: false,
        }
    }

    fn review(&self, task: &str) -> Action {
        Action::StartDeviceRead {
            device: self.device.clone(),
            task: Some(task.into()),
            include_setup: false,
            rich_chat: true,
        }
    }

    fn agent(&self, request: DeviceAgentRequest) -> Action {
        Action::StartDeviceAgentRequest {
            device: self.device.clone(),
            request,
        }
    }

    fn issue(
        &mut self,
        call: &mut Call<'_>,
        action: Action,
        request: Request,
    ) -> Result<(), String> {
        let ticket = match call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) if !matches!(request, Request::Sending(..)) => {
                ticket
            }
            Ok(Reply::DeviceChatTicket { ticket, .. })
                if matches!(request, Request::Sending(..)) =>
            {
                ticket
            }
            Ok(Reply::Error(error)) => return Err(error),
            _ => {
                return Err(
                    "The device did not confirm the request. Check Agents before retrying.".into(),
                );
            }
        };
        self.pending = Some((ticket, request));
        Ok(())
    }

    pub fn submit(&mut self, call: &mut Call<'_>, choice: &Choice) -> Result<(), String> {
        if self.sending() || !self.offers(choice) {
            return Err("Refresh the selected destination before sending.".into());
        }
        // A list that is under way can wait. The message cannot.
        self.pending = None;
        self.error = None;
        match choice {
            Choice::Remote(task) => {
                self.issue(call, self.review(task), Request::Review(task.clone()))
            }
            Choice::Profile(provider, id) => {
                let provider = *provider;
                let profile = id.clone();
                let request = if let Some(target) = &self.target {
                    target.request(SharedGroupChange::Start {
                        member: target.group.member,
                        provider,
                        profile,
                    })
                } else {
                    DeviceAgentRequest::Start {
                        provider,
                        profile,
                        folder: self.places.chosen.clone().unwrap_or_default(),
                    }
                };
                self.issue(call, self.agent(request), Request::Start)
            }
            Choice::Local(..) => Err("Choose a conversation on this device.".into()),
        }
    }

    pub fn poll(
        &mut self,
        call: &mut Call<'_>,
        draft: &Draft,
        choice: &mut Option<Choice>,
    ) -> Option<(String, PairedReceipt)> {
        if self.poll_folder(call) {
            return None;
        }
        let launching = matches!(self.pending, Some((_, Request::Start)));
        match self.advance(call, draft, choice) {
            Ok(result) => result,
            Err(error) => {
                self.pending = None;
                self.starting = None;
                if launching {
                    // The agents are still the same. Someone looks and chooses.
                    *choice = None;
                } else {
                    self.sessions.clear();
                    self.setup = None;
                    self.loaded = false;
                }
                self.checked = Some(Instant::now());
                self.error = Some(error);
                None
            }
        }
    }

    fn advance(
        &mut self,
        call: &mut Call<'_>,
        draft: &Draft,
        choice: &mut Option<Choice>,
    ) -> Result<Option<(String, PairedReceipt)>, String> {
        let Some((ticket, request)) = self.pending.take() else {
            if let Some((task, since)) = self.starting.clone() {
                if since.elapsed() > Duration::from_secs(30) {
                    return Err(
                        "The new session is still starting. Your draft is here when it is ready."
                            .into(),
                    );
                }
                if self
                    .checked
                    .is_none_or(|last| last.elapsed() >= Duration::from_millis(650))
                {
                    self.checked = Some(Instant::now());
                    self.issue(call, self.review(&task), Request::Review(task))?;
                }
            } else if self
                .checked
                .is_none_or(|last| last.elapsed() > Duration::from_secs(12))
            {
                self.checked = Some(Instant::now());
                self.issue(call, self.list(), Request::Sessions)?;
            }
            return Ok(None);
        };
        let reply = match call(Action::DeviceRead { ticket }) {
            Ok(Reply::DeviceReadPending) => {
                self.pending = Some((ticket, request));
                return Ok(None);
            }
            Ok(Reply::Error(error)) => return Err(error),
            Ok(reply) => reply,
            Err(_) => return Err("The connection changed. Check Agents before retrying.".into()),
        };
        match (request, reply) {
            (
                Request::Sessions,
                Reply::PairedSessions {
                    sessions,
                    can_setup,
                    group_access,
                    ..
                },
            ) => {
                if let Some(target) = &self.target {
                    let current = can_setup
                        && group_access.is_some_and(|access| {
                            access.revision == target.revision
                                && access.projects.contains(&target.group.member)
                                && sessions.iter().any(|row| {
                                    row.key == target.group.member.to_string()
                                        && row.group.as_ref() == Some(&target.group)
                                })
                        });
                    if !current {
                        *choice = None;
                        return Err("This shared project or its permissions changed. Choose the project again in Agents. Your draft is here.".into());
                    }
                }
                self.sessions = sessions;
                if can_setup {
                    self.issue(
                        call,
                        self.agent(DeviceAgentRequest::Inventory),
                        Request::Profiles,
                    )?;
                } else {
                    self.setup = None;
                    self.loaded = true;
                }
            }
            (Request::Profiles, Reply::DeviceAgentResult(DeviceAgentResult::Setup(setup))) => {
                self.setup = Some(setup);
                self.loaded = true;
                if std::mem::take(&mut self.choose_profile) && choice.is_none() {
                    *choice = self.profiles().first().map(|first| Choice::profile(first));
                }
            }
            (Request::Start, Reply::DeviceAgentResult(DeviceAgentResult::Started(task))) => {
                self.target = None;
                *choice = Some(Choice::Remote(task.clone()));
                self.starting = Some((task, Instant::now()));
                self.checked = None;
            }
            (Request::Review(task), Reply::PairedChat(view)) => {
                if !view.can_send && self.starting.is_some() {
                    return Ok(None);
                }
                if !view.can_send {
                    return Err("This conversation no longer accepts messages.".into());
                }
                if view.conversation.is_none() {
                    return Err("Refresh this chat on the paired computer before sending.".into());
                }
                let image = draft.files.one_picture();
                if image.is_some() && !view.accepts_image {
                    return Err(
                        "This conversation cannot receive images. Your draft is still here.".into(),
                    );
                }
                let link_task = self.starting.take().is_some_and(|(id, _)| id == task)
                    && self.can_create_tasks();
                self.issue(
                    call,
                    Action::StartPairedMessage {
                        device: self.device.clone(),
                        message: togle_session::PairedMessage {
                            task: task.clone(),
                            text: draft.text.clone(),
                            image,
                            conversation: view.conversation,
                            link_task,
                        },
                    },
                    Request::Sending(task, link_task),
                )?;
            }
            (Request::Sending(task, true), Reply::PairedTaskCreated { id, scope })
                if id != 0 && !scope.is_empty() =>
            {
                return Ok(Some((task, PairedReceipt::Linked { id, scope })));
            }
            (Request::Sending(task, link), Reply::Ok) => {
                return Ok(Some((
                    task,
                    if link {
                        PairedReceipt::Missing
                    } else {
                        PairedReceipt::Message
                    },
                )));
            }
            (_, Reply::DeviceAgentResult(DeviceAgentResult::Error(error))) => return Err(error),
            (_, Reply::DeviceAgentResult(DeviceAgentResult::Unavailable)) => {
                return Err("This computer withdrew agent setup access.".into());
            }
            _ => {
                return Err(
                    "Could not confirm the request. Check the conversation before trying again."
                        .into(),
                );
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod groups;
#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{PairedChat, Provider};

    pub(super) fn remote() -> Remote {
        let mut remote = Remote::new("peer".into(), "Desktop".into());
        remote.sessions.push(SharedSession {
            key: "1".into(),
            group: None,
            agent: "claude".into(),
            profile_label: Some("Design".into()),
            updated_at: 0,
            waiting: false,
            title: "Test".into(),
            folder: "Shared".into(),
            state: "idle".into(),
            can_read: true,
            can_send: true,
            terminal: false,
            elsewhere: false,
            mine: true,
        });
        remote
    }

    #[test]
    fn repeated_destinations_stay_distinct_and_plain_shells_cannot_receive_a_draft() {
        let mut remote = remote();
        let mut other = remote.sessions[0].clone();
        other.key = "8".into();
        remote.sessions.push(other.clone());
        other.key = "9".into();
        other.agent = "terminal".into();
        remote.sessions.push(other);
        let rows = remote.recipients();
        let titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["#1 · Test", "#8 · Test"]);
        assert_eq!(rows[1].choice, Choice::Remote("8".into()));
        assert_eq!(rows[1].note, "Claude Code · Design · Shared · Idle");
        remote.sessions[1].state = "stopped".into();
        assert_eq!(remote.recipients().len(), 1);
        for key in ["8", "9"] {
            assert!(
                remote
                    .submit(&mut |_| unreachable!(), &Choice::Remote(key.into()))
                    .is_err()
            );
        }
    }

    pub(super) fn setup() -> DeviceAgentSetup {
        use togle_session::{AgentProfile, DeviceAgent};
        DeviceAgentSetup {
            create_tasks: false,
            browse_folders: true,
            folder: "Project".into(),
            agents: Provider::ALL
                .into_iter()
                .map(|provider| DeviceAgent {
                    provider,
                    installed: true,
                    can_install: false,
                    installing: false,
                    install_progress: None,
                    install_error: None,
                })
                .collect(),
            profiles: Provider::ALL
                .into_iter()
                .map(|provider| AgentProfile {
                    provider,
                    id: "one".into(),
                    name: "Personal".into(),
                })
                .collect(),
        }
    }

    #[test]
    fn new_paired_chats_verify_profile_and_conversation_before_sending_the_image() {
        for (allow, confirmed) in [(false, false), (true, true), (true, false)] {
            let mut remote = remote();
            remote.setup = Some(DeviceAgentSetup {
                create_tasks: allow,
                ..setup()
            });
            assert_eq!((remote.recipients().len(), remote.profiles().len()), (1, 3));
            let mut choice = Some(Choice::Profile(Provider::Hermes, "one".into()));
            let file = tempfile::NamedTempFile::new().unwrap().into_temp_path();
            let path = file.to_path_buf();
            let mut draft = Draft {
                text: "Check this picture".into(),
                ..Draft::default()
            };
            draft.files.add_own(file).unwrap();
            let mut sends = 0;
            let mut call = |action| {
                Ok(match action {
                    Action::StartDeviceAgentRequest {
                        device,
                        request:
                            DeviceAgentRequest::Start {
                                provider,
                                profile,
                                folder,
                            },
                    } => {
                        assert_eq!(device, "peer");
                        assert_eq!((provider, profile), (Provider::Hermes, "one".into()));
                        assert_eq!(folder, "", "the shared folder itself");
                        Reply::DeviceReadTicket(10)
                    }
                    Action::DeviceRead { ticket: 10 } => {
                        Reply::DeviceAgentResult(DeviceAgentResult::Started("201".into()))
                    }
                    Action::StartDeviceRead {
                        device,
                        task,
                        rich_chat: true,
                        ..
                    } => {
                        assert_eq!((device, task), ("peer".into(), Some("201".into())));
                        Reply::DeviceReadTicket(11)
                    }
                    Action::DeviceRead { ticket: 11 } => Reply::PairedChat(Box::new(PairedChat {
                        can_send: true,
                        accepts_image: true,
                        conversation: Some("a".repeat(64)),
                        ..Default::default()
                    })),
                    Action::StartPairedMessage {
                        device,
                        message:
                            togle_session::PairedMessage {
                                task,
                                conversation,
                                image,
                                text,
                                link_task,
                            },
                    } => {
                        assert_eq!(link_task, allow);
                        assert_eq!((device, task), ("peer".into(), "201".into()));
                        assert_eq!(conversation, Some("a".repeat(64)));
                        assert_eq!(image.as_ref(), Some(&path));
                        assert_eq!(text, "Check this picture");
                        sends += 1;
                        Reply::DeviceChatTicket {
                            ticket: 12,
                            message_id: Some("receipt".into()),
                        }
                    }
                    Action::DeviceRead { ticket: 12 } if confirmed => Reply::PairedTaskCreated {
                        id: 15,
                        scope: "peer-scope".into(),
                    },
                    Action::DeviceRead { ticket: 12 } => Reply::Ok,
                    _ => panic!("unexpected Quick Task operation"),
                })
            };
            remote.submit(&mut call, choice.as_ref().unwrap()).unwrap();
            for _ in 0..3 {
                assert!(remote.poll(&mut call, &draft, &mut choice).is_none());
                assert!(remote.sending() && path.exists());
            }
            assert_eq!(
                remote.poll(&mut call, &draft, &mut choice),
                Some((
                    "201".into(),
                    if confirmed {
                        PairedReceipt::Linked {
                            id: 15,
                            scope: "peer-scope".into(),
                        }
                    } else if allow {
                        PairedReceipt::Missing
                    } else {
                        PairedReceipt::Message
                    }
                ))
            );
            assert_eq!(sends, 1);
            assert!(!remote.sending());
        }
    }

    #[test]
    fn only_the_selected_host_can_accept_a_reply_and_revocation_blocks_it() {
        let mut remote = remote();
        let mut choice = Some(Choice::Remote("1".into()));
        assert!(
            remote
                .submit(&mut |_| unreachable!(), &Choice::Local(1, 20))
                .is_err()
        );
        assert!(
            remote
                .submit(
                    &mut |_| unreachable!(),
                    &Choice::Profile(Provider::Hermes, "personal".into())
                )
                .is_err()
        );
        let mut call = |action| {
            Ok(match action {
                Action::StartDeviceRead { device, task, .. } => {
                    assert_eq!(device, "peer");
                    assert_eq!(task.as_deref(), Some("1"));
                    Reply::DeviceReadTicket(4)
                }
                Action::DeviceRead { ticket: 4 } => Reply::PairedChat(Box::default()),
                _ => panic!("a revoked Chat must not send"),
            })
        };
        remote.submit(&mut call, choice.as_ref().unwrap()).unwrap();
        assert!(
            remote
                .poll(&mut call, &Draft::default(), &mut choice)
                .is_none()
        );
        assert!(remote.error.is_some() && remote.recipients().is_empty());
    }
}
