//! New session, with Terminal, Agent and Geni, and the settings of a Geni
//! session.
use super::{Launcher, Then, far, key_of, key_text};
use crate::{
    file_dialog::{Choosing, FileDialog},
    launcher::{
        agents::Spot,
        asked::{Origin, Press},
        computers::Place,
    },
};
use eframe::egui::{Context, Id, TextEdit, text::CCursor, text_selection::CCursorRange};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use togle_native_terminal::{
    lend,
    new_session::Carried,
    pages::{
        team::editor::{self, Access, EditorAction},
        tree::{
            form::{Choices, Place as Folder, Took},
            start::{self, Kind, StartAction, free_name},
        },
    },
    ui::{AgentMark, Symbol},
};
use togle_session::{Action, AgentProfile, Provider, TaskAccount, team as wire};

/// How often the agents that can be linked are asked about again.
const CANDIDATES: Duration = Duration::from_secs(3);
/// How long a list takes to scroll to a new child.
const SCROLL: Duration = Duration::from_millis(400);

const CHOOSE: &str = "Choose a folder…";
const NO_FOLDER: &str = "Pin a folder to start your first session.";
const GONE: &str = "This folder is gone. Choose another one.";
const NO_CHOICE: &str = "Choose a project folder.";
const NO_PROFILE: &str = "Add an agent profile first.";
const NAME_AND_FOLDER: &str = "Enter a session name and a project folder.";

impl super::Leading {
    /// The dialog whose session starts, while it is open. Another one that
    /// someone opened since then keeps its words.
    fn start(&mut self) -> Option<&mut Form> {
        self.form.as_mut().filter(|form| form.sent)
    }

    /// Its session is there.
    pub(in crate::launcher) fn close_start(&mut self) {
        if self.start().is_some() {
            self.form = None;
        }
    }

    /// The form to show now. One that someone closed while it was saved waits
    /// for the answer, and is over when that is good.
    fn shown_form(&mut self) -> Option<Form> {
        let mut form = self.form.take()?;
        if form.closed && form.saves() {
            match &self.saved {
                Some(Ok(_)) => return None,
                Some(Err(_)) => {}
                None => {
                    self.form = Some(form);
                    return None;
                }
            }
        }
        form.closed = false;
        Some(form)
    }

    /// Shows the form of this Geni session again that is still saved, so that
    /// nobody makes it twice. Returns whether there is one.
    fn saves_again(&mut self, kind: Kind, subject: Subject) -> bool {
        let same = |form: &&mut Form| {
            form.closed && form.saves() && (form.kind, form.subject) == (kind, subject)
        };
        let form = self.form.as_mut().filter(same);
        form.map(|form| form.closed = false).is_some()
    }

    /// It says why nothing started. The words come back when it is closed.
    pub(in crate::launcher) fn refuse_start(&mut self, problem: String) -> Result<(), String> {
        let Some(form) = self.start() else {
            return Err(problem);
        };
        form.refused = Some(problem);
        form.sent = false;
        Ok(())
    }
}

/// What an agent session runs with.
#[derive(Clone, Debug, PartialEq)]
enum Run {
    Profile(Provider, String),
    /// Another agent, which runs in a terminal of its own.
    Program(String),
}

/// A shared folder of a paired computer: its device and the folder's name
/// there.
type There = (String, String);

/// A child that starts when the form is saved.
struct Child {
    key: String,
    title: String,
    /// Someone wrote the name, so a new folder leaves it.
    named: bool,
    folder: usize,
    /// It starts on a paired computer instead.
    there: Option<There>,
    run: Option<Run>,
    read_only: bool,
    open: bool,
}

/// What a dialog of the form asks for.
enum Wants {
    /// The folder of the session.
    Project,
    /// The folder of this child.
    Child(String),
    Program,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Subject {
    New,
    /// The settings of a Geni session.
    Lead {
        session: u64,
        revision: u64,
    },
    /// A session that becomes one.
    Make {
        session: u64,
    },
}

pub(super) struct Form {
    kind: Kind,
    subject: Subject,
    folders: Vec<PathBuf>,
    folder: Option<usize>,
    /// Someone started from the first folder, so the dialog doesn't ask for
    /// one. Holds the account of its sessions, which can be empty.
    from: Option<String>,
    /// The Geni session starts on a paired computer instead.
    there: Option<There>,
    /// The profile that someone chose for that computer, by its name. Its
    /// profiles can come later than the form.
    like: Option<(Provider, String)>,
    /// What it says when saved, and the computer that keeps the session.
    saving: Option<(&'static str, Option<String>)>,
    /// Someone closed the dialog meanwhile. It shows again when the session
    /// was not saved.
    closed: bool,
    /// The paired computers that take a new session: their id and name.
    hosts: Vec<(String, String)>,
    run: Option<Run>,
    title: String,
    titled: bool,
    name: String,
    named: bool,
    purpose: String,
    setup_open: bool,
    program: String,
    arguments: String,
    /// The linked sessions, and whether Geni may only read them.
    chosen: BTreeMap<wire::Key, bool>,
    children: Vec<Child>,
    /// Some linked sessions are not shared with this computer. They stay.
    hidden: bool,
    /// Another computer keeps the session now, so what it can't link goes
    /// once it said what it can.
    moved: bool,
    next: u32,
    /// The child just added, and since when its name has the cursor.
    fresh: Option<(String, Option<Instant>)>,
    candidates: Vec<wire::Agent>,
    asked: Option<Instant>,
    /// What the host said when it did not take the form.
    refused: Option<String>,
    /// Its session starts now.
    sent: bool,
    returning: bool,
    choosing: Choosing<Wants>,
}

impl Form {
    /// What someone saved is on its way.
    pub(super) fn saves(&self) -> bool {
        self.saving.is_some()
    }

    fn empty(kind: Kind, subject: Subject) -> Self {
        Self {
            kind,
            subject,
            folders: Vec::new(),
            folder: None,
            from: None,
            there: None,
            like: None,
            saving: None,
            closed: false,
            hosts: Vec::new(),
            run: None,
            title: String::new(),
            titled: false,
            name: String::new(),
            named: false,
            purpose: String::new(),
            setup_open: false,
            program: String::new(),
            arguments: String::new(),
            chosen: BTreeMap::new(),
            children: Vec::new(),
            hidden: false,
            moved: false,
            next: 0,
            fresh: None,
            candidates: Vec::new(),
            asked: None,
            refused: None,
            sent: false,
            returning: false,
            choosing: Choosing::default(),
        }
    }

    /// Asks for a folder that the lists of the form don't have.
    fn choose_folder(&mut self, ctx: &Context, wants: Wants) {
        self.choosing.open(ctx, FileDialog::folder(), wants);
    }

    /// The place of a folder in the lists. A new one comes last.
    fn index_of(&mut self, path: PathBuf) -> usize {
        let at = self.folders.iter().position(|one| *one == path);
        at.unwrap_or_else(|| {
            self.folders.push(path);
            self.folders.len() - 1
        })
    }

    /// What someone chose in its dialog. What is on its way stays as it went.
    fn chosen(&mut self) -> Option<(Wants, PathBuf)> {
        if self.saves() || self.sent {
            return None;
        }
        self.choosing.take_path()
    }

    fn path(&self) -> Option<&PathBuf> {
        self.folder.and_then(|index| self.folders.get(index))
    }

    /// Why a Geni session can't be saved as it is written now.
    fn problem(&self) -> Option<String> {
        if self.subject == Subject::New {
            if self.path().is_none() && self.there.is_none() {
                return Some(NAME_AND_FOLDER.into());
            }
            if !matches!(self.run, Some(Run::Profile(..))) {
                return Some(NO_PROFILE.into());
            }
        }
        if self.name.trim().is_empty() {
            return Some(NAME_AND_FOLDER.into());
        }
        if self.chosen.is_empty() && self.children.is_empty() && !self.hidden {
            return Some(wire::CHILD_REQUIRED.into());
        }
        if self.children.iter().any(|one| one.title.trim().is_empty()) {
            return Some(wire::NAME_CHILD.into());
        }
        let unready = |one: &Child| !matches!(one.run, Some(Run::Profile(..)));
        if self.children.iter().any(unready) {
            return Some(wire::CHILD_CLI.into());
        }
        if self.chosen.len() + self.children.len() > wire::MEMBERS {
            return Some("Link up to 12 agent sessions.".into());
        }
        self.refused.clone()
    }

    /// Takes the agents that the session can link.
    fn found(&mut self, agents: Vec<wire::Agent>) {
        if std::mem::take(&mut self.moved) {
            let known = |key: &wire::Key| agents.iter().any(|one| one.key == *key);
            self.chosen.retain(|key, _| known(key));
        }
        self.candidates = agents;
    }

    fn links(&self) -> Vec<wire::Link> {
        let links = self.chosen.iter();
        links
            .map(|(key, &read_only)| wire::Link {
                key: key.clone(),
                read_only,
            })
            .collect()
    }
}

/// What a linked session is called on another computer that keeps the Geni
/// session. A paired computer has a name of its own for this one, so its
/// sessions can't go along.
fn moved(key: &wire::Key, before: Option<&str>, after: Option<&str>) -> Option<wire::Key> {
    let at = key.host.as_deref().or(before);
    if at == after {
        return Some(wire::Key::here(key.session));
    }
    at.map(|host| wire::Key {
        host: Some(host.to_owned()),
        session: key.session,
    })
}

/// Another Geni session would have no child without this one.
fn only_child(leads: &[wire::Lead], session: u64) -> Option<String> {
    let mut leads = leads.iter();
    let parent = leads.find(|lead| lead.members == [wire::Key::here(session)])?;
    Some(wire::only_child(&parent.name))
}

/// The name of a folder, and where it is when another one has the same name.
fn label_of(folder: &Path, others: &[PathBuf]) -> String {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    };
    let own = name(folder);
    let same = others.iter().filter(|path| name(path) == own).count();
    match folder.parent() {
        Some(parent) if same > 1 => format!("{own} (in {})", name(parent)),
        _ => own,
    }
}

/// "storefront" gives "Storefront team".
fn team_name(folder: &str, taken: &[String]) -> String {
    let mut letters = folder.chars().take(70);
    let first = letters.next().map(|letter| letter.to_uppercase());
    let first = first.into_iter().flatten();
    let base: String = first.chain(letters).collect();
    free_name(&format!("{base} team"), taken)
}

impl Launcher {
    /// The folders of this computer: the one someone started from, pinned
    /// ones, those of sessions from the latest, and the one of the last start.
    fn folders(&self, front: Option<&str>) -> Vec<PathBuf> {
        let pins = self.agents.pins.all().iter();
        let pins = pins
            .filter(|pin| pin.device.is_none())
            .map(|pin| PathBuf::from(&pin.path));
        let mut rows: Vec<_> = self
            .sessions
            .iter()
            .filter(|row| row.parent.is_none())
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.updated_at));
        let used = rows.into_iter().map(|row| row.folder.clone());
        let last = Some(PathBuf::from(self.folder.trim()));
        let all = front.map(PathBuf::from).into_iter();
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in all.chain(pins).chain(used).chain(last) {
            if folder.is_absolute() && !folders.contains(&folder) && folder.is_dir() {
                folders.push(folder);
            }
        }
        folders
    }

    /// The agent profiles whose CLI is here, then the other agents.
    fn runs(&self, others: bool) -> Vec<(Run, String, AgentMark)> {
        let profiles = self.setup.defaults().ordered().into_iter();
        let mut runs: Vec<_> = profiles
            .map(|profile| {
                let words = format!("{} · {}", profile.provider.label(), profile.name);
                let run = Run::Profile(profile.provider, profile.id.clone());
                (run, words, AgentMark::from(profile.provider))
            })
            .collect();
        if others {
            let programs = self.directory.programs.iter();
            for agent in programs.filter(|agent| agent.installed) {
                let mut name = agent.name.clone();
                if !agent.added
                    && let Some(provider) = crate::agent_terminal::profile_for_program(&agent.id)
                {
                    // Setup and the directory refresh independently during a host update.
                    if runs
                        .iter()
                        .any(|(run, _, _)| matches!(run, Run::Profile(p, _) if *p == provider))
                    {
                        continue;
                    }
                    name.push_str(" · Terminal only");
                }
                let mark = AgentMark::of(&agent.id, &agent.name);
                runs.push((Run::Program(agent.id.clone()), name, mark));
            }
        }
        runs
    }

    fn profile_name(&self, run: &Option<Run>) -> Option<(Provider, String)> {
        let Some(Run::Profile(provider, id)) = run else {
            return None;
        };
        let mut all = self.setup.profiles.iter();
        let profile = all.find(|one| one.provider == *provider && one.id == *id)?;
        Some((*provider, profile.name.clone()))
    }

    /// The profiles of the computer that keeps the session.
    fn runs_at(&self, device: Option<&str>) -> Vec<(Run, String, AgentMark)> {
        let Some(device) = device else {
            return self.runs(false);
        };
        let places = self.leading.places.get(device);
        let profiles = places.map(|places| places.profiles.iter());
        profiles
            .into_iter()
            .flatten()
            .map(|profile| {
                let words = format!("{} · {}", profile.provider.label(), profile.name);
                let run = Run::Profile(profile.provider, profile.id.clone());
                (run, words, AgentMark::from(profile.provider))
            })
            .collect()
    }

    fn profile_at(&self, device: Option<&str>, run: &Option<Run>) -> Option<(Provider, String)> {
        let Some(device) = device else {
            return self.profile_name(run);
        };
        let Some(Run::Profile(provider, id)) = run else {
            return None;
        };
        let mut all = self.leading.places.get(device)?.profiles.iter();
        let profile = all.find(|one| one.provider == *provider && one.id == *id)?;
        Some((*provider, profile.name.clone()))
    }

    /// The profile with this name on the computer, or the first one there.
    fn run_like(
        &self,
        device: Option<&str>,
        like: Option<&(Provider, String)>,
        runs: &[(Run, String, AgentMark)],
    ) -> Option<Run> {
        let same = |one: &&(Run, String, AgentMark)| {
            let name = self.profile_at(device, &Some(one.0.clone()));
            like.is_some() && name.as_ref() == like
        };
        let found = runs.iter().find(same).or_else(|| runs.first());
        found.map(|one| one.0.clone())
    }

    /// The shared folders of paired computers, with the words that lists show.
    /// `only` keeps those of one computer.
    fn places(&self, only: Option<&str>) -> Vec<(There, String)> {
        let computers = self.leading.places.iter();
        let computers = computers.filter(|(device, _)| only.is_none_or(|one| one == *device));
        computers
            .flat_map(|(device, places)| {
                places.folders.iter().map(move |folder| {
                    let name = match folder.as_str() {
                        "" => &places.shared,
                        folder => folder,
                    };
                    let label = format!("{} · {name}", places.computer);
                    ((device.clone(), folder.clone()), label)
                })
            })
            .collect()
    }

    /// A folder further down that someone chose is one of the list, too. The
    /// computer names only those directly in the shared one.
    fn offer_place(&mut self, there: Option<&There>) {
        if let Some((device, folder)) = there
            && let Some(places) = self.leading.places.get_mut(device)
            && !places.folders.contains(folder)
        {
            places.folders.push(folder.clone());
        }
    }

    /// The computer that keeps the session of a form, unless this one does.
    fn keeper(&self, form: &Form) -> Option<String> {
        match form.subject {
            Subject::New => form.there.as_ref().map(|(device, _)| device.clone()),
            Subject::Lead { .. } => self.leading.at.clone(),
            Subject::Make { .. } => None,
        }
    }

    /// Asks the paired computers where they can start a session. What they said
    /// before stays until they answer.
    fn read_places(&mut self, ctx: &Context) {
        let computers = self.geni_computers();
        self.read_places_of(ctx, computers);
    }

    /// Asks those that said nothing yet. A computer can show up, or lose an
    /// answer, while the form is open.
    pub(super) fn read_missing_places(&mut self, ctx: &Context) {
        let mut computers = self.geni_computers();
        computers.retain(|device| !self.leading.places.contains_key(device));
        self.read_places_of(ctx, computers);
    }

    fn read_places_of(&mut self, ctx: &Context, computers: Vec<String>) {
        for device in computers {
            let same = |then: &Then| matches!(then, Then::Places(other) if *other == device);
            if !self.leading.waits_for(same) {
                let then = Then::Places(device.clone());
                self.tell(ctx, Some(device), wire::Request::Places, then);
            }
        }
    }

    /// The names that sessions have, so a new one gets another.
    fn taken(&self) -> Vec<String> {
        let rows = self
            .sessions
            .iter()
            .filter(|row| row.parent.is_none() && !row.ended);
        let titles = rows.filter_map(|row| row.label.clone());
        let leads = self.leading.leads.iter().map(|lead| lead.name.clone());
        titles.chain(leads).collect()
    }

    /// Opens New session. `spot` says where it starts and `kind` which of
    /// Terminal, Agent and Geni it opens with.
    pub(in crate::launcher) fn open_new(&mut self, ctx: &Context, spot: Spot, kind: Kind) {
        // Its dialog waits for the other computer. A second one would hide
        // what comes of it.
        if self.leading.changes_elsewhere() {
            return;
        }
        self.read_places(ctx);
        if let Some(device) = spot.device.clone() {
            self.open_elsewhere(ctx, device, spot, kind);
            return;
        }
        self.reload_setup();
        let form = self.local_form(&spot, kind);
        self.show_here(ctx, form);
    }

    fn show_here(&mut self, ctx: &Context, form: Form) {
        ctx.request_repaint();
        if self.leading.saves_again(form.kind, form.subject) {
            return;
        }
        self.leading.elsewhere = None;
        self.leading.form = Some(form);
    }

    /// New session on this computer with what someone chose for another one.
    pub(super) fn start_here(&mut self, ctx: &Context, carried: Carried) {
        self.reload_setup();
        let kind = match carried.terminal {
            true => Kind::Terminal,
            false => Kind::Agent,
        };
        let mut form = self.local_form(&Spot::default(), kind);
        if let Some(title) = carried.title {
            form.title = title;
            form.titled = true;
        }
        let like = carried.profile.as_ref();
        if let Some(run) = like.and_then(|like| self.run_like(None, Some(like), &self.runs(false)))
        {
            form.run = Some(run);
        }
        self.show_here(ctx, form);
    }

    /// The form of a new Geni session on a paired computer.
    pub(super) fn lead_elsewhere(&mut self, ctx: &Context, there: There, carried: Carried) {
        let mut form = self.local_form(&Spot::default(), Kind::Geni);
        form.there = Some(there);
        form.run = None;
        form.like = carried.profile;
        if let Some(title) = carried.title {
            form.title = title;
            form.titled = true;
        }
        self.suggest(&mut form);
        self.show_here(ctx, form);
    }

    /// The form for this computer. `spot` says where it starts.
    fn local_form(&self, spot: &Spot, kind: Kind) -> Form {
        let mut form = Form::empty(kind, Subject::New);
        form.folders = self.folders(spot.path.as_deref());
        form.folder = (!form.folders.is_empty()).then_some(0);
        form.titled = false;
        if let Some(path) = &spot.path {
            // A folder that is gone doesn't make room for another one unseen.
            if form.path().is_some_and(|first| first == Path::new(path)) {
                form.from = Some(spot.account.clone().unwrap_or_default());
            } else {
                form.folder = None;
                form.refused = Some(GONE.to_owned());
            }
        }
        let hosts = self.paired.session_hosts();
        form.hosts = hosts
            .into_iter()
            .map(|(id, name, _)| (id.to_owned(), name.to_owned()))
            .collect();
        let runs = self.runs(kind == Kind::Agent);
        let account = spot.account.as_deref();
        let defaults = self.setup.defaults();
        let run_of = |one: &AgentProfile| Run::Profile(one.provider, one.id.clone());
        // The default of the account that the folder is named for.
        let usual = account.and_then(TaskAccount::of);
        let usual = usual.and_then(|account| defaults.of(account)).map(run_of);
        let named = |run: &Run| {
            let name = self.profile_name(&Some(run.clone()));
            let same = || account.is_some() && name.map(|(_, name)| name).as_deref() == account;
            usual.as_ref().map_or_else(same, |usual| usual == run)
        };
        form.run = runs
            .iter()
            .map(|(run, ..)| run)
            .find(|run| named(run))
            .or_else(|| runs.first().map(|(run, ..)| run))
            .cloned();
        self.suggest(&mut form);
        form
    }

    /// The settings of a Geni session.
    pub(super) fn manage_lead(&mut self, ctx: &Context, lead: u64) {
        let Some(view) = self
            .leading
            .view
            .as_ref()
            .filter(|view| view.lead.session == lead)
        else {
            return;
        };
        let subject = Subject::Lead {
            session: lead,
            revision: view.lead.revision,
        };
        let mut form = Form::empty(Kind::Geni, subject);
        form.name = view.lead.name.clone();
        form.named = true;
        form.purpose = view.lead.purpose.clone();
        let members = view.members.iter();
        form.chosen = members
            .map(|one| (one.agent.key.clone(), one.read_only))
            .collect();
        form.hidden = view.hidden;
        self.read_places(ctx);
        self.show_here(ctx, form);
    }

    /// Asks what a session would coordinate, to make it a Geni session.
    pub(in crate::launcher) fn make_lead(&mut self, ctx: &Context, place: Place) {
        let Place::Local(session) = place else {
            self.leading
                .say("Open that computer to make its session a Geni session.");
            return;
        };
        if self
            .leading
            .leads
            .iter()
            .any(|lead| lead.session == session)
        {
            self.open_lead(ctx, Place::Local(session));
            self.leading.open = Some(session);
            self.leading.at = None;
            self.read_view(ctx, session);
            self.manage_lead(ctx, session);
            return;
        }
        let mut form = Form::empty(Kind::Geni, Subject::Make { session });
        form.name = self.session_title(session);
        form.named = true;
        self.read_places(ctx);
        self.show_here(ctx, form);
    }

    /// The name that the lists give a session.
    fn session_title(&self, session: u64) -> String {
        let row = self.sessions.iter().find(|row| row.id == session);
        row.map_or_else(|| "Agent".to_owned(), |row| self.agents.title(row))
    }

    /// Names what someone has not named themselves.
    fn suggest(&self, form: &mut Form) {
        let taken = self.taken();
        let folder = match &form.there {
            Some(there) => Some(self.folder_there(there)),
            None => form.path().map(|path| label_of(path, &form.folders)),
        };
        let Some(folder) = folder else { return };
        if !form.titled {
            form.title = free_name(&folder, &taken);
        }
        if !form.named && form.subject == Subject::New {
            form.name = team_name(&folder, &taken);
        }
    }

    /// The name of a folder of a paired computer.
    fn folder_there(&self, (device, folder): &There) -> String {
        match folder.rsplit('/').next() {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => self
                .leading
                .places
                .get(device)
                .map_or_else(|| "Shared".to_owned(), |places| places.shared.clone()),
        }
    }

    pub(super) fn show_form(&mut self, ctx: &Context) {
        let Some(form) = self.leading.shown_form() else {
            // The next frame says what it saved.
            if self.leading.saved.is_some() {
                ctx.request_repaint();
            }
            return;
        };
        self.leading.form = Some(form);
        lend::open(
            self,
            |window| &mut window.leading.form,
            |window, form| {
                window.take_chosen_of(form);
                let open = if form.kind == Kind::Geni {
                    window.show_geni_form(ctx, form)
                } else {
                    window.show_start_form(ctx, form)
                };
                // Something that happened in the form can have opened another
                // one.
                open && window.leading.form.is_none()
            },
        );
        // A quick host has started the session already.
        self.settle_asked(ctx);
    }

    /// Terminal and Agent. Returns whether the dialog stays.
    fn show_start_form(&mut self, ctx: &Context, form: &mut Form) -> bool {
        let here = self.here();
        let runs = self.runs(true);
        let labels: Vec<_> = form
            .folders
            .iter()
            .map(|path| format!("{here} · {}", label_of(path, &form.folders)))
            .collect();
        let mut folders = Choices::new(labels, form.folder);
        folders.more = std::iter::once(CHOOSE.to_owned())
            .chain(form.hosts.iter().map(|(_, name)| format!("On {name}…")))
            .collect();
        let at = runs
            .iter()
            .position(|(run, ..)| Some(run) == form.run.as_ref());
        let names: Vec<_> = runs.iter().map(|(_, words, _)| words.clone()).collect();
        let agents = Choices::new(names, at);
        let path = form.path().cloned();
        let terminal = form.kind == Kind::Terminal;
        let ready = path.is_some() && !form.title.trim().is_empty() && (terminal || at.is_some());
        let mut page = start::Start {
            place: form
                .from
                .clone()
                .zip(path.as_ref())
                .map(|(account, path)| Folder {
                    symbol: Symbol::Monitor,
                    computer: here.clone(),
                    account,
                    folder: label_of(path, &form.folders),
                    path: path.display().to_string(),
                }),
            kind: form.kind,
            kinds: Kind::ALL.to_vec(),
            folders,
            name: Some(form.title.clone()),
            agents,
            mark: at.map(|index| runs[index].2),
            program: form.program.clone(),
            arguments: form.arguments.clone(),
            note: None,
            warning: form.refused.clone().or_else(|| {
                let none = if form.folders.is_empty() {
                    NO_FOLDER
                } else {
                    NO_CHOICE
                };
                path.is_none().then(|| none.to_owned())
            }),
            ready,
            waits: self.asked.says(Origin::Dialog).is_some(),
        };
        let actions = start::show(ctx, &mut page);
        if let Some(title) = page.name.take().filter(|title| *title != form.title) {
            form.titled = true;
            form.title = title;
        }
        form.program = page.program.clone();
        form.arguments = page.arguments.clone();
        for action in actions {
            ctx.request_repaint();
            match action {
                StartAction::Kind(kind) => {
                    form.kind = kind;
                    form.refused = None;
                }
                StartAction::Folder(Took::One(index)) => {
                    form.folder = Some(index);
                    form.refused = None;
                    self.suggest(form);
                }
                StartAction::Folder(Took::More(0)) => form.choose_folder(ctx, Wants::Project),
                StartAction::Folder(Took::More(index)) => {
                    if let Some((device, _)) = form.hosts.get(index - 1).cloned() {
                        let carried = Carried {
                            terminal,
                            title: form.titled.then(|| form.title.clone()),
                            profile: self.profile_name(&form.run),
                        };
                        self.start_elsewhere(ctx, device, None, carried);
                        return false;
                    }
                }
                StartAction::Agent(Took::One(index)) => {
                    form.run = runs.get(index).map(|(run, ..)| run.clone());
                    form.refused = None;
                }
                StartAction::Agent(Took::More(_)) => {}
                StartAction::AddAgent => {
                    self.open_profiles(ctx, None);
                    return false;
                }
                StartAction::ChooseProgram => {
                    form.choosing.open(ctx, FileDialog::file(), Wants::Program);
                }
                StartAction::Start => {
                    form.refused = self.start_session(form).err();
                    form.sent = form.refused.is_none();
                }
                StartAction::Close => return false,
            }
        }
        true
    }

    /// Takes what someone chose in the dialog of the form. Without a choice
    /// the form stays as it is.
    fn take_chosen_of(&mut self, form: &mut Form) {
        match form.chosen() {
            Some((Wants::Project, path)) => {
                form.refused = None;
                self.change_project(form, |own, form| {
                    form.folder = Some(form.index_of(path));
                    form.there = None;
                    own.suggest(form);
                });
            }
            Some((Wants::Child(key), path)) => {
                // The child can be gone, or start on another computer by now.
                let stays = form.children.iter().any(|one| one.key == key);
                if stays && self.keeper(form).is_none() {
                    let index = form.index_of(path);
                    self.move_child(form, &key, index);
                }
            }
            Some((Wants::Program, path)) => form.program = path.display().to_string(),
            None => {}
        }
    }

    /// The session gets another folder. One on another computer has other
    /// profiles and sessions.
    fn change_project(&mut self, form: &mut Form, change: impl FnOnce(&mut Self, &mut Form)) {
        let before = self.keeper(form);
        let account = self
            .profile_at(before.as_deref(), &form.run)
            .map(|one| one.1);
        change(self, form);
        let after = self.keeper(form);
        if before == after {
            return;
        }
        // Each computer has its own profiles and sessions.
        let runs = self.runs_at(after.as_deref());
        form.run = runs
            .iter()
            .map(|one| &one.0)
            .find(|run| {
                let name = self.profile_at(after.as_deref(), &Some((*run).clone()));
                account.is_some() && name.map(|one| one.1) == account
            })
            .or_else(|| runs.first().map(|one| &one.0))
            .cloned();
        let now = self.profile_at(after.as_deref(), &form.run);
        if account.is_some() && now.map(|one| one.1) == account {
            self.move_links(form, before.as_deref(), after.as_deref());
        } else {
            // Another account can't lead the same sessions.
            form.chosen.clear();
            form.children.clear();
        }
        // An answer of the other computer is about its own.
        let waiting = &mut self.leading.waiting;
        waiting.retain(|one| !matches!(one.then, Then::Found));
        self.leading.found = None;
        form.candidates.clear();
        form.asked = None;
    }

    /// The dialog stays with what someone wrote until the session is there.
    fn start_session(&mut self, form: &Form) -> Result<(), String> {
        let folder = form.path().cloned().ok_or(NO_FOLDER)?;
        let title = form.title.trim().to_owned();
        let action = match (form.kind, &form.run) {
            (Kind::Terminal, _) => Action::StartProjectShell {
                folder: folder.clone(),
                title: Some(title.clone()).filter(|title| !title.is_empty()),
            },
            (_, Some(Run::Profile(provider, id))) => Action::LaunchProfile {
                provider: *provider,
                id: id.clone(),
                folder: folder.clone(),
            },
            (_, Some(Run::Program(id))) => Action::StartAgentProgram {
                id: id.clone(),
                folder: folder.clone(),
                task: String::new(),
            },
            _ => return Err(NO_PROFILE.into()),
        };
        // A terminal starts with its title. A folder already names an agent.
        let default = label_of(&folder, &form.folders);
        let named = form.kind != Kind::Terminal && !title.is_empty() && title != default;
        let mut press = Press::from(Origin::Dialog);
        press.name = named.then_some(title);
        press.folder = Some(folder);
        self.send_request(press, action);
        Ok(())
    }

    /// Reads which agents the form can link.
    fn read_candidates(&mut self, ctx: &Context, form: &mut Form) {
        match self.leading.found.take() {
            Some(Ok(agents)) => form.found(agents),
            Some(Err(error)) => form.refused = Some(error),
            None => {}
        }
        if form.asked.is_some_and(|at| at.elapsed() < CANDIDATES)
            || self.leading.waits_for(|then| matches!(then, Then::Found))
        {
            return;
        }
        // The list that shows already is read again beside the frame.
        let first = form.asked.replace(Instant::now()).is_none();
        let (lead, account) = match form.subject {
            Subject::Lead { session, .. } | Subject::Make { session } => (Some(session), None),
            Subject::New => {
                let account = match &form.run {
                    Some(Run::Profile(provider, id)) => Some(wire::Account {
                        provider: *provider,
                        id: id.clone(),
                    }),
                    _ => None,
                };
                (None, account)
            }
        };
        if lead.is_none() && account.is_none() {
            form.candidates.clear();
            return;
        }
        let device = self.keeper(form);
        let request = wire::Request::Choices { lead, account };
        self.tell_first(ctx, device, request, Then::Found, first);
        if let Some(Ok(agents)) = self.leading.found.take() {
            form.found(agents);
        }
    }

    /// The Geni form. Returns whether it stays.
    fn show_geni_form(&mut self, ctx: &Context, form: &mut Form) -> bool {
        if let Subject::Lead { session, revision } = form.subject
            && form.returning
        {
            return self.show_return(ctx, form, session, revision);
        }
        if !self.take_saved(ctx, form) {
            return false;
        }
        self.read_candidates(ctx, form);
        ctx.request_repaint_after(CANDIDATES);
        let here = self.here();
        let keeper = self.keeper(form);
        let runs: Vec<_> = self.runs_at(keeper.as_deref());
        if form.run.is_none() && form.there.is_some() {
            form.run = self.run_like(keeper.as_deref(), form.like.as_ref(), &runs);
        }
        self.offer_place(form.there.as_ref());
        let changed = self.changed(form);
        let problem = match form.subject {
            Subject::Make { session } => only_child(&self.leading.leads, session),
            _ => changed.then(|| wire::CHANGED.to_owned()),
        }
        .or_else(|| form.problem());
        // Where the session, and where a child, can start.
        let projects = match form.subject {
            Subject::New => self.places(None),
            _ => Vec::new(),
        };
        let child_projects = self.places(keeper.as_deref());
        let account = match form.subject {
            Subject::New => self
                .profile_at(keeper.as_deref(), &form.run)
                .map(|one| one.1),
            Subject::Lead { .. } => {
                let view = self.leading.view.as_ref();
                view.and_then(|view| view.lead.account.clone())
            }
            Subject::Make { session } => {
                let row = self.sessions.iter().find(|row| row.id == session);
                let cli = row.and_then(|row| row.cli.as_ref());
                cli.map(|cli| cli.name.clone())
            }
        }
        .unwrap_or_default();
        let locals: Vec<_> = form
            .folders
            .iter()
            .map(|path| format!("{here} · {}", label_of(path, &form.folders)))
            .collect();
        // The words and the choices of one session that starts with the form.
        let setup = |folder: Option<usize>,
                     there: Option<&There>,
                     places: &[(There, String)],
                     local: bool,
                     run: &Option<Run>,
                     open: bool| {
            let own = if local { locals.as_slice() } else { &[] };
            let at_there = there.and_then(|there| places.iter().position(|one| one.0 == *there));
            let path = folder.and_then(|index| form.folders.get(index));
            let chosen = match at_there {
                Some(index) => Some(own.len() + index),
                None => folder.filter(|_| local && there.is_none()),
            };
            let words = match at_there {
                Some(index) => Some(places[index].1.clone()),
                None => path.map(|path| format!("{here} · {}", label_of(path, &form.folders))),
            };
            let device = there
                .map(|(device, _)| device.as_str())
                .or(keeper.as_deref());
            let profile = self.profile_at(device, run);
            let words = [
                words,
                profile.as_ref().map(|(_, name)| name.clone()),
                profile.map(|(provider, _)| provider.label().to_owned()),
            ];
            let words: Vec<_> = words.into_iter().flatten().collect();
            let mut labels = own.to_vec();
            labels.extend(places.iter().map(|one| one.1.clone()));
            let mut projects = Choices::new(labels, chosen);
            if local {
                projects.more = vec![CHOOSE.to_owned()];
            }
            let own_runs = self.runs_at(device);
            let at = own_runs
                .iter()
                .position(|(one, ..)| Some(one) == run.as_ref());
            let profiles: Vec<_> = own_runs.iter().map(|(_, words, _)| words.clone()).collect();
            editor::Setup {
                words: words.join(" · "),
                open: open || chosen.is_none() || at.is_none(),
                projects,
                profiles: Choices::new(profiles, at),
            }
        };
        let agent_of = |one: &wire::Agent| editor::Agent {
            mark: AgentMark::from(one.provider),
            title: one.title.clone(),
            detail: [one.provider.label(), &one.computer, &one.project].join(" · "),
        };
        let subject = match form.subject {
            Subject::New => editor::Subject::New(setup(
                form.folder,
                form.there.as_ref(),
                &projects,
                true,
                &form.run,
                form.setup_open,
            )),
            Subject::Make { session } => {
                let row = self.sessions.iter().find(|row| row.id == session);
                let agent = row.and_then(|row| row.cli.as_ref());
                let title = self.session_title(session);
                let provider = agent.map(|cli| cli.provider);
                let folder =
                    row.map(|row| label_of(&row.folder, std::slice::from_ref(&row.folder)));
                let place = [Some(here.clone()), folder];
                let place = place.into_iter().flatten().collect::<Vec<_>>().join(" · ");
                let leaves = self.leading.leads.iter();
                let leaves = leaves
                    .filter(|lead| lead.members.contains(&wire::Key::here(session)))
                    .map(|lead| lead.name.clone())
                    .collect();
                editor::Subject::Agent(
                    editor::Agent {
                        mark: provider.map_or_else(|| AgentMark::of("", "Agent"), AgentMark::from),
                        title,
                        detail: match provider {
                            Some(provider) => format!("{} · {place}", provider.label()),
                            None => place,
                        },
                    },
                    leaves,
                )
            }
            Subject::Lead { session, .. } => {
                let view = self.leading.view.as_ref();
                let lead = view.map(|view| &view.lead);
                let provider = lead.map(|lead| lead.provider);
                let title = self.session_title(session);
                editor::Subject::Session(
                    editor::Agent {
                        mark: provider.map_or_else(|| AgentMark::of("", "Agent"), AgentMark::from),
                        title,
                        detail: match (provider, view) {
                            (Some(provider), Some(view)) => {
                                [provider.label(), &view.computer, &view.project].join(" · ")
                            }
                            _ => here.clone(),
                        },
                    },
                    !changed,
                )
            }
        };
        let locked = self
            .leading
            .view
            .as_ref()
            .is_some_and(|view| view.read_only);
        let candidates = form
            .candidates
            .iter()
            .map(|one| {
                let chosen = form.chosen.get(&one.key);
                let access = match (one.closed, locked) {
                    (Some(closed), _) => Access::Closed(closed.words().to_owned()),
                    (None, true) => Access::Closed("Read only".to_owned()),
                    (None, false) if chosen == Some(&true) => Access::Read,
                    (None, false) => Access::Message,
                };
                editor::Candidate {
                    key: key_text(&one.key),
                    agent: agent_of(one),
                    computer: one.computer.clone(),
                    chosen: chosen.is_some(),
                    access,
                }
            })
            .collect();
        let adds = !form.folders.is_empty() || form.subject != Subject::New;
        let mut drafts = Vec::new();
        // It scrolls into view once.
        let scrolls = match &form.fresh {
            Some((key, None)) => Some(key.clone()),
            _ => None,
        };
        let setups: Vec<_> = form
            .children
            .iter()
            .map(|child| {
                setup(
                    Some(child.folder),
                    child.there.as_ref(),
                    &child_projects,
                    keeper.is_none(),
                    &child.run,
                    child.open,
                )
            })
            .collect();
        for (child, setup) in form.children.iter_mut().zip(setups) {
            drafts.push(editor::Draft {
                fresh: scrolls.as_ref() == Some(&child.key),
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
            });
        }
        let writes =
            keeper.is_some() || self.leading.writes || !self.client.supports_geni_sessions();
        let before_name = form.name.clone();
        let titles: Vec<_> = drafts.iter().map(|one| one.title.clone()).collect();
        let mut page = editor::Editor {
            subject,
            kinds: Kind::ALL.to_vec(),
            name: &mut form.name,
            purpose: &mut form.purpose,
            account,
            drafts,
            adds,
            agents: candidates,
            ready: problem.is_none() && writes && form.saving.is_none(),
            problem,
            waits: form.saving.is_some(),
        };
        let actions = editor::show(ctx, &mut page);
        drop(page);
        focus_new_child(ctx, form);
        if form.name != before_name {
            form.named = true;
        }
        // A child that someone named keeps its name in another folder.
        for (child, before) in form.children.iter_mut().zip(titles) {
            child.named |= child.title != before;
        }
        for action in actions {
            ctx.request_repaint();
            if !matches!(action, EditorAction::Save) {
                form.refused = None;
            }
            match action {
                EditorAction::Kind(_) if form.saving.is_some() => {}
                EditorAction::Kind(kind) => {
                    if let Some((device, folder)) = form.there.clone().filter(|_| kind != form.kind)
                    {
                        let carried = Carried {
                            terminal: kind == Kind::Terminal,
                            title: form.titled.then(|| form.title.clone()),
                            profile: self.profile_at(Some(&device), &form.run),
                        };
                        self.start_elsewhere(ctx, device, Some(folder), carried);
                        return false;
                    }
                    form.kind = kind;
                    form.run = form
                        .run
                        .take()
                        .or_else(|| runs.first().map(|one| one.0.clone()));
                }
                EditorAction::Project(index) => {
                    let locals = form.folders.len();
                    if index < locals {
                        self.change_project(form, |own, form| {
                            form.folder = Some(index);
                            form.there = None;
                            own.suggest(form);
                        });
                    } else if let Some((there, _)) = projects.get(index - locals) {
                        self.change_project(form, |own, form| {
                            form.there = Some(there.clone());
                            own.suggest(form);
                        });
                    } else {
                        form.choose_folder(ctx, Wants::Project);
                    }
                }
                EditorAction::Profile(index) => {
                    let device = keeper.as_deref();
                    let before = self.profile_at(device, &form.run).map(|(_, name)| name);
                    form.run = runs.get(index).map(|one| one.0.clone());
                    let after = self.profile_at(device, &form.run).map(|(_, name)| name);
                    // Another account can't lead the same sessions.
                    if before != after {
                        form.chosen.clear();
                        form.children.clear();
                    }
                    form.asked = None;
                }
                EditorAction::Setup(key) => {
                    if key.is_empty() {
                        form.setup_open = !form.setup_open;
                    } else if let Some(child) = form.children.iter_mut().find(|one| one.key == key)
                    {
                        child.open = !child.open;
                    }
                }
                EditorAction::ChildProject(key, index) => {
                    let locals = if keeper.is_none() {
                        form.folders.len()
                    } else {
                        0
                    };
                    if let Some((there, _)) = index
                        .checked_sub(locals)
                        .and_then(|index| child_projects.get(index))
                    {
                        self.send_child(form, &key, there.clone(), keeper.as_deref());
                        continue;
                    }
                    if index < form.folders.len() {
                        self.move_child(form, &key, index);
                    } else {
                        form.choose_folder(ctx, Wants::Child(key));
                    }
                }
                EditorAction::ChildProfile(key, index) => {
                    if let Some(child) = form.children.iter_mut().find(|one| one.key == key) {
                        let there = child.there.as_ref().map(|there| there.0.as_str());
                        let runs = self.runs_at(there.or(keeper.as_deref()));
                        child.run = runs.get(index).map(|one| one.0.clone());
                    }
                }
                EditorAction::ChildAccess(key, read_only) => {
                    if let Some(child) = form.children.iter_mut().find(|one| one.key == key) {
                        child.read_only = read_only;
                    }
                }
                EditorAction::AddChild => self.add_child(ctx, form, &runs),
                EditorAction::RemoveChild(key) => form.children.retain(|one| one.key != key),
                EditorAction::Choose(key) => {
                    let Some(key) = key_of(&key) else { continue };
                    if form.chosen.remove(&key).is_none() {
                        let mut all = form.candidates.iter();
                        let restricted =
                            locked || all.any(|one| one.key == key && one.closed.is_some());
                        form.chosen.insert(key, restricted);
                    }
                }
                EditorAction::Access(key, may) => {
                    if let Some(key) = key_of(&key)
                        && let Some(read_only) = form.chosen.get_mut(&key)
                    {
                        *read_only = !may;
                    }
                }
                EditorAction::Save => {
                    if let Err(error) = self.save_form(ctx, form) {
                        form.refused = Some(error);
                    }
                }
                EditorAction::Return => form.returning = true,
                // What is on its way goes on.
                EditorAction::Close if form.saves() => form.closed = true,
                EditorAction::Close => return false,
            }
        }
        self.take_saved(ctx, form)
    }

    fn add_child(&mut self, ctx: &Context, form: &mut Form, runs: &[(Run, String, AgentMark)]) {
        // A session on another computer gets its children there.
        if let Some(device) = self.keeper(form) {
            return self.add_child_there(form, &device, runs);
        }
        if form.folders.is_empty() {
            form.folders = self.folders(None);
        }
        let row = match form.subject {
            Subject::Lead { session, .. } | Subject::Make { session } => {
                self.sessions.iter().find(|row| row.id == session)
            }
            Subject::New => None,
        };
        let own = row.map(|row| row.folder.clone());
        let folder = own
            .and_then(|path| form.folders.iter().position(|one| *one == path))
            .or(form.folder)
            .unwrap_or(0);
        // A child runs in the same account as its Geni session.
        let account = self.profile_name(&form.run).map(|(_, name)| name);
        let run = runs
            .iter()
            .map(|one| &one.0)
            .find(|run| {
                let name = self.profile_name(&Some((*run).clone())).map(|one| one.1);
                Some(*run) == form.run.as_ref() || (account.is_some() && name == account)
            })
            .or_else(|| runs.first().map(|one| &one.0))
            .cloned();
        let Some(path) = form.folders.get(folder) else {
            form.choose_folder(ctx, Wants::Project);
            return;
        };
        let label = label_of(path, &form.folders);
        let mut taken = self.taken();
        taken.push(form.name.clone());
        taken.extend(form.children.iter().map(|one| one.title.clone()));
        form.next += 1;
        let key = format!("child-{}", form.next);
        form.fresh = Some((key.clone(), None));
        form.children.push(Child {
            key,
            title: free_name(&label, &taken),
            named: false,
            folder,
            there: None,
            run,
            read_only: false,
            open: false,
        });
    }

    fn add_child_there(
        &mut self,
        form: &mut Form,
        device: &str,
        runs: &[(Run, String, AgentMark)],
    ) {
        let there = match &form.there {
            Some(there) => there.clone(),
            None => (device.to_owned(), String::new()),
        };
        let mut taken = self.taken();
        taken.push(form.name.clone());
        taken.extend(form.children.iter().map(|one| one.title.clone()));
        let account = self.profile_at(Some(device), &form.run).map(|one| one.1);
        let run = runs
            .iter()
            .map(|one| &one.0)
            .find(|run| {
                let name = self.profile_at(Some(device), &Some((*run).clone()));
                Some(*run) == form.run.as_ref()
                    || (account.is_some() && name.map(|one| one.1) == account)
            })
            .or_else(|| runs.first().map(|one| &one.0))
            .cloned();
        form.next += 1;
        let key = format!("child-{}", form.next);
        form.fresh = Some((key.clone(), None));
        form.children.push(Child {
            key,
            title: free_name(&self.folder_there(&there), &taken),
            named: false,
            folder: 0,
            there: Some(there),
            run,
            read_only: false,
            open: false,
        });
    }

    /// The Geni session was changed since its settings opened.
    fn changed(&self, form: &Form) -> bool {
        let Subject::Lead { session, revision } = form.subject else {
            return false;
        };
        let view = self.leading.view.as_ref();
        form.saving.is_none()
            && view
                .is_some_and(|view| view.lead.session == session && view.lead.revision != revision)
    }

    /// The linked sessions and new children go along to another computer in
    /// the same account. A child that it can't start starts beside the session.
    fn move_links(&mut self, form: &mut Form, before: Option<&str>, after: Option<&str>) {
        form.chosen = std::mem::take(&mut form.chosen)
            .into_iter()
            .filter_map(|(key, read_only)| Some((moved(&key, before, after)?, read_only)))
            .collect();
        form.moved = true;
        let Some(there) = after.and(form.there.clone()) else {
            return;
        };
        let strange = form.children.iter().filter(|child| {
            let at = child.there.as_ref().map(|there| there.0.as_str());
            at != after
        });
        let strange: Vec<_> = strange.map(|child| child.key.clone()).collect();
        for key in strange {
            self.send_child(form, &key, there.clone(), after);
        }
    }

    /// A child starts in a folder of a paired computer, with a profile of the
    /// same name there.
    fn send_child(&mut self, form: &mut Form, key: &str, there: There, keeper: Option<&str>) {
        let mut taken = self.taken();
        taken.push(form.name.clone());
        let others = form.children.iter().filter(|one| one.key != key);
        taken.extend(others.map(|one| one.title.clone()));
        let account = self.profile_at(keeper, &form.run).map(|one| one.1);
        let runs = self.runs_at(Some(&there.0));
        let run = runs
            .iter()
            .map(|one| &one.0)
            .find(|run| {
                let name = self.profile_at(Some(&there.0), &Some((*run).clone()));
                account.is_some() && name.map(|one| one.1) == account
            })
            .or_else(|| runs.first().map(|one| &one.0))
            .cloned();
        let label = self.folder_there(&there);
        let Some(child) = form.children.iter_mut().find(|one| one.key == key) else {
            return;
        };
        child.there = Some(there);
        child.run = run;
        if !child.named {
            child.title = free_name(&label, &taken);
        }
    }

    /// A child gets another folder, and a name from it unless it has its own.
    fn move_child(&mut self, form: &mut Form, key: &str, folder: usize) {
        let mut taken = self.taken();
        taken.push(form.name.clone());
        let others = form.children.iter().filter(|one| one.key != key);
        taken.extend(others.map(|one| one.title.clone()));
        let label = form
            .folders
            .get(folder)
            .map(|path| label_of(path, &form.folders));
        let Some(child) = form.children.iter_mut().find(|one| one.key == key) else {
            return;
        };
        child.folder = folder;
        child.there = None;
        if !child.named
            && let Some(label) = label
        {
            child.title = free_name(&label, &taken);
        }
    }

    fn save_form(&mut self, ctx: &Context, form: &mut Form) -> Result<(), String> {
        if let Some(problem) = form.problem() {
            return Err(problem);
        }
        // Another form closed while its session was saved.
        if self.leading.waits_for(|then| matches!(then, Then::Saved)) {
            return Err("Wait for the last change to arrive.".into());
        }
        let settings = wire::Settings {
            name: form.name.clone(),
            purpose: form.purpose.clone(),
            links: form.links(),
        }
        .clean()?;
        let mut children = Vec::new();
        for child in &form.children {
            let Some(Run::Profile(provider, id)) = &child.run else {
                return Err(wire::CHILD_CLI.into());
            };
            let (host, folder) = match &child.there {
                Some((device, folder)) => (Some(device.clone()), folder.clone()),
                None => {
                    let folder = form.folders.get(child.folder).ok_or(NAME_AND_FOLDER)?;
                    (None, folder.display().to_string())
                }
            };
            children.push(wire::Child {
                host,
                account: wire::Account {
                    provider: *provider,
                    id: id.clone(),
                },
                folder,
                title: child.title.trim().to_owned(),
                read_only: child.read_only,
            });
        }
        let (request, words) = match form.subject {
            Subject::New => {
                let Some(Run::Profile(provider, id)) = &form.run else {
                    return Err(NO_PROFILE.into());
                };
                let request = wire::Request::Create {
                    account: wire::Account {
                        provider: *provider,
                        id: id.clone(),
                    },
                    folder: match &form.there {
                        Some((_, folder)) => folder.clone(),
                        None => form.path().ok_or(NAME_AND_FOLDER)?.display().to_string(),
                    },
                    settings,
                    children,
                };
                (request, "Geni session created")
            }
            Subject::Lead { session, revision } => (
                wire::Request::Save {
                    lead: session,
                    revision,
                    settings,
                    children,
                },
                "Child sessions updated",
            ),
            Subject::Make { session } => (
                wire::Request::Save {
                    lead: session,
                    revision: 0,
                    settings,
                    children,
                },
                "Geni role enabled",
            ),
        };
        let device = self.keeper(form);
        self.leading.saved = None;
        form.saving = Some((words, device.clone()));
        self.tell(ctx, device, request, Then::Saved);
        Ok(())
    }

    /// What became of a form that is being saved. False once it is done.
    fn take_saved(&mut self, ctx: &Context, form: &mut Form) -> bool {
        if form.saving.is_none() {
            return true;
        }
        let Some(saved) = self.leading.saved.take() else {
            return true;
        };
        let Some((words, device)) = form.saving.take() else {
            return true;
        };
        let lead = match saved {
            Ok(lead) => lead,
            Err(error) => {
                form.refused = Some(error);
                return true;
            }
        };
        self.leading.say(words);
        self.leading.again();
        // Only a new session needs its row now, to open its terminal.
        if form.subject != Subject::New {
            self.list_again();
        } else if let Err(error) = self.refresh() {
            self.error = Some(error.to_string());
        }
        // A session that was just saved shows its chat.
        let key = (device.clone(), lead);
        self.leading.kept.entry(key).or_default().chat = true;
        if form.subject == Subject::New {
            self.page = crate::launcher::Page::Agents;
            self.leave_over();
            match device {
                None => {
                    self.paired.show_local();
                    self.error = self.enter(ctx, lead).err().map(|error| error.to_string());
                }
                Some(device) => {
                    self.leading.open = Some(lead);
                    self.leading.at = Some(device.clone());
                    self.leading.view = None;
                    self.leading.viewed = None;
                    let key = lead.to_string();
                    self.lay_over(ctx, Place::Paired { device, key });
                }
            }
        }
        ctx.request_repaint();
        false
    }

    fn show_return(&mut self, ctx: &Context, form: &mut Form, session: u64, revision: u64) -> bool {
        let view = self.leading.view.as_ref();
        let same = view.is_some_and(|view| {
            view.lead.session == session && view.lead.revision == revision && view.writes
        });
        for action in editor::ask_return(ctx, same, false) {
            ctx.request_repaint();
            match action {
                editor::ReturnAction::Return => {
                    let request = wire::Request::Return {
                        lead: session,
                        revision,
                    };
                    const RETURNED: &str = "Returned to a regular agent";
                    let device = self.leading.at.clone();
                    if self.leading.repeats(device.as_deref(), &request) {
                        return false;
                    }
                    match far::send(&mut self.client, device.as_deref(), request, true) {
                        far::Sent::Now(Err(error)) => {
                            self.leading.say(error);
                            return false;
                        }
                        far::Sent::Now(Ok(_)) => {
                            self.leading.again();
                            self.leading.say(RETURNED);
                        }
                        far::Sent::Later(call) => {
                            let then = Then::Change(RETURNED);
                            self.leading.waiting.push(super::Waiting { call, then });
                        }
                    }
                    self.leading.open = None;
                    self.close_over(ctx);
                    return false;
                }
                editor::ReturnAction::Cancel => form.returning = false,
                editor::ReturnAction::Close => return false,
            }
        }
        true
    }
}

/// The name of a new child takes the cursor, all of it selected.
fn focus_new_child(ctx: &Context, form: &mut Form) {
    let Some((key, since)) = &mut form.fresh else {
        return;
    };
    let Some(child) = form.children.iter().find(|child| child.key == *key) else {
        form.fresh = None;
        return;
    };
    let id = editor::child(key);
    if since.is_none() {
        select_all(ctx, id, &child.title);
    }
    // The field is not drawn while it scrolls into view, and loses the cursor.
    ctx.memory_mut(|memory| memory.request_focus(id));
    ctx.request_repaint();
    if since.get_or_insert_with(Instant::now).elapsed() >= SCROLL {
        form.fresh = None;
    }
}

fn select_all(ctx: &Context, id: Id, words: &str) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let end = CCursor::new(words.chars().count());
    let all = CCursorRange::two(CCursor::new(0), end);
    state.cursor.set_char_range(Some(all));
    state.store(ctx, id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_dialog::MadeUp;

    fn child(title: &str) -> Child {
        Child {
            key: "child-1".into(),
            title: title.into(),
            named: false,
            folder: 0,
            there: None,
            run: Some(Run::Profile(Provider::Codex, "work".into())),
            read_only: false,
            open: false,
        }
    }

    /// Someone closes the form while its session is saved.
    #[test]
    fn a_closed_form_is_there_again_when_its_session_was_not_saved() {
        use crate::launcher::team::Leading;
        let mut form = new_form();
        form.saving = Some(("Geni session created", None));
        form.closed = true;
        let mut leading = Leading {
            form: Some(form),
            ..Leading::default()
        };
        assert!(leading.shown_form().is_none() && leading.form.is_some());
        // Another New Geni session shows the one that is on its way.
        assert!(!leading.saves_again(Kind::Terminal, Subject::New));
        assert!(leading.saves_again(Kind::Geni, Subject::New));
        assert!(leading.form.as_ref().is_some_and(|form| !form.closed));

        leading.form.as_mut().unwrap().closed = true;
        leading.saved = Some(Err("The folder is gone.".into()));
        let mut form = leading.shown_form().expect("the form");
        assert!(!form.closed && form.name == "Storefront team");

        form.closed = true;
        leading.form = Some(form);
        leading.saved = Some(Ok(7));
        assert!(leading.shown_form().is_none() && leading.form.is_none());
        // The page says that it is saved.
        assert!(leading.saved.is_some());
    }

    fn new_form() -> Form {
        let mut form = Form::empty(Kind::Geni, Subject::New);
        form.folders = vec![PathBuf::from("storefront")];
        form.folder = Some(0);
        form.run = Some(Run::Profile(Provider::Codex, "work".into()));
        form.name = "Storefront team".into();
        form
    }

    #[test]
    fn a_folder_comes_to_the_form_that_asked_once_nothing_is_on_its_way() {
        let ctx = Context::default();
        let dialog = MadeUp::over(&ctx);
        let mut form = new_form();
        form.choose_folder(&ctx, Wants::Child("child-1".into()));
        assert!(form.chosen().is_none());
        dialog.cancel();
        assert!(form.chosen().is_none() && !form.choosing.waits());

        form.choose_folder(&ctx, Wants::Child("child-1".into()));
        dialog.choose(["export"]);
        form.saving = Some(("Geni session created", None));
        assert!(form.chosen().is_none());
        // It was not saved, so someone goes on with it.
        form.saving = None;
        let (wants, path) = form.chosen().expect("the folder");
        assert!(matches!(wants, Wants::Child(key) if key == "child-1"));
        assert_eq!((form.index_of(path), form.folders.len()), (1, 2));
        assert_eq!(form.index_of("storefront".into()), 0);

        // Another form gets nothing of the one before.
        form.choose_folder(&ctx, Wants::Program);
        form = new_form();
        dialog.choose(["tool.exe"]);
        assert!(form.chosen().is_none());
    }

    #[test]
    fn a_geni_session_needs_at_least_one_child_with_a_name() {
        let mut form = new_form();
        assert_eq!(form.problem().as_deref(), Some(wire::CHILD_REQUIRED));
        form.children.push(child(" "));
        assert_eq!(form.problem().as_deref(), Some(wire::NAME_CHILD));
        form.children[0].title = "Review the export".into();
        assert_eq!(form.problem(), None);
        form.children.clear();
        form.chosen.insert(wire::Key::here(3), false);
        assert_eq!(form.problem(), None);
        for session in 4..=15 {
            form.chosen.insert(wire::Key::here(session), false);
        }
        assert_eq!(
            form.problem().as_deref(),
            Some("Link up to 12 agent sessions.")
        );
    }

    #[test]
    fn children_that_are_not_shared_count() {
        let mut form = new_form();
        form.hidden = true;
        assert_eq!(form.problem(), None);
    }

    #[test]
    fn links_go_along_to_another_computer() {
        let there = |session| wire::Key {
            host: Some("remote".into()),
            session,
        };
        let here = wire::Key::here;
        // From this computer to the paired one, and back.
        assert_eq!(moved(&there(4), None, Some("remote")), Some(here(4)));
        assert_eq!(moved(&here(3), None, Some("remote")), None);
        assert_eq!(moved(&here(4), Some("remote"), None), Some(there(4)));
        // Between two paired ones.
        assert_eq!(moved(&here(4), Some("remote"), Some("vps")), Some(there(4)));
    }

    #[test]
    fn what_the_new_computer_cannot_link_goes_once() {
        let agent = |session| wire::Agent {
            key: wire::Key::here(session),
            provider: Provider::Codex,
            title: "Export".into(),
            computer: "Remote PC".into(),
            project: "storefront".into(),
            account: None,
            status: togle_session::AgentStatus::Ready,
            report: None,
            closed: None,
        };
        let mut form = new_form();
        form.chosen.insert(wire::Key::here(4), true);
        form.chosen.insert(wire::Key::here(5), false);
        form.moved = true;
        form.found(vec![agent(4)]);
        assert_eq!(form.chosen, BTreeMap::from([(wire::Key::here(4), true)]));
        // A session that ends later stays chosen, and saving says so.
        form.found(Vec::new());
        assert_eq!(form.chosen.len(), 1);
    }

    #[test]
    fn the_only_child_of_another_session_cannot_lead() {
        let lead = |members: &[u64]| wire::Lead {
            session: 1,
            name: "Friday release".into(),
            purpose: String::new(),
            revision: 1,
            paused: false,
            missing: false,
            provider: Provider::Codex,
            account: None,
            status: togle_session::AgentStatus::Ready,
            members: members.iter().copied().map(wire::Key::here).collect(),
        };
        let words = only_child(&[lead(&[3])], 3).expect("It has no other child.");
        assert!(words.starts_with("This is the only child of Friday release."));
        assert_eq!(only_child(&[lead(&[3, 4])], 3), None);
        assert_eq!(only_child(&[lead(&[4])], 3), None);
    }

    #[test]
    fn names_are_suggested_from_the_folder_and_stay_unique() {
        let taken = vec!["storefront".to_owned(), "Storefront team".to_owned()];
        assert_eq!(free_name("storefront", &taken), "storefront 2");
        assert_eq!(team_name("storefront", &taken), "Storefront team 2");
        assert_eq!(team_name("web", &taken), "Web team");
    }
}
