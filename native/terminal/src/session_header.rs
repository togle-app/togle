//! Presentation for the active PTY. All state is derived from list reports.
//! Drawing a heading cannot acquire input, spawn an agent or stop a session.
use eframe::egui::{self, Ui};
use std::time::SystemTime;
use togle_native_terminal::{
    pages::{
        computers,
        session::{self as page, Header, Leads, Press, Tasks},
        team::{Room, Slot, command::Yolo},
    },
    theme::palette,
    ui::{
        AgentMark, CLI_PERMISSIONS, Density, MenuItem, STOPPED_PERMISSIONS, SessionStatus,
        YoloControl, YoloMode, age, menu, provider_for, title_without_provider,
    },
    view,
};
use togle_session::{AgentGroups, Provider, Session, SharedSession};

pub(crate) enum Intent {
    Task(u64),
    Archive(bool),
    Stop,
    EndCommands,
    HandBack,
    /// Something that reaches beyond this session.
    Press(Press),
}

/// What stands around the terminal.
#[derive(Clone, Copy, Default)]
pub(crate) struct Around<'a> {
    /// The session leads others, and this header is that of its page. It has
    /// the name of the Geni session.
    pub leads: Option<(&'a str, Leads)>,
    /// The list of sessions has no place beside it, so an arrow leads there.
    pub back: Option<&'a str>,
    /// The button of the list beside it, and whether that shows.
    pub list: Option<bool>,
    /// The button of the focus mode, and whether that is on.
    pub focus: Option<bool>,
    /// The Geni session that leads this one. True when it lies over another
    /// page.
    pub under: Option<(&'a str, bool)>,
}

/// What the window can do with the agent now.
#[derive(Default)]
pub(crate) struct Controls<'a> {
    pub stop: bool,
    pub hand_back: bool,
    /// Draws the switch for its permissions.
    pub permission: Option<Slot<'a>>,
}

/// The place of the header, over everything else of the session.
pub(crate) fn panel<R>(ctx: &egui::Context, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::TopBottomPanel::top("session-header")
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ctx, add)
        .inner
}

/// The width of that switch.
const PERMISSION: f32 = 76.;

/// What is said after that.
pub(crate) fn ended(commands: usize) -> String {
    match commands {
        0 => "The command had already ended.".into(),
        1 => "Ended the command that was running.".into(),
        _ => format!("Ended {commands} commands that were running."),
    }
}

pub(crate) struct Heading {
    pub archived: Option<bool>,
    pub unread: usize,
    title: String,
    /// The computer that runs it.
    pub computer: String,
    server: bool,
    location: String,
    provider: Option<Provider>,
    pub(super) detail: String,
    pub(super) model: Option<String>,
    updated: u64,
    status: SessionStatus,
    /// A command goes on after someone stopped the agent.
    pub commands: bool,
    pub tasks: Vec<(u64, String)>,
    /// A task can be linked to it.
    pub links: bool,
    /// It can lead other sessions.
    pub makes: bool,
}

impl Heading {
    /// Under a name of its own.
    pub fn called(mut self, name: &str) -> Self {
        name.clone_into(&mut self.title);
        self
    }

    pub fn local(
        session: &Session,
        groups: &AgentGroups,
        names: &togle_native_terminal::ui::SessionNames,
    ) -> Self {
        let title = names
            .display(&session.id.to_string(), &groups.title(session))
            .to_owned();
        let location = session.folder.display().to_string();
        let provider = session
            .cli
            .as_ref()
            .map(|p| p.provider)
            .or_else(|| session.imported.as_ref().map(|p| p.provider))
            .or_else(|| session.codex_profile.as_ref().map(|_| Provider::Codex));
        let profile = session
            .cli
            .as_ref()
            .map(|p| p.name.as_str())
            .or(session.codex_profile.as_deref());
        let detail = if session.sign_in {
            "Sign in".into()
        } else if let Some(provider) = provider {
            togle_native_terminal::ui::agent_caption(provider, profile)
        } else if let Some(program) = &session.program {
            program.name.clone()
        } else {
            "Terminal".to_owned()
        };
        Self {
            archived: None,
            unread: 0,
            title,
            computer: "This computer".to_owned(),
            server: false,
            location,
            provider,
            detail,
            model: None,
            updated: session.updated_at,
            status: SessionStatus::from_local(session),
            commands: session.commands_running,
            tasks: Vec::new(),
            links: false,
            makes: false,
        }
    }

    pub fn paired(
        row: &SharedSession,
        device: &togle_session::PairedHost,
        names: &togle_native_terminal::ui::SessionNames,
    ) -> Self {
        let provider = provider_for(&row.agent);
        let known = togle_native_terminal::ui::AgentMark::reported(&row.agent).is_some();
        let detail = match provider {
            Some(provider) => {
                togle_native_terminal::ui::agent_caption(provider, row.profile_label.as_deref())
            }
            None if known => row.agent.clone(),
            None => "Terminal".to_owned(),
        };
        Self {
            title: names.display(&row.key, &row.title).to_owned(),
            archived: None,
            unread: 0,
            computer: device.name.clone(),
            server: device.server,
            location: row.folder.clone(),
            provider,
            detail,
            model: None,
            updated: row.updated_at,
            status: SessionStatus::from_report(&row.state, row.waiting),
            commands: false,
            tasks: Vec::new(),
            links: true,
            makes: false,
        }
    }

    pub fn stopped(&mut self) {
        if self.status != SessionStatus::Failed {
            self.status = SessionStatus::Stopped;
        }
    }

    pub fn terminal_title(&self) -> Option<&'static str> {
        self.provider.map(Provider::label)
    }

    pub fn mark(&self) -> Option<AgentMark> {
        self.provider.map(AgentMark::from)
    }

    /// The same for an agent whose permissions its own CLI keeps. The line
    /// below its terminal says so while that shows.
    pub fn show_plain(&self, ui: &mut Ui, around: Around<'_>, terminal: bool) -> Option<Intent> {
        let reason = match self.status {
            SessionStatus::Stopped => STOPPED_PERMISSIONS,
            _ => CLI_PERMISSIONS,
        };
        let draw = move |ui: &mut Ui| {
            let mode = YoloMode::unavailable(reason);
            YoloControl::<()>::default().show(ui, Density::Desktop, mode, Yolo::default);
        };
        let controls = Controls {
            permission: self
                .provider
                .filter(|_| !terminal)
                .map(|_| Box::new(draw) as _),
            ..Controls::default()
        };
        self.show(ui, around, controls)
    }

    /// The header over the terminal, from edge to edge of the page.
    pub fn show(&self, ui: &mut Ui, around: Around<'_>, controls: Controls<'_>) -> Option<Intent> {
        let p = palette(ui.visuals());
        let room = Room::new(ui.ctx(), ui.available_width());
        let (stop, hands) = (controls.stop, controls.hand_back);
        let header = Header {
            back: around.back.map(str::to_owned),
            list: around.list,
            geni: false,
            title: match around.leads {
                Some((name, _)) => name.to_owned(),
                None => title_without_provider(&self.title, self.provider).to_owned(),
            },
            server: self.server,
            computer: self.computer.clone(),
            account: self.detail.clone(),
            detail: self.model.clone(),
            about: self.about(),
            state: Some((computers::state(self.status), view::phase(&self.title))),
            // A page of this app tells these from an agent that is idle.
            state_name: matches!(
                self.status,
                SessionStatus::Failed | SessionStatus::Stopped | SessionStatus::Offline
            )
            .then(|| self.status.heading().to_owned()),
            leads: around.leads.map(|(_, leads)| leads),
            makes: self.makes,
            tasks: match self.tasks.len() {
                0 if self.links => Tasks::None,
                0 => Tasks::Never,
                1 => Tasks::One,
                _ => Tasks::Some,
            },
            more: self.archived.is_some() || stop || hands,
            commands: self.commands,
            unread: self.unread,
            control: controls.permission.map(|draw| (PERMISSION, draw)),
            focus: around.focus,
        };
        let strip = around
            .under
            .map(|(name, closes)| page::way_back(p, name, closes, |press| press));
        let el = view::col()
            .kid(page::header(p, header, room, |press| press))
            .maybe(strip);
        let seen = view::show_flow(ui, el);
        let chosen = seen
            .answer(page::MORE)
            .and_then(|more| menu(more, |ui| self.manage(ui, stop, hands)));
        let task = seen.answer(page::TASKS).and_then(|open| {
            menu(open, |ui| {
                let mut tasks = self.tasks.iter();
                tasks.find(|(_, title)| MenuItem::new(title).show(ui, true))
            })
        });
        let pressed = seen.actions.into_iter().next().map(|press| match press {
            Press::Task => self
                .tasks
                .first()
                .map_or(Intent::Press(press), |(id, _)| Intent::Task(*id)),
            Press::EndCommands => Intent::EndCommands,
            other => Intent::Press(other),
        });
        let task = task.flatten().map(|(id, _)| Intent::Task(*id));
        pressed.or(chosen.flatten()).or(task)
    }

    fn manage(&self, ui: &mut Ui, stop: bool, hand_back: bool) -> Option<Intent> {
        if hand_back && MenuItem::new("Hand back").show(ui, true) {
            return Some(Intent::HandBack);
        }
        if let Some(archived) = self.archived {
            let label = match archived {
                true => "Restore session",
                false => "Archive session",
            };
            if MenuItem::new(label).show(ui, true) {
                return Some(Intent::Archive(!archived));
            }
        }
        let end = stop && MenuItem::new("Stop agent").danger().show(ui, true);
        end.then_some(Intent::Stop)
    }

    /// What the header has no room for: the agent, its age and its folder.
    fn about(&self) -> String {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |value| value.as_millis() as u64);
        let mut parts = vec![self.title.clone(), self.detail.clone()];
        parts.extend(self.model.clone());
        parts.extend([age(self.updated, now), self.location.clone()]);
        parts.retain(|part| !part.is_empty());
        parts.join(" · ")
    }
}
