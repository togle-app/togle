//! The form of a new Geni session, or of the one on the page. A new one and
//! its new children start on the computer of Ask Geni.
use eframe::egui::Context;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    pages::{
        team::{
            editor::{self, Access, EditorAction, ReturnAction},
            reading::{key_of, key_text},
        },
        tree::{
            form::Choices,
            start::{Kind, free_name},
        },
    },
    ui::AgentMark,
};
use togle_session::{AgentProfile, team as wire};

const NAME_AND_FOLDER: &str = "Enter a session name and a project folder.";
const NO_PROFILE: &str = "Add an agent profile first.";
const WAITING: &str = "Waiting for its computer.";

struct Child {
    key: String,
    title: String,
    /// Someone wrote its name, which another folder keeps.
    named: bool,
    folder: usize,
    profile: Option<usize>,
    read_only: bool,
    open: bool,
}

pub(super) struct Form {
    /// The session that it changes, with its revision.
    lead: Option<(u64, u64)>,
    /// How the dialog names that session, and the name of its account.
    agent: Option<editor::Agent>,
    account: Option<String>,
    name: String,
    named: bool,
    purpose: String,
    /// Where the computer can start a session. Empty until it answers.
    computer: String,
    shared: String,
    folders: Vec<String>,
    profiles: Vec<AgentProfile>,
    folder: usize,
    profile: usize,
    open: bool,
    candidates: Vec<wire::Agent>,
    chosen: BTreeMap<wire::Key, bool>,
    /// This phone does not see some children, which stay linked.
    hidden: bool,
    /// Nobody may message an agent now.
    locked: bool,
    children: Vec<Child>,
    count: usize,
    /// The child just added, which scrolls into view once.
    fresh: Option<String>,
    /// Agents still start, and this asks what became of the form.
    pub ticket: Option<String>,
    asked: Option<Instant>,
    /// It is on its way, and this says what it did.
    saving: Option<&'static str>,
    refused: Option<String>,
    returning: bool,
}

/// What the form needs from the page after it was shown.
pub(super) enum Done {
    Stays,
    Closed,
    /// Someone wants a terminal or an agent instead.
    Other,
    Ask(wire::Request),
    /// It becomes a regular agent again.
    Return(wire::Request),
}

/// The last part of a folder.
fn last(folder: &str) -> &str {
    let mut parts = folder.split(['/', '\\']);
    parts.rfind(|part| !part.is_empty()).unwrap_or(folder)
}

impl Form {
    pub fn new() -> Self {
        Self {
            lead: None,
            agent: None,
            account: None,
            name: String::new(),
            named: false,
            purpose: String::new(),
            computer: String::new(),
            shared: String::new(),
            folders: Vec::new(),
            profiles: Vec::new(),
            folder: 0,
            profile: 0,
            open: false,
            candidates: Vec::new(),
            chosen: BTreeMap::new(),
            hidden: false,
            locked: false,
            children: Vec::new(),
            count: 0,
            fresh: None,
            ticket: None,
            asked: None,
            saving: None,
            refused: None,
            returning: false,
        }
    }

    /// The form of the session on the page. It links what the phone sees there.
    pub fn manage(view: &wire::View) -> Self {
        let lead = &view.lead;
        let detail = [lead.provider.label(), &view.computer, &view.project].join(" · ");
        let members = view.members.iter();
        Self {
            lead: Some((lead.session, lead.revision)),
            agent: Some(editor::Agent {
                mark: AgentMark::from(lead.provider),
                title: lead.name.clone(),
                detail,
            }),
            account: lead.account.clone(),
            name: lead.name.clone(),
            named: true,
            purpose: lead.purpose.clone(),
            chosen: members
                .map(|one| (one.agent.key.clone(), one.read_only))
                .collect(),
            hidden: view.hidden,
            locked: view.read_only,
            ..Self::new()
        }
    }

    /// What it reads from the computer.
    pub fn asks(&self) -> Vec<wire::Request> {
        let mut asks = vec![wire::Request::Places];
        asks.extend(self.lead.map(|(lead, _)| wire::Request::Choices {
            lead: Some(lead),
            account: None,
        }));
        asks
    }

    fn profile_account(&self) -> Option<wire::Account> {
        let profile = self.profiles.get(self.profile)?;
        Some(wire::Account {
            provider: profile.provider,
            id: profile.id.clone(),
        })
    }

    /// Takes where the computer can start a session. A new one then asks what
    /// its account could lead.
    pub fn places(&mut self, said: wire::Response) -> Option<wire::Request> {
        let wire::Response::Places {
            computer,
            folders,
            shared,
            profiles,
        } = said
        else {
            return None;
        };
        (self.computer, self.folders) = (computer, folders);
        (self.shared, self.profiles) = (shared, profiles);
        if self.lead.is_some() {
            return None;
        }
        self.suggest();
        let account = self.profile_account()?;
        Some(wire::Request::Choices {
            lead: None,
            account: Some(account),
        })
    }

    pub fn choices(&mut self, lead: Option<u64>, agents: Vec<wire::Agent>) {
        if lead == self.lead.map(|one| one.0) {
            self.candidates = agents;
        }
    }

    /// The ticket to ask about, at most once in `after`.
    pub fn ask_again(&mut self, after: Duration) -> Option<String> {
        let ticket = self.ticket.clone()?;
        if self.asked.is_some_and(|at| at.elapsed() < after) {
            return None;
        }
        self.asked = Some(Instant::now());
        Some(ticket)
    }

    /// The form did not go through, and stays with what someone wrote.
    pub fn answered_with(&mut self, refused: Option<String>) {
        self.saving = None;
        self.ticket = None;
        self.refused = refused;
    }

    /// The words for what the form did.
    pub fn done(&mut self) -> &'static str {
        self.ticket = None;
        self.saving.take().unwrap_or("Saved")
    }

    fn folder_name(&self, folder: usize) -> Option<&str> {
        let folder = self.folders.get(folder)?;
        Some(match folder.as_str() {
            "" => &self.shared,
            folder => folder,
        })
    }

    fn label(&self, folder: usize) -> String {
        let name = self.folder_name(folder).unwrap_or_default();
        format!("{} · {name}", self.computer)
    }

    /// Names a new session after its folder, until someone names it.
    fn suggest(&mut self) {
        if self.named || self.lead.is_some() {
            return;
        }
        let Some(folder) = self.folder_name(self.folder) else {
            return;
        };
        let mut letters = last(folder).chars().take(70);
        let first = letters.next().map(|letter| letter.to_uppercase());
        let first = first.into_iter().flatten();
        let base: String = first.chain(letters).collect();
        self.name = format!("{base} team");
    }

    fn setup(&self, folder: usize, profile: Option<usize>, open: bool) -> editor::Setup {
        let folders = (0..self.folders.len()).map(|index| self.label(index));
        let profiles = self.profiles.iter();
        let profiles = profiles.map(|one| format!("{} · {}", one.provider.label(), one.name));
        let chosen = profile.and_then(|index| self.profiles.get(index));
        let has = folder < self.folders.len();
        let words = [
            has.then(|| self.label(folder)),
            chosen.map(|one| one.name.clone()),
            chosen.map(|one| one.provider.label().to_owned()),
        ];
        let words: Vec<_> = words.into_iter().flatten().collect();
        editor::Setup {
            words: words.join(" · "),
            open: open || !has || chosen.is_none(),
            projects: Choices::new(folders, has.then_some(folder)),
            profiles: Choices::new(profiles, chosen.and(profile)),
        }
    }

    fn add_child(&mut self) {
        if self.folders.is_empty() {
            return;
        }
        // A child runs in the same account as its Geni session.
        let profile = match self.lead {
            None => (self.profile < self.profiles.len()).then_some(self.profile),
            Some(_) => {
                let mut profiles = self.profiles.iter();
                let same = profiles.position(|one| Some(&one.name) == self.account.as_ref());
                same.or((!self.profiles.is_empty()).then_some(0))
            }
        };
        let folder = match self.lead {
            None => self.folder,
            Some(_) => 0,
        };
        let taken: Vec<_> = std::iter::once(self.name.as_str())
            .chain(self.children.iter().map(|one| one.title.as_str()))
            .collect();
        let title = free_name(last(self.folder_name(folder).unwrap_or("Child")), &taken);
        self.count += 1;
        let key = format!("child-{}", self.count);
        self.fresh = Some(key.clone());
        self.children.push(Child {
            key,
            title,
            named: false,
            folder,
            profile,
            read_only: false,
            open: false,
        });
    }

    /// Why it can't be saved as it is written now.
    fn problem(&self) -> Option<String> {
        if self.lead.is_none() {
            if self.computer.is_empty() {
                return Some(WAITING.to_owned());
            }
            if self.profiles.get(self.profile).is_none() {
                return Some(NO_PROFILE.to_owned());
            }
            if self.folders.get(self.folder).is_none() {
                return Some(NAME_AND_FOLDER.to_owned());
            }
        }
        if self.name.trim().is_empty() {
            return Some(NAME_AND_FOLDER.to_owned());
        }
        // A child that the phone does not see still counts.
        if self.chosen.is_empty() && self.children.is_empty() && !self.hidden {
            return Some(wire::CHILD_REQUIRED.to_owned());
        }
        if self.children.iter().any(|one| one.title.trim().is_empty()) {
            return Some(wire::NAME_CHILD.to_owned());
        }
        if self.children.iter().any(|one| one.profile.is_none()) {
            return Some(wire::CHILD_CLI.to_owned());
        }
        if self.chosen.len() + self.children.len() > wire::MEMBERS {
            return Some("Link up to 12 agent sessions.".to_owned());
        }
        self.refused.clone()
    }

    /// The session was changed since its settings opened.
    pub(super) fn changed(&self, view: Option<&wire::View>) -> bool {
        self.saving.is_none()
            && self.lead.is_some_and(|(lead, revision)| {
                view.is_some_and(|view| view.lead.session == lead && view.lead.revision != revision)
            })
    }

    /// The request that saves it.
    pub(super) fn request(&self) -> Result<(wire::Request, &'static str), String> {
        if let Some(problem) = self.problem() {
            return Err(problem);
        }
        let links = self.chosen.iter();
        let settings = wire::Settings {
            name: self.name.clone(),
            purpose: self.purpose.clone(),
            links: links
                .map(|(key, &read_only)| wire::Link {
                    key: key.clone(),
                    read_only,
                })
                .collect(),
        }
        .clean()?;
        let mut children = Vec::new();
        for child in &self.children {
            let profile = child.profile.and_then(|index| self.profiles.get(index));
            let profile = profile.ok_or(wire::CHILD_CLI)?;
            let folder = self.folders.get(child.folder).ok_or(NAME_AND_FOLDER)?;
            children.push(wire::Child {
                account: wire::Account {
                    provider: profile.provider,
                    id: profile.id.clone(),
                },
                folder: folder.clone(),
                title: child.title.trim().to_owned(),
                read_only: child.read_only,
                host: None,
            });
        }
        Ok(match self.lead {
            None => {
                let account = self.profile_account().ok_or(NO_PROFILE)?;
                let folder = self.folders.get(self.folder).ok_or(NAME_AND_FOLDER)?;
                let request = wire::Request::Create {
                    account,
                    folder: folder.clone(),
                    settings,
                    children,
                };
                (request, "Geni session created")
            }
            Some((lead, revision)) => {
                let request = wire::Request::Save {
                    lead,
                    revision,
                    settings,
                    children,
                };
                (request, "Child sessions updated")
            }
        })
    }

    pub fn show(&mut self, ctx: &Context, view: Option<&wire::View>, writes: bool) -> Done {
        if self.returning {
            return self.ask_return(ctx, view);
        }
        let changed = self.changed(view);
        let candidates = self
            .candidates
            .iter()
            .map(|one| {
                let chosen = self.chosen.get(&one.key);
                let access = match (one.closed, self.locked) {
                    (Some(closed), _) => Access::Closed(closed.words().to_owned()),
                    (None, true) => Access::Closed("Read only".to_owned()),
                    (None, false) if chosen == Some(&true) => Access::Read,
                    (None, false) => Access::Message,
                };
                editor::Candidate {
                    key: key_text(&one.key),
                    agent: editor::Agent {
                        mark: AgentMark::from(one.provider),
                        title: one.title.clone(),
                        detail: [one.provider.label(), &one.computer, &one.project].join(" · "),
                    },
                    computer: one.computer.clone(),
                    chosen: chosen.is_some(),
                    access,
                }
            })
            .collect();
        let subject = match &self.agent {
            None => {
                let setup = self.setup(self.folder, Some(self.profile), self.open);
                editor::Subject::New(setup)
            }
            Some(agent) => editor::Subject::Session(agent.clone(), !changed),
        };
        let account = match self.lead {
            None => self.profiles.get(self.profile).map(|one| one.name.clone()),
            Some(_) => self.account.clone(),
        };
        let problem = changed.then(|| wire::CHANGED.to_owned());
        let problem = problem.or_else(|| self.problem());
        let adds = !self.folders.is_empty();
        let saving = self.saving.is_some();
        let setups: Vec<_> = self
            .children
            .iter()
            .map(|child| self.setup(child.folder, child.profile, child.open))
            .collect();
        let locked = self.locked;
        let fresh = self.fresh.take();
        let titles: Vec<_> = self.children.iter().map(|one| one.title.clone()).collect();
        let before = self.name.clone();
        let drafts = self.children.iter_mut().zip(setups);
        let drafts = drafts
            .map(|(child, setup)| editor::Draft {
                fresh: fresh.as_ref() == Some(&child.key),
                key: child.key.clone(),
                title: &mut child.title,
                setup,
                access: if locked {
                    Access::Closed("Read only".to_owned())
                } else if child.read_only {
                    Access::Read
                } else {
                    Access::Message
                },
            })
            .collect();
        let mut page = editor::Editor {
            subject,
            // A phone opens no plain terminal on a computer.
            kinds: vec![Kind::Agent, Kind::Geni],
            name: &mut self.name,
            purpose: &mut self.purpose,
            account: account.unwrap_or_default(),
            drafts,
            adds,
            agents: candidates,
            ready: problem.is_none() && writes && !saving,
            problem,
            waits: saving,
        };
        let actions = editor::show(ctx, &mut page);
        drop(page);
        self.named |= self.name != before;
        for (child, before) in self.children.iter_mut().zip(titles) {
            child.named |= child.title != before;
        }
        let mut done = Done::Stays;
        for action in actions {
            ctx.request_repaint();
            if let Some(next) = self.pressed(action) {
                done = next;
            }
        }
        done
    }

    fn pressed(&mut self, action: EditorAction) -> Option<Done> {
        if action != EditorAction::Save {
            self.refused = None;
        }
        match action {
            EditorAction::Kind(Kind::Geni) => {}
            EditorAction::Kind(_) => return Some(Done::Other),
            EditorAction::Project(index) => {
                if index < self.folders.len() {
                    self.folder = index;
                    self.suggest();
                }
            }
            EditorAction::Profile(index) => {
                let before = self.profile_account();
                self.profile = index.min(self.profiles.len().saturating_sub(1));
                let after = self.profile_account();
                // Another account can't lead the same sessions.
                if before != after {
                    self.chosen.clear();
                    self.children.clear();
                    self.candidates.clear();
                    return Some(Done::Ask(wire::Request::Choices {
                        lead: None,
                        account: after,
                    }));
                }
            }
            EditorAction::Setup(key) => match self.children.iter_mut().find(|one| one.key == key) {
                Some(child) => child.open = !child.open,
                None => self.open = !self.open,
            },
            EditorAction::ChildProject(key, index) => {
                let taken: Vec<_> = std::iter::once(self.name.as_str())
                    .chain(
                        self.children
                            .iter()
                            .filter(|one| one.key != key)
                            .map(|one| one.title.as_str()),
                    )
                    .collect();
                let name = self
                    .folder_name(index)
                    .map(|folder| free_name(last(folder), &taken));
                if let Some(name) = name
                    && let Some(child) = self.children.iter_mut().find(|one| one.key == key)
                {
                    child.folder = index;
                    if !child.named {
                        child.title = name;
                    }
                }
            }
            EditorAction::ChildProfile(key, index) => {
                let known = index < self.profiles.len();
                if let Some(child) = self.children.iter_mut().find(|one| one.key == key) {
                    child.profile = known.then_some(index);
                }
            }
            EditorAction::ChildAccess(key, read_only) => {
                if let Some(child) = self.children.iter_mut().find(|one| one.key == key) {
                    child.read_only = read_only;
                }
            }
            EditorAction::AddChild => self.add_child(),
            EditorAction::RemoveChild(key) => self.children.retain(|one| one.key != key),
            EditorAction::Choose(key) => {
                let key = key_of(&key)?;
                if self.chosen.remove(&key).is_none() {
                    let mut all = self.candidates.iter();
                    let restricted =
                        self.locked || all.any(|one| one.key == key && one.closed.is_some());
                    self.chosen.insert(key, restricted);
                }
            }
            EditorAction::Access(key, may) => {
                if let Some(read_only) = self.chosen.get_mut(&key_of(&key)?) {
                    *read_only = !may;
                }
            }
            EditorAction::Save => match self.request() {
                Ok((request, words)) => {
                    self.saving = Some(words);
                    self.refused = None;
                    return Some(Done::Ask(request));
                }
                Err(error) => self.refused = Some(error),
            },
            EditorAction::Return => self.returning = true,
            EditorAction::Close => return Some(Done::Closed),
        }
        None
    }

    fn ask_return(&mut self, ctx: &Context, view: Option<&wire::View>) -> Done {
        let Some((lead, revision)) = self.lead else {
            return Done::Closed;
        };
        let same = view.is_some_and(|view| {
            view.lead.session == lead && view.lead.revision == revision && view.writes
        });
        for action in editor::ask_return(ctx, same, false) {
            ctx.request_repaint();
            match action {
                ReturnAction::Return => {
                    return Done::Return(wire::Request::Return { lead, revision });
                }
                ReturnAction::Cancel => self.returning = false,
                ReturnAction::Close => return Done::Closed,
            }
        }
        Done::Stays
    }

    #[cfg(test)]
    pub(super) fn choose(&mut self, key: wire::Key, chosen: bool) {
        if chosen {
            self.chosen.insert(key, false);
        } else {
            self.chosen.remove(&key);
        }
    }

    #[cfg(test)]
    pub(super) fn child(&mut self) {
        self.add_child();
    }
}
