//! The sessions in the sidebar and in the wide list, with the groups of this
//! computer and what someone closed, pinned and searched for. A change that
//! fails detaches no terminal and stops no agent.
mod changes;
mod drag;
mod editor;
mod folds;
mod last;
pub(super) mod menu;
mod paired;
pub(super) mod pins;
pub(super) mod plan;
mod subjects;
pub(super) use subjects::Sorting;

use super::{computers::Place, refresh};
use crate::{
    agent_group::{
        paired::Target as Shared,
        places::{self, Places, Report},
    },
    devices::{Listed, PairedSessions},
    quick_task::GroupPicker,
    tasks::{TaskPanel, TaskTarget},
};
use changes::Basis;
use editor::{Dismiss, Editor};
use eframe::egui::{Context, Ui};
use last::Last;
use menu::About;
use plan::{Facts, Group, Plan, Shown, Target, Which};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    rc::Rc,
    time::{Instant, SystemTime},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::tree::{Filter, Kept, TreeAction, start::Kind},
    ui::{SessionNames, SessionStatus},
    view::Seen,
};
use togle_session::{Action, AgentGroups, GroupChange, Reply, Session};

#[derive(Default)]
pub(super) struct AgentList {
    pub(super) groups: AgentGroups,
    groups_read: Option<(Instant, refresh::Pending)>,
    changes: changes::Changes,
    pub(super) names: SessionNames,
    known: bool,
    editor: Option<Editor>,
    pending: Option<paired::Pending>,
    /// It stays until someone read it, also when a newer list comes.
    remote_problem: Option<String>,
    problem: Option<String>,
    folds: folds::Folds,
    saved: folds::Folds,
    file: Option<PathBuf>,
    pub(super) pins: pins::Pins,
    /// The dialogs of the folders and of task links.
    pub(super) dialogs: super::sessions::Dialogs,
    /// The computers in the wide list.
    pub(super) which: Which,
    sifted: Sifted,
    /// The session that was in front in the last frame, and the row of the
    /// part around it, which opened for it.
    front: Option<Place>,
    revealed: Option<String>,
    places: Places<u64>,
    drag: drag::Drag,
    /// The last rows of the sidebar and of the wide list. One frame can show
    /// both.
    last: [Option<Last>; 2],
    /// How often the rows were arranged.
    #[cfg(test)]
    built: usize,
    /// The page of the sidebar.
    pub(super) kept: Kept,
}

/// What someone closed while a search or a filter is on. The next search opens
/// everything again, and the full list keeps its own arrangement.
#[derive(Default)]
struct Sifted {
    search: String,
    filter: Filter,
    closed: BTreeSet<String>,
}

impl Sifted {
    fn follow(&mut self, search: &str, filter: Filter) {
        if self.search != search || self.filter != filter {
            *self = Self {
                search: search.to_owned(),
                filter,
                closed: BTreeSet::new(),
            };
        }
    }
}

/// This goes through all sessions, so no frame asks it for each row.
fn find(rows: &[Session], id: u64) -> Option<&Session> {
    #[cfg(test)]
    FOUND.set(FOUND.get() + 1);
    rows.iter().find(|row| row.id == id)
}

#[cfg(test)]
thread_local! {
    /// How often a test looked for a session.
    static FOUND: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the list gets from the rest of the window.
pub(super) struct View<'a> {
    /// The name of this computer.
    pub computer: &'a str,
    pub rows: &'a [Session],
    pub tasks: &'a TaskPanel,
    pub paired: &'a mut PairedSessions,
    /// The Geni sessions, which have a place of their own.
    pub leads: &'a HashMap<Place, String>,
    /// The session in front.
    pub front: Option<Place>,
}

/// Where new work starts. Without a path someone chooses the folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Spot {
    /// None is this computer.
    pub device: Option<String>,
    pub path: Option<String>,
    pub account: Option<String>,
    /// The group of a paired computer that takes what starts. Its computer
    /// knows the folder.
    pub group: Option<Shared>,
}

/// What someone wants that reaches beyond the list.
#[derive(Debug)]
pub(super) enum Destination {
    Session(Place),
    /// Opens it with the question whether to end it in its terminal.
    TakeOver(u64),
    New(Spot, Kind),
    Task(GroupPicker),
    PairedTask(Shared),
    /// The folders of a computer, with this one in front.
    Folders(Spot),
    Link(Place),
    Unlink(Place),
    /// Makes the session a Geni session, or opens the settings of one.
    Geni(Place),
    /// The sessions this agent can work with.
    Partners(u64),
    OpenTask(TaskTarget),
    /// The settings of the computers.
    Computer,
}

/// What decides where the row of this agent stands.
fn standing(session: &Session) -> Report<u64> {
    Report {
        key: session.id,
        status: SessionStatus::from_local(session),
        answer: session.new_turn,
        updated: session.updated_at,
    }
}

impl AgentList {
    pub(super) fn heading(&self, session: &Session) -> crate::session_header::Heading {
        let mut heading = crate::session_header::Heading::local(session, &self.groups, &self.names);
        if self.known && self.editor.is_none() && session.agent_item() {
            heading.archived = Some(self.groups.archived.contains(&session.id));
        }
        heading.links = true;
        heading.makes = self.known && session.agent_item() && session.cli.is_some();
        heading
    }

    pub(super) fn is_archived(&self, session: u64) -> bool {
        self.groups.archived.contains(&session)
    }

    pub(super) fn archived(&self) -> &BTreeSet<u64> {
        &self.groups.archived
    }

    /// What someone calls a session, also when no agent runs in it.
    pub(super) fn title(&self, session: &Session) -> String {
        self.groups.title(session)
    }

    pub(super) fn set_archived(&mut self, client: &mut Client, session: u64, archived: bool) {
        if self.known && self.editor.is_none() {
            self.save(client, GroupChange::Archive { session, archived });
        }
    }

    /// The groups from after a session that just started got its name.
    pub(super) fn named(&mut self, reply: std::io::Result<Reply>) {
        match reply {
            Ok(Reply::AgentGroups(groups)) => {
                if !self.known || groups.version > self.version() {
                    self.groups_read = None;
                    self.have(groups);
                    self.known = true;
                    self.problem = None;
                }
            }
            fail => self.problem = Some(error(fail)),
        }
    }

    pub(super) fn editing(&self) -> bool {
        self.editor.is_some() || self.pending.is_some()
    }

    pub(super) fn reconnected(&mut self) {
        self.groups_read = None;
        self.known = false;
        self.lose_changes();
        self.groups = AgentGroups::default();
        self.drag = drag::Drag::default();
        if self.pending.take().is_some() && self.editor.is_none() {
            self.remote_problem =
                Some("The connection changed. Check the remote groups before retrying.".into());
        }
        self.names = SessionNames::default();
        if let Some(editor) = &mut self.editor {
            editor.error = Some("Togle reconnected. Review the list before saving changes.".into());
        }
    }

    pub(super) fn refresh(&mut self, client: &mut Client, rows: &[Session]) {
        self.refresh_groups(client);
        self.names = SessionNames::local(rows, &self.groups);
    }

    /// Publish fresh session status immediately. Even if the next list arrives
    /// first, let the outstanding group read finish and use the newest rows.
    pub(super) fn observe(&mut self, rows: &[Session]) {
        self.names = SessionNames::local(rows, &self.groups);
        self.groups_read
            .get_or_insert_with(|| (Instant::now(), refresh::Pending::default()));
    }

    pub(super) fn poll_groups(&mut self, ctx: &Context, client: &mut Client, rows: &[Session]) {
        if self.settle_changes(client) {
            self.names = SessionNames::local(rows, &self.groups);
        }
        // What the computer says before it has every change is old.
        if self.changing() {
            return;
        }
        let Some((started, pending)) = &mut self.groups_read else {
            return;
        };
        if !client.supports_agent_groups() {
            self.groups_read = None;
            self.known = false;
            return;
        }
        let query = refresh::Query::AgentGroups(self.known.then_some(self.groups.version));
        let Some(reply) = pending.poll(ctx, client, *started, query) else {
            return;
        };
        self.groups_read = None;
        let updated = matches!(&reply, Ok(Reply::AgentGroups(_)));
        self.apply_groups(reply);
        if updated {
            self.names = SessionNames::local(rows, &self.groups);
        }
    }

    fn refresh_groups(&mut self, client: &mut Client) {
        self.groups_read = None;
        if !client.supports_agent_groups() {
            self.known = false;
            return;
        }
        self.apply_groups(client.call(Action::AgentGroups {
            known: self.known.then_some(self.version()),
        }));
    }

    fn apply_groups(&mut self, reply: std::io::Result<Reply>) {
        match reply {
            Ok(Reply::Ok) if self.known => {}
            Ok(Reply::AgentGroups(groups)) => {
                self.have(groups);
                self.known = true;
                self.problem = None;
            }
            fail => {
                self.known = false;
                self.problem = Some(error(fail));
            }
        }
    }

    /// Arranges what the computers report. The wide list has a search and a
    /// filter. The sidebar shows everything.
    pub(super) fn arrange(
        &mut self,
        ui: &Ui,
        view: View<'_>,
        wide: Option<(&str, Filter)>,
    ) -> Rc<Plan> {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.arrange_at(ui, view, wide, now)
    }

    fn arrange_at(
        &mut self,
        ui: &Ui,
        view: View<'_>,
        wide: Option<(&str, Filter)>,
        now: u64,
    ) -> Rc<Plan> {
        // The groups that someone drags an agent over stay as they were, while
        // the host goes on sorting others.
        let held = self.drag.begin_frame(ui.ctx());
        let groups = held.as_deref();
        let still = places::aims(ui);
        let at = Instant::now();
        self.places.follow(view.rows.iter().map(standing), still);
        view.paired.take_places(at, still);
        let (search, filter) = wide.unwrap_or_default();
        let search = search.trim().to_lowercase();
        self.sifted.follow(&search, filter);
        // Both lists share the session in front, so this comes before the
        // question whether one of them still has its rows.
        if view.front.is_none() {
            self.front = None;
        }
        let came = view.front.is_some() && view.front != self.front;
        let list = usize::from(wide.is_some());
        if let Some(last) = &self.last[list] {
            let facts = self.facts(&view, groups, &[], now);
            let shown = self.shown(wide.is_some(), &search, filter);
            if came == last.missed && last.fits(&facts, &shown, view.paired, at) {
                // What `Last` leaves out would stay old in the window. Each
                // test that shows the list looks for that.
                #[cfg(all(test, debug_assertions))]
                {
                    let paired = view.paired.list(at);
                    let facts = self.facts(&view, groups, &paired, now);
                    let facts = Facts {
                        seek: came && facts.home().is_some(),
                        ..facts
                    };
                    let same = *last.plan == Plan::build(&facts, &shown);
                    assert!(same, "the list is old");
                }
                return last.plan.clone();
            }
        }
        let paired = view.paired.list(at);
        let home = came.then(|| self.facts(&view, groups, &paired, now).home());
        let home = home.flatten();
        let seek = home.is_some();
        if let Some(home) = home {
            self.revealed = self.folds.reveal(home);
            self.front.clone_from(&view.front);
        }
        let facts = Facts {
            seek,
            ..self.facts(&view, groups, &paired, now)
        };
        let shown = self.shown(wide.is_some(), &search, filter);
        let plan = Rc::new(Plan::build(&facts, &shown));
        let mut last = Last::new(plan.clone(), &facts, &shown, view.paired.told(at));
        last.missed = came && !seek;
        self.last[list] = Some(last);
        #[cfg(test)]
        {
            self.built += 1;
        }
        plan
    }

    /// `groups` are the ones that someone saw who drags an agent now.
    fn facts<'a>(
        &'a self,
        view: &'a View<'_>,
        groups: Option<&'a AgentGroups>,
        paired: &'a [Listed<'a>],
        now: u64,
    ) -> Facts<'a> {
        Facts {
            computer: view.computer,
            rows: view.rows,
            groups: groups.unwrap_or(&self.groups),
            names: &self.names,
            places: &self.places,
            tasks: view.tasks,
            paired,
            pins: self.pins.all(),
            leads: view.leads,
            front: view.front.clone(),
            seek: false,
            revealed: self.revealed.as_deref(),
            held: self.drag.held(),
            aimed: self.drag.aimed(),
            entered: self.drag.entered(),
            now,
        }
    }

    fn shown<'a>(&'a self, wide: bool, search: &'a str, filter: Filter) -> Shown<'a> {
        static ALL: Which = Which::All;
        Shown {
            which: if wide { &self.which } else { &ALL },
            search,
            filter,
            folds: &self.folds,
            closed: &self.sifted.closed,
        }
    }

    /// Opens or closes a row.
    pub(super) fn fold(&mut self, client: &mut Client, plan: &Plan, key: &str) {
        if self.sifting() {
            if !self.sifted.closed.remove(key) {
                self.sifted.closed.insert(key.to_owned());
            }
            return;
        }
        let revealed = self.revealed.take_if(|revealed| revealed == key);
        match plan.targets.get(key) {
            // The computer keeps the parts of its groups.
            Some(Target::Group(Group {
                device: None,
                key: group,
                earlier,
                subject: Some(subject),
                ..
            })) => {
                let folded = plan.open.contains(key);
                let closed = self.groups.subjects.folded(group, subject, *earlier);
                // It was only open for the session in front.
                if revealed.is_some() && closed || !self.known {
                    return;
                }
                let change = GroupChange::FoldSubject {
                    group: group.clone(),
                    subject: subject.clone(),
                    earlier: *earlier,
                    folded,
                };
                self.save(client, change);
            }
            Some(target) => self.folds.turn(target),
            None => {}
        }
        self.remember_folds();
    }

    /// The wide list has a search or a filter on.
    fn sifting(&self) -> bool {
        !self.sifted.search.is_empty() || self.sifted.filter != Filter::All
    }

    /// What someone does with the rows besides pressing them: their menus and
    /// dragging an agent into another group.
    pub(super) fn follow(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        seen: &Seen<TreeAction>,
        plan: &Plan,
        mut about: About<'_>,
    ) -> Option<Destination> {
        let version = self.groups.version;
        let next = self.menus(client, seen, plan, &mut about);
        self.follow_drag(ui, client, seen, plan, about.rows);
        if self.groups.version != version {
            self.names = SessionNames::local(about.rows, &self.groups);
        }
        next
    }

    /// The agent that someone starts to drag in this frame.
    fn taken<'a>(
        &self,
        seen: &Seen<TreeAction>,
        plan: &Plan,
        rows: &'a [Session],
    ) -> Option<&'a Session> {
        plan.targets.iter().find_map(|(key, target)| {
            let Target::Session(Place::Local(id)) = target else {
                return None;
            };
            let answer = seen.answer(key.as_str())?;
            if !answer.drag_started_by(eframe::egui::PointerButton::Primary) {
                return None;
            }
            let row = find(rows, *id)?;
            (row.agent_item() && !self.groups.archived.contains(id)).then_some(row)
        })
    }

    fn follow_drag(
        &mut self,
        ui: &Ui,
        client: &mut Client,
        seen: &Seen<TreeAction>,
        plan: &Plan,
        rows: &[Session],
    ) {
        let ctx = ui.ctx();
        if self.known
            && !self.editing()
            && self.drag.held().is_none()
            && let Some(row) = self.taken(seen, plan, rows)
        {
            self.drag.take(ctx, row, &self.groups);
        }
        let Some(observed) = self.drag.observed() else {
            return;
        };
        let at = ctx.pointer_latest_pos();
        let below = at.and_then(|at| plan.below(seen, at));
        let change = self.drag.over(ctx, below, rows, &observed);
        if !ctx.input(|input| input.pointer.primary_released()) {
            return;
        }
        self.drag.end(ctx);
        ctx.request_repaint();
        let Some(change) = change else { return };
        if self.known && drag::compatible(&observed, &self.groups, rows, &change) {
            let basis = Basis::Drag(observed, rows.to_vec());
            self.send(client, basis, change, None);
        } else if self.known {
            self.problem = Some(changes::MOVED.into());
        }
    }

    /// The dialog for a name, over everything else.
    pub(super) fn show_editor(&mut self, ctx: &Context, client: &mut Client, rows: &[Session]) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        match editor.show(ctx, self.pending.is_some()) {
            Some(Dismiss::Remote(target, change)) => self.edit_remote(client, target, change),
            Some(Dismiss::Save(change)) => {
                self.save_edit(client, change);
                self.names = SessionNames::local(rows, &self.groups);
            }
            Some(Dismiss::Cancel) => self.editor = None,
            None => {}
        }
    }

    /// Where work starts that someone wants in this group.
    pub(super) fn spot(&self, group: &Group) -> Spot {
        let device = group.device.clone();
        let own = |path: &String| self.pins.find(device.as_deref(), path);
        let pin = group.path.as_ref().and_then(own);
        let shared = group.shared.as_ref();
        Spot {
            account: pin.and_then(|pin| pin.account.clone()),
            path: group.path.clone(),
            group: shared.filter(|shared| shared.start).cloned(),
            device,
        }
    }

    /// What went wrong with the groups, or what still happens then.
    pub(super) fn news(&self) -> Option<(&str, bool)> {
        if self.pending.is_some() && self.editor.is_none() {
            return Some(("Moving the session…", true));
        }
        let problem = self.remote_problem.as_ref().or(self.problem.as_ref());
        problem.map(|problem| (problem.as_str(), false))
    }

    /// The names of the folders that are pinned on this computer, or on a
    /// paired one.
    pub(super) fn pinned_folders(&self, device: Option<&str>) -> Vec<String> {
        let name = |path: &str| {
            let folder = path.trim_end_matches(['/', '\\']);
            let last = folder.rsplit(['/', '\\']).next().unwrap_or_default();
            if last.is_empty() { path } else { last }.to_owned()
        };
        self.pins.on(device).map(|pin| name(&pin.path)).collect()
    }

    /// Someone read it.
    pub(super) fn dismiss_news(&mut self) {
        if self.remote_problem.take().is_none() {
            self.problem = None;
        }
    }
}

fn error(failed: std::io::Result<Reply>) -> String {
    match failed {
        Ok(Reply::Error(message)) => message,
        _ => "Could not confirm agent groups on this computer.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_updates_share_one_group_read_until_reconnect() {
        let mut list = AgentList::default();
        list.observe(&[]);
        let started = Instant::now() + std::time::Duration::from_secs(1);
        list.groups_read.as_mut().unwrap().0 = started;
        list.observe(&[]);
        assert_eq!(list.groups_read.as_ref().unwrap().0, started);
        list.reconnected();
        assert!(list.groups_read.is_none());
    }

    #[test]
    fn unchanged_groups_retain_the_cached_version() {
        let mut list = AgentList::default();
        let groups = AgentGroups {
            version: 42,
            ..Default::default()
        };
        list.apply_groups(Ok(Reply::AgentGroups(groups)));
        list.apply_groups(Ok(Reply::Ok));
        assert!(list.known);
        assert_eq!(list.groups.version, 42);
        assert!(list.problem.is_none());
    }
}
