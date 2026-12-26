//! The menus of the rows. They offer what has no button of its own there. A
//! right click opens one, and so does Shift+F10 on the row with the keyboard.
use super::{
    AgentList, Destination, Spot,
    editor::{Editor, Subject},
    pins::Pin,
    plan::{Group, Plan, Target},
};
use crate::{
    agent_group::{list::actions, paired::Target as Shared},
    devices::PairedSessions,
    launcher::computers::Place,
    quick_task::GroupPicker,
    tasks::TaskPanel,
};
use eframe::egui::Ui;
use togle_native_host::Client;
use togle_native_terminal::{
    pages::tree::{TreeAction, start::Kind},
    ui::{MenuItem, menu_divider},
    view::Seen,
};
use togle_session::{AgentGroups, GroupChange, Session, SharedGroupChange, SharedGroupKind};

/// What the menus need to know about the rest of the window.
pub(in crate::launcher) struct About<'a> {
    /// The sessions that are Geni sessions.
    pub leads: &'a [Place],
    pub session_tools: bool,
    pub rows: &'a [Session],
    pub tasks: &'a TaskPanel,
    pub paired: &'a mut PairedSessions,
}

/// What someone chose.
#[derive(Debug)]
enum Act {
    Go(Destination),
    Edit(Subject, String),
    Change(GroupChange),
    /// Puts a session of a paired computer into another of its groups.
    Move(Shared, u64),
    Pin(Pin),
    Unpin(Option<String>, String),
    /// Reads the sessions of a paired computer again.
    Ask(String),
}

fn item(ui: &mut Ui, words: &str) -> bool {
    MenuItem::new(words).show(ui, true)
}

impl AgentList {
    pub(super) fn menus(
        &mut self,
        client: &mut Client,
        seen: &Seen<TreeAction>,
        plan: &Plan,
        about: &mut About<'_>,
    ) -> Option<Destination> {
        let act = self.chosen(seen, plan, about, client.supports_take_over())?;
        self.act(client, act, about)
    }

    /// Shows the menu that is open. `moves` says that a conversation can come
    /// here from a terminal elsewhere.
    fn chosen(
        &self,
        seen: &Seen<TreeAction>,
        plan: &Plan,
        about: &About<'_>,
        moves: bool,
    ) -> Option<Act> {
        let mut act = None;
        for (key, target) in &plan.targets {
            let Some(answer) = seen.answer(key.as_str()) else {
                continue;
            };
            let act = &mut act;
            match target {
                Target::Computer(device) => {
                    let device = device.as_deref();
                    actions(answer, |ui| *act = self.computer_menu(ui, device));
                }
                Target::Group(group) if group.subject.is_none() => {
                    actions(answer, |ui| *act = self.group_menu(ui, group, plan));
                }
                Target::Session(Place::Local(id)) => {
                    if let Some(row) = about.rows.iter().find(|row| row.id == *id) {
                        let takes = moves && row.can_move_here();
                        actions(answer, |ui| {
                            *act = self.session_menu(ui, row, about, takes, plan);
                        });
                    }
                }
                Target::Session(Place::Paired { device, key: id }) => {
                    let home = plan.group_of(key).and_then(|group| group.shared.as_ref());
                    let tasks = about.tasks;
                    actions(answer, |ui| {
                        *act = paired_menu(ui, device, id, home, tasks, plan);
                    });
                }
                _ => {}
            }
        }
        act
    }

    fn computer_menu(&self, ui: &mut Ui, device: Option<&str>) -> Option<Act> {
        let spot = Spot {
            device: device.map(str::to_owned),
            ..Spot::default()
        };
        let mut act = None;
        if item(ui, "New session") {
            act = Some(Act::Go(Destination::New(spot.clone(), Kind::Agent)));
        }
        if device.is_none() && self.known && item(ui, "New group") {
            act = Some(Act::Edit(Subject::New { takes: None }, String::new()));
        }
        if item(ui, "Pinned folders") {
            act = Some(Act::Go(Destination::Folders(spot)));
        }
        if let Some(device) = device
            && item(ui, "Refresh sessions")
        {
            act = Some(Act::Ask(device.to_owned()));
        }
        menu_divider(ui);
        if item(ui, "Device settings") {
            act = Some(Act::Go(Destination::Computer));
        }
        act
    }

    fn group_menu(&self, ui: &mut Ui, group: &Group, plan: &Plan) -> Option<Act> {
        let mut act = None;
        let device = group.device.clone();
        let shared = group.shared.as_ref();
        let starts = shared.filter(|shared| shared.start);
        let spot = self.spot(group);
        if group.path.is_some() && item(ui, "New terminal") {
            let next = Destination::New(spot.clone(), Kind::Terminal);
            act = Some(Act::Go(next));
        }
        if (group.path.is_some() || starts.is_some()) && item(ui, "New agent") {
            act = Some(Act::Go(Destination::New(spot.clone(), Kind::Agent)));
        }
        if device.is_none() && group.key != "scheduled" {
            if item(ui, "New task") {
                let groups = plan.groups.clone();
                let picker = GroupPicker::new(groups, &group.key, self.groups.version);
                act = Some(Act::Go(Destination::Task(picker)));
            }
        } else if let Some(target) = starts
            && item(ui, "New task")
        {
            act = Some(Act::Go(Destination::PairedTask(target.clone())));
        }
        if let Some(path) = &group.path {
            menu_divider(ui);
            if group.pinned {
                if item(ui, "Unpin folder") {
                    act = Some(Act::Unpin(device.clone(), path.clone()));
                }
            } else if item(ui, "Pin folder") {
                act = Some(Act::Pin(Pin {
                    device: device.clone(),
                    path: path.clone(),
                    account: None,
                }));
            }
            if item(ui, "Pinned folders") {
                act = Some(Act::Go(Destination::Folders(spot)));
            }
        }
        let (edits, made) = match (&device, shared) {
            (None, _) => (self.known, group.key.starts_with("made:")),
            (_, Some(shared)) => (shared.edit, shared.group.kind == SharedGroupKind::Custom),
            _ => (false, false),
        };
        if edits {
            if act.is_some() || starts.is_some() || device.is_none() {
                menu_divider(ui);
            }
            let subject = |remove| match shared {
                Some(target) => Subject::Shared {
                    target: target.clone(),
                    remove,
                },
                None if remove => Subject::Remove(group.key.clone()),
                None => Subject::Group(group.key.clone()),
            };
            let name = || shared.map_or_else(|| group.name.clone(), |own| own.group.name.clone());
            if item(ui, "Rename group") {
                act = Some(Act::Edit(subject(false), name()));
            }
            if made && MenuItem::new("Remove group").danger().show(ui, true) {
                act = Some(Act::Edit(subject(true), name()));
            }
        }
        act
    }

    fn session_menu(
        &self,
        ui: &mut Ui,
        row: &Session,
        about: &About<'_>,
        takes: bool,
        plan: &Plan,
    ) -> Option<Act> {
        let place = Place::Local(row.id);
        let mut act = task_items(ui, &place, row.id, None, about.tasks);
        if takes && item(ui, "Take over") {
            act = Some(Act::Go(Destination::TakeOver(row.id)));
        }
        if !self.known {
            return act;
        }
        menu_divider(ui);
        let session = row.id;
        if item(ui, "Rename session") {
            let name = self.groups.title(row);
            act = Some(Act::Edit(Subject::Session(session), name));
        }
        if !row.agent_item() {
            return act;
        }
        let words = if about.leads.contains(&place) {
            "Manage Geni session"
        } else {
            "Make Geni session"
        };
        if row.cli.is_some() && item(ui, words) {
            act = Some(Act::Go(Destination::Geni(place.clone())));
        }
        let archived = self.groups.archived.contains(&session);
        if about.session_tools && row.cli.is_some() && !archived && item(ui, "Works with…") {
            act = Some(Act::Go(Destination::Partners(session)));
        }
        if !archived {
            ui.menu_button("Move to group", |ui| {
                let current = self.groups.group(row);
                let place = |group| Some(Act::Change(GroupChange::Place { session, group }));
                if self.groups.placed.contains_key(&session) && item(ui, "Original group") {
                    act = place(None);
                }
                for group in &plan.groups {
                    let one = MenuItem::new(&group.name).checked(current == group.key);
                    if one.show(ui, true) && current != group.key {
                        // Its own group needs no entry in the list of moves.
                        let home = AgentGroups::home(row) == group.key;
                        act = place((!home).then(|| group.key.clone()));
                    }
                }
                menu_divider(ui);
                if item(ui, "New group…") {
                    let takes = Some(session);
                    act = Some(Act::Edit(Subject::New { takes }, String::new()));
                }
            });
        }
        let label = match archived {
            true => "Restore session",
            false => "Archive session",
        };
        if item(ui, label) {
            act = Some(Act::Change(GroupChange::Archive {
                session,
                archived: !archived,
            }));
        }
        act
    }

    fn act(&mut self, client: &mut Client, act: Act, about: &mut About<'_>) -> Option<Destination> {
        match act {
            Act::Go(next) => return Some(next),
            Act::Pin(pin) => self.pins.pin(pin),
            Act::Unpin(device, path) => self.pins.unpin(device.as_deref(), &path),
            Act::Ask(device) => about.paired.ask_again(&device),
            _ if self.editing() => {}
            Act::Edit(subject, name) => {
                self.editor = Some(Editor::new(subject, name, self.groups.version));
            }
            Act::Change(change) => self.save(client, change),
            Act::Move(target, session) => {
                let member = target.group.member;
                let change = SharedGroupChange::Place { member, session };
                self.edit_remote(client, target, change);
            }
        }
        None
    }
}

/// What someone can do about the task of an agent.
fn task_items(
    ui: &mut Ui,
    place: &Place,
    session: u64,
    device: Option<&str>,
    tasks: &TaskPanel,
) -> Option<Act> {
    let Some((task, title)) = tasks.linked(device, session) else {
        return item(ui, "Link task").then(|| Act::Go(Destination::Link(place.clone())));
    };
    let mut act = None;
    if MenuItem::new("Open task").detail(&title).show(ui, true) {
        act = Some(Act::Go(Destination::OpenTask(task)));
    }
    if item(ui, "Unlink task") {
        act = Some(Act::Go(Destination::Unlink(place.clone())));
    }
    act
}

fn paired_menu(
    ui: &mut Ui,
    device: &str,
    key: &str,
    home: Option<&Shared>,
    tasks: &TaskPanel,
    plan: &Plan,
) -> Option<Act> {
    let session = key.parse().ok()?;
    let place = Place::Paired {
        device: device.to_owned(),
        key: key.to_owned(),
    };
    let mut act = task_items(ui, &place, session, Some(device), tasks);
    if let Some(home) = home {
        let all = plan.moves.get(device).map_or(&[][..], Vec::as_slice);
        let others = all.iter();
        let others = others.filter(|target| target.group.member != home.group.member);
        let mut others = others.peekable();
        if others.peek().is_some() {
            menu_divider(ui);
        }
        for target in others {
            if item(ui, &format!("Move to {}", target.label(all))) {
                act = Some(Act::Move(target.clone(), session));
            }
        }
    }
    act
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests;
