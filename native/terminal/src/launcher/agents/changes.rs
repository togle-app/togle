//! A change to the groups of this computer. The list shows it at once and goes
//! back with a note after a refusal. A change waits for the one before it, so
//! every press goes out once and in its order. Whoever quits before all of them
//! are saved is asked first, because the program then waits only a moment.
use super::{AgentList, drag, editor::Editor, error};
use crate::launcher::refresh::{Chain, Course, Pending};
use std::{collections::VecDeque, sync::Arc, time::Instant};
use togle_native_host::Client;
use togle_session::{Action, AgentGroups, GroupChange, Reply, Session, SubjectFold};

/// Each change that waits has a connection of its own.
const MOST: usize = 8;
const BUSY: &str = "Togle still saves your last changes to the list. Try again in a moment.";
const BEHIND: &str =
    "Togle did not save your change before this one. Check the list and try again.";
const LOST: &str = "Togle reconnected. Check whether your last change is in the list.";
pub(super) const MOVED: &str = "The agent or destination changed. Check the list and drag again.";
const SORTED: &str = "Sorting changed in another window. Review the current setting.";

/// What still has to be as someone saw it when their change goes out.
pub(super) enum Basis {
    /// All groups, by their version.
    All(u64),
    /// What a drag is about. The host goes on sorting others meanwhile.
    Drag(Arc<AgentGroups>, Vec<Session>),
    /// Whether the tasks are sorted, and for which account. A new name in
    /// another window changes nothing about that.
    Sorting(bool, Option<String>),
}

impl Basis {
    /// Why the change doesn't fit the groups that the computer has now.
    fn refuses(&self, now: &AgentGroups, change: &GroupChange) -> Option<&'static str> {
        let (same, why) = match self {
            Self::All(_) => return None,
            Self::Drag(before, rows) => (drag::compatible(before, now, rows, change), MOVED),
            Self::Sorting(enabled, connection) => {
                let now = &now.subjects;
                let same = *enabled == now.enabled && *connection == now.connection;
                (same, SORTED)
            }
        };
        (!same).then_some(why)
    }
}

struct Kept {
    groups: AgentGroups,
    /// The new group is there, but its session did not move into it.
    note: Option<String>,
}

enum Refused {
    /// The computer said no. It has these groups.
    No(String, Option<Box<AgentGroups>>),
    /// Nobody knows whether it counts.
    Unclear(String),
    /// The change before it did not count, so this one never went out.
    Behind,
}

struct Sent {
    change: GroupChange,
    /// The dialog that rests until the answer is there.
    edit: Option<u64>,
    course: Course<Result<Kept, Refused>>,
}

#[derive(Default)]
pub(super) struct Changes {
    /// What the computer has, without the changes that are on their way.
    kept: AgentGroups,
    sent: VecDeque<Sent>,
    /// The next change waits for the version that the newest one made.
    chain: Chain<u64>,
    /// How many changes came from a dialog.
    dialogs: u64,
}

impl AgentList {
    /// A press in the list, about the groups that it shows now.
    pub(super) fn save(&mut self, client: &mut Client, change: GroupChange) {
        let basis = Basis::All(self.groups.version);
        self.send(client, basis, change, None);
    }

    /// What someone wrote in the dialog, which rests until the answer is there.
    pub(super) fn save_edit(&mut self, client: &mut Client, change: GroupChange) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        self.changes.dialogs += 1;
        let edit = Some(self.changes.dialogs);
        editor.saves = edit;
        editor.error = None;
        let basis = Basis::All(editor.version);
        self.send(client, basis, change, edit);
    }

    pub(super) fn send(
        &mut self,
        client: &mut Client,
        basis: Basis,
        change: GroupChange,
        edit: Option<u64>,
    ) {
        if self.changes.sent.len() >= MOST {
            self.refuse(edit, BUSY.into());
            return;
        }
        self.groups_read = None;
        let follows = self.changing();
        if !follows {
            self.changes.kept.clone_from(&self.groups);
        }
        let takes = edit.and(self.editor.as_ref()).and_then(Editor::takes);
        let sends = change.clone();
        let course = self.changes.chain.start(client, move |host, made| {
            let after = made.filter(|_| follows);
            let end = match follows && after.is_none() {
                true => Err(Refused::Behind),
                false => carry_out(host, &basis, sends, takes, after),
            };
            let version = end.as_ref().ok().map(|kept| kept.groups.version);
            (end, version)
        });
        foresee(&mut self.groups, &change);
        self.changes.sent.push_back(Sent {
            change,
            edit,
            course,
        });
        self.settle_changes(client);
    }

    /// Says whether the groups are others now.
    pub(super) fn settle_changes(&mut self, client: &Client) -> bool {
        let mut news = false;
        while let Some(first) = self.changes.sent.front() {
            let Some(end) = first.course.take(client) else {
                break;
            };
            let Some(sent) = self.changes.sent.pop_front() else {
                break;
            };
            news = true;
            match end.unwrap_or_else(|fail| Err(Refused::Unclear(error(Err(fail))))) {
                Ok(kept) => self.counted(&sent, kept),
                Err(refused) => self.refused(&sent, refused),
            }
        }
        news
    }

    pub(in crate::launcher) fn changing(&self) -> bool {
        !self.changes.sent.is_empty()
    }

    /// The version that the computer has, without what is on its way.
    pub(super) fn version(&self) -> u64 {
        match self.changing() {
            true => self.changes.kept.version,
            false => self.groups.version,
        }
    }

    /// The computer has these groups. What is on its way stays on top.
    pub(super) fn have(&mut self, groups: AgentGroups) {
        self.changes.kept = groups;
        self.show_kept();
    }

    /// The answers belong to a connection that is gone. The changes still go
    /// out, so someone has to look what came of them.
    pub(super) fn lose_changes(&mut self) {
        let dialog = self.editor.as_mut().and_then(|editor| editor.saves.take());
        let mut sent = self.changes.sent.drain(..);
        // An open dialog says it itself.
        if sent.any(|sent| sent.edit.is_none() || sent.edit != dialog) {
            self.remote_problem = Some(LOST.into());
        }
        drop(sent);
        self.changes.chain = Chain::default();
    }

    fn show_kept(&mut self) {
        self.groups.clone_from(&self.changes.kept);
        for sent in &self.changes.sent {
            foresee(&mut self.groups, &sent.change);
        }
    }

    fn counted(&mut self, sent: &Sent, kept: Kept) {
        // A session that just started can have brought newer groups.
        if kept.groups.version >= self.changes.kept.version {
            self.changes.kept = kept.groups;
        }
        self.show_kept();
        self.known = true;
        if kept.note.is_some() {
            self.read_groups_again();
        }
        self.problem = kept.note;
        if self.edits(sent.edit).is_some() {
            self.editor = None;
        }
        let quiet = matches!(
            sent.change,
            GroupChange::SortSubjects { .. } | GroupChange::FoldSubject { .. }
        );
        if !quiet {
            self.folds.local = false;
        }
    }

    fn refused(&mut self, sent: &Sent, refused: Refused) {
        // What someone holds now can be from groups that never were.
        self.drag = drag::Drag::default();
        let (why, certain) = match refused {
            Refused::No(why, Some(now)) => {
                if now.version >= self.changes.kept.version {
                    self.changes.kept = *now;
                }
                (why, true)
            }
            Refused::No(why, None) | Refused::Unclear(why) => {
                self.read_groups_again();
                (why, false)
            }
            Refused::Behind => (BEHIND.into(), true),
        };
        self.show_kept();
        // Without an answer the dialog keeps its version. If the change counts
        // after all, the same press again is refused and nothing comes twice.
        let version = self.changes.kept.version;
        if certain && let Some(editor) = self.edits(sent.edit) {
            editor.version = version;
        }
        // The one that didn't count says more than those behind it.
        let first = why != BEHIND || self.problem.is_none();
        if first || self.edits(sent.edit).is_some() {
            self.refuse(sent.edit, why);
        }
    }

    fn read_groups_again(&mut self) {
        self.groups_read = Some((Instant::now(), Pending::default()));
    }

    /// The dialog that this change came from, while it is still open.
    fn edits(&mut self, edit: Option<u64>) -> Option<&mut Editor> {
        let editor = self.editor.as_mut()?;
        (edit.is_some() && editor.saves == edit).then_some(editor)
    }

    fn refuse(&mut self, edit: Option<u64>, why: String) {
        if let Some(editor) = self.edits(edit) {
            editor.saves = None;
            editor.error = Some(why);
        } else {
            self.problem = Some(why);
        }
    }
}

/// `after` is the version that the change before this one made.
fn carry_out(
    host: &mut Client,
    basis: &Basis,
    change: GroupChange,
    takes: Option<u64>,
    after: Option<u64>,
) -> Result<Kept, Refused> {
    let version = if let Basis::All(version) = basis {
        after.unwrap_or(*version)
    } else {
        let now = match host.call(Action::AgentGroups { known: None }) {
            Ok(Reply::AgentGroups(now)) => now,
            fail => return Err(Refused::Unclear(error(fail))),
        };
        if let Some(why) = basis.refuses(&now, &change) {
            return Err(Refused::No(why.into(), Some(Box::new(now))));
        }
        now.version
    };
    let mut groups = match host.call(Action::ChangeAgentGroups { version, change }) {
        Ok(Reply::AgentGroups(groups)) => groups,
        Ok(Reply::Error(why)) => {
            let now = match host.call(Action::AgentGroups { known: None }) {
                Ok(Reply::AgentGroups(now)) => Some(Box::new(now)),
                _ => None,
            };
            return Err(Refused::No(why, now));
        }
        fail => return Err(Refused::Unclear(error(fail))),
    };
    let mut note = None;
    // The new group takes the session that someone made it for.
    if let Some(session) = takes
        && let Some(new) = groups.made.last()
    {
        let version = groups.version;
        let group = Some(new.key.clone());
        let change = GroupChange::Place { session, group };
        match host.call(Action::ChangeAgentGroups { version, change }) {
            Ok(Reply::AgentGroups(placed)) => groups = placed,
            fail => note = Some(error(fail)),
        }
    }
    Ok(Kept { groups, note })
}

/// Shows a change until its answer is there. The dialog rests for its own
/// change, so a name and a new group come with the answer.
fn foresee(groups: &mut AgentGroups, change: &GroupChange) {
    groups.version += 1;
    let subjects = &mut groups.subjects;
    match change {
        GroupChange::Archive { session, archived } => {
            if *archived {
                groups.archived.insert(*session);
            } else {
                groups.archived.remove(session);
            }
        }
        GroupChange::Place { session, group } => {
            subjects.placed.remove(session);
            if let Some(group) = group {
                groups.placed.insert(*session, group.clone());
            } else {
                groups.placed.remove(session);
            }
        }
        GroupChange::PlaceInSubject {
            session,
            group,
            subject,
            earlier,
        } => {
            fold(&mut subjects.folded, group, subject, *earlier, false);
            subjects.placed.insert(*session, subject.clone());
            groups.placed.insert(*session, group.clone());
        }
        GroupChange::FoldSubject {
            group,
            subject,
            earlier,
            folded,
        } => fold(&mut subjects.folded, group, subject, *earlier, *folded),
        GroupChange::SortSubjects { context } => {
            subjects.enabled = context.is_some();
            if context.is_some() && subjects.connection != *context {
                subjects.sorted.clear();
                subjects.connection.clone_from(context);
            }
        }
        GroupChange::Make { .. }
        | GroupChange::Rename { .. }
        | GroupChange::Remove { .. }
        | GroupChange::Title { .. } => {}
    }
}

fn fold(folds: &mut Vec<SubjectFold>, group: &str, subject: &str, earlier: bool, folded: bool) {
    let name = subject.to_lowercase();
    folds.retain(|at| {
        at.group != group || at.earlier != earlier || at.subject.to_lowercase() != name
    });
    if folded {
        folds.push(SubjectFold {
            group: group.to_owned(),
            subject: subject.to_owned(),
            earlier,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{launcher::agents::editor::Subject, made_up_host::Held};
    use serde_json::json;
    use std::sync::Mutex;
    use togle_session::AgentGroup;

    const ELSEWHERE: &str = "Agent groups changed in another window.";

    /// A host that keeps groups and takes only changes to their newest version.
    fn computer(version: u64) -> Held {
        let kept = Mutex::new(groups(version));
        Held::start(move |action| {
            let mut kept = kept.lock().unwrap();
            if let Action::ChangeAgentGroups { version, change } = action {
                if version != kept.version {
                    return Some(Reply::Error(ELSEWHERE.into()));
                }
                foresee(&mut kept, &change);
                if let GroupChange::Make { name } = change {
                    let key = format!("made:{}", kept.version);
                    kept.made.push(AgentGroup { key, name });
                }
            } else {
                assert!(matches!(action, Action::AgentGroups { .. }));
            }
            Some(Reply::AgentGroups(kept.clone()))
        })
    }

    fn groups(version: u64) -> AgentGroups {
        AgentGroups {
            version,
            ..AgentGroups::default()
        }
    }

    fn list(version: u64) -> AgentList {
        AgentList {
            groups: groups(version),
            known: true,
            ..AgentList::default()
        }
    }

    fn away(session: u64) -> GroupChange {
        GroupChange::Archive {
            session,
            archived: true,
        }
    }

    fn settle(list: &mut AgentList, client: &Client) {
        Held::until(|| {
            list.settle_changes(client);
            (!list.changing()).then_some(())
        });
    }

    #[test]
    fn rows_move_at_once_and_each_press_goes_out_once() {
        let host = computer(4);
        let (mut client, _window) = host.client();
        let mut list = list(4);
        list.save(&mut client, away(1));
        list.save(&mut client, away(2));
        assert!(list.changing() && list.is_archived(1) && list.is_archived(2));
        assert_eq!(list.version(), 4);
        // Something else brings the groups from before both of them.
        list.have(groups(4));
        assert!(list.is_archived(1) && list.is_archived(2));
        host.hold(false);
        settle(&mut list, &client);
        assert!(list.is_archived(1) && list.is_archived(2));
        assert_eq!((list.version(), list.problem()), (6, None));
        assert_eq!(host.asked(), ["ChangeAgentGroups"; 2]);
    }

    #[test]
    fn a_refusal_brings_every_row_back_with_one_note() {
        let host = computer(9);
        let (mut client, _window) = host.client();
        let mut list = list(4);
        list.save(&mut client, away(1));
        list.save(&mut client, away(2));
        host.hold(false);
        settle(&mut list, &client);
        assert!(!list.is_archived(1) && !list.is_archived(2));
        assert_eq!((list.version(), list.problem()), (9, Some(ELSEWHERE)));
        // The second one was about a list that never was.
        assert_eq!(host.asked(), ["ChangeAgentGroups", "AgentGroups"]);
        list.save(&mut client, away(1));
        settle(&mut list, &client);
        assert!(list.is_archived(1));
        assert_eq!(list.problem(), None);
    }

    #[test]
    fn a_change_without_an_answer_is_unconfirmed_and_never_goes_out_again() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let mut list = list(4);
        list.save(&mut client, away(1));
        assert!(list.is_archived(1));
        host.hold(false);
        settle(&mut list, &client);
        assert!(!list.is_archived(1));
        let note = "Could not confirm agent groups on this computer.";
        assert_eq!(list.problem(), Some(note));
        // The list is read again, because it can have counted.
        assert!(list.groups_read.is_some());
        assert_eq!(host.asked(), ["ChangeAgentGroups"]);
    }

    #[test]
    fn a_new_connection_says_that_the_last_change_is_unconfirmed() {
        let host = computer(4);
        let (mut client, _window) = host.client();
        let mut list = list(4);
        list.save(&mut client, away(1));
        list.reconnected();
        assert!(!list.changing() && !list.is_archived(1));
        assert_eq!(list.news(), Some((LOST, false)));
        host.hold(false);
    }

    #[test]
    fn the_dialog_rests_and_stays_open_after_a_refusal() {
        let host = computer(9);
        let (mut client, _window) = host.client();
        let mut list = list(4);
        let subject = Subject::New { takes: Some(1) };
        list.editor = Some(Editor::new(subject, "Release".into(), 4));
        let make = || GroupChange::Make {
            name: "Release".into(),
        };
        list.save_edit(&mut client, make());
        let editor = list.editor.as_ref().unwrap();
        assert!(editor.saves.is_some() && editor.error.is_none());
        host.hold(false);
        settle(&mut list, &client);
        let editor = list.editor.as_ref().unwrap();
        assert_eq!((editor.saves, editor.version), (None, 9));
        assert_eq!(editor.error.as_deref(), Some(ELSEWHERE));
        assert_eq!(list.problem(), None);
        // The next press counts, and the new group takes its session.
        list.save_edit(&mut client, make());
        settle(&mut list, &client);
        assert!(list.editor.is_none());
        assert_eq!(list.groups.placed[&1], "made:10");
        assert_eq!(list.version(), 11);
    }

    #[test]
    fn an_answer_leaves_a_dialog_alone_that_opened_later() {
        let host = computer(4);
        let (mut client, _window) = host.client();
        let mut list = list(4);
        let name = |session| Editor::new(Subject::Session(session), "Work".into(), 4);
        list.editor = Some(name(1));
        let change = GroupChange::Title {
            session: 1,
            name: "Work".into(),
        };
        list.save_edit(&mut client, change);
        // Someone closed the first one meanwhile.
        list.editor = Some(name(2));
        host.hold(false);
        settle(&mut list, &client);
        assert!(list.editor.is_some());
        assert_eq!(list.version(), 5);
    }

    #[test]
    fn a_drop_counts_only_for_the_groups_that_someone_saw() {
        let host = computer(5);
        let (mut client, _window) = host.client();
        let mut list = list(4);
        let row: Session = serde_json::from_value(json!({
            "id": 1, "pid": 412, "folder": "/work/app",
            "cli": {"id": "profile-1", "provider": "claude", "name": "Work"},
        }))
        .unwrap();
        let change = GroupChange::Place {
            session: 1,
            group: Some("made:3".into()),
        };
        let basis = Basis::Drag(Arc::new(groups(4)), vec![row]);
        list.send(&mut client, basis, change, None);
        assert_eq!(list.groups.placed[&1], "made:3");
        host.hold(false);
        settle(&mut list, &client);
        assert!(list.groups.placed.is_empty());
        assert_eq!((list.version(), list.problem()), (5, Some(MOVED)));
        assert_eq!(host.asked(), ["AgentGroups"]);
    }
}
