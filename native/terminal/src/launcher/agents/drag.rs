//! Only an agent of this computer can be dragged into another group. The
//! gesture keeps the agent and the groups that someone saw at its start, so
//! nothing that changes meanwhile leads it somewhere else.
use super::plan::Group;
use eframe::egui::{Context, DragAndDrop};
use std::sync::Arc;
use std::time::{Duration, Instant};
use togle_session::{AgentGroups, GroupChange, Session};

/// A closed group opens under what someone holds over it.
const OPENS: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Source {
    id: u64,
    pid: u32,
    version: u64,
}

impl Source {
    fn place(
        self,
        groups: &AgentGroups,
        session: &Session,
        target: &str,
        subject: Option<(&str, bool)>,
    ) -> Option<GroupChange> {
        if self.version != groups.version
            || self.id != session.id
            || self.pid != session.pid
            || !session.agent_item()
            || groups.archived.contains(&self.id)
            || target == "scheduled"
        {
            return None;
        }
        if let Some((name, earlier)) = subject {
            if groups.group(session) == target && groups.subject(session) == Some(name) {
                return None;
            }
            return Some(GroupChange::PlaceInSubject {
                session: self.id,
                group: target.to_owned(),
                subject: name.to_owned(),
                earlier,
            });
        }
        let group = (AgentGroups::home(session) != target
            || groups.automatic_subject(self.id).is_some())
        .then(|| target.to_owned());
        if groups.placed.get(&self.id) == group.as_ref()
            && !groups.subjects.placed.contains_key(&self.id)
        {
            return None;
        }
        Some(GroupChange::Place {
            session: self.id,
            group,
        })
    }
}

/// The global revision also advances for a completed sort on another
/// project. Only permit that change. Keep manual edits, the source group
/// and the destination subject protected by the original revision.
pub(super) fn compatible(
    before: &AgentGroups,
    after: &AgentGroups,
    rows: &[Session],
    change: &GroupChange,
) -> bool {
    if before.version == after.version {
        return true;
    }
    let (session, target) = match change {
        GroupChange::Place { session, group } => (*session, group.as_deref()),
        GroupChange::PlaceInSubject { session, group, .. } => (*session, Some(group.as_str())),
        _ => return false,
    };
    let Some(source) = rows
        .iter()
        .find(|row| row.id == session && row.agent_item())
    else {
        return false;
    };
    let origin = before.group(source);
    let destination = target
        .map(str::to_owned)
        .unwrap_or_else(|| AgentGroups::home(source));
    if after.version < before.version || before.subjects.sorted == after.subjects.sorted {
        return false;
    }
    // Compare the entire remaining structure, including any future fields.
    let mut expected = before.clone();
    expected.version = after.version;
    expected.subjects.sorted.clone_from(&after.subjects.sorted);
    &expected == after
        && rows.iter().filter(|row| row.agent_item()).all(|row| {
            if before.subjects.sorted.get(&row.id) == after.subjects.sorted.get(&row.id) {
                return true;
            }
            let group = before.group(row);
            group != origin && group != destination
        })
}

#[derive(Default)]
pub(super) struct Drag {
    source: Option<Source>,
    observed: Option<Arc<AgentGroups>>,
    /// The row of the group below, and since when.
    over: Option<(String, Instant)>,
}

impl Drag {
    /// The groups that someone saw when they took hold of an agent. They stay
    /// under the pointer while the host goes on sorting others.
    pub fn begin_frame(&mut self, ctx: &Context) -> Option<Arc<AgentGroups>> {
        if !DragAndDrop::has_payload_of_type::<Source>(ctx) {
            *self = Self::default();
        }
        self.observed.clone()
    }

    pub fn take(&mut self, ctx: &Context, session: &Session, groups: &AgentGroups) {
        let source = Source {
            id: session.id,
            pid: session.pid,
            version: groups.version,
        };
        self.observed = Some(Arc::new(groups.clone()));
        self.source = Some(source);
        self.over = None;
        DragAndDrop::set_payload(ctx, source);
    }

    /// The agent that someone holds.
    pub fn held(&self) -> Option<u64> {
        self.source.map(|source| source.id)
    }

    /// The groups as they were when someone took hold of it.
    pub fn observed(&self) -> Option<Arc<AgentGroups>> {
        self.observed.clone()
    }

    /// The row of the group that would take it.
    pub fn aimed(&self) -> Option<&str> {
        self.over.as_ref().map(|(key, _)| key.as_str())
    }

    /// The same, after it stayed there long enough to open.
    pub fn entered(&self) -> Option<&str> {
        let over = self.over.as_ref();
        over.filter(|(_, since)| since.elapsed() >= OPENS)
            .map(|(key, _)| key.as_str())
    }

    /// Someone holds the agent over the row of this group. Returns what
    /// happens when they let go of it there.
    pub fn over(
        &mut self,
        ctx: &Context,
        below: Option<(&str, &Group)>,
        rows: &[Session],
        groups: &AgentGroups,
    ) -> Option<GroupChange> {
        let change = below.and_then(|(_, group)| {
            let source = self.source?;
            let row = rows.iter().find(|row| row.id == source.id)?;
            let subject = group.subject.as_deref().map(|name| (name, group.earlier));
            let here = group.device.is_none();
            here.then(|| source.place(groups, row, &group.key, subject))?
        });
        let Some(((key, _), change)) = below.zip(change) else {
            self.over = None;
            return None;
        };
        if self.aimed() != Some(key) {
            self.over = Some((key.to_owned(), Instant::now()));
            ctx.request_repaint_after(OPENS);
        }
        Some(change)
    }

    /// Someone let go of it.
    pub fn end(&mut self, ctx: &Context) {
        DragAndDrop::clear_payload(ctx);
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_background_sorting_outside_both_projects_can_advance_a_drop() {
        let rows = ["Source","Target","Other"].into_iter().enumerate().map(|(id,folder)|serde_json::from_value::<Session>(serde_json::json!({
            "id":id+1,"pid":id+20,"folder":folder,"cli":{"provider":"claude","id":"a","name":"Agent"}
        })).unwrap()).collect::<Vec<_>>();
        let mut original = AgentGroups::default();
        original.subjects.enabled = true;
        let change = GroupChange::PlaceInSubject {
            session: 1,
            group: AgentGroups::home(&rows[1]),
            subject: "Billing".into(),
            earlier: false,
        };
        let mut latest = original.clone();
        latest.version = 1;
        assert!(!compatible(&original, &latest, &rows, &change));
        let sorted = togle_session::SortedTask {
            subject: Some("Extra".into()),
            revision: 1,
            joined: 2,
        };
        latest.subjects.sorted.insert(3, sorted.clone());
        assert!(compatible(&original, &latest, &rows, &change));
        assert!(!compatible(&latest, &original, &rows, &change));
        for id in [1, 2] {
            let mut changed = latest.clone();
            changed.subjects.sorted.insert(id, sorted.clone());
            assert!(!compatible(&original, &changed, &rows, &change));
        }
        let mut changed = latest.clone();
        changed.archived.insert(1);
        assert!(!compatible(&original, &changed, &rows, &change));
        latest.titles.insert(3, "Hand edit".into());
        assert!(!compatible(&original, &latest, &rows, &change));
    }

    #[test]
    fn a_drop_can_be_undone_but_never_retargets_a_replaced_agent_or_child() {
        let mut row: Session = serde_json::from_value(serde_json::json!({
            "id":11,"pid":52,"folder":"Example","cli":{"id":"one","name":"Test","provider":"claude"}
        }))
        .unwrap();
        let mut groups = AgentGroups::default();
        let source = Source {
            id: row.id,
            pid: row.pid,
            version: groups.version,
        };
        let home = AgentGroups::home(&row);
        assert!(source.place(&groups, &row, "scheduled", None).is_none());
        assert!(source.place(&groups, &row, &home, None).is_none());
        assert!(
            matches!(source.place(&groups,&row,"made:1",None),Some(GroupChange::Place{session:11,group:Some(key)}) if key=="made:1")
        );
        groups.placed.insert(row.id, "made:1".into());
        assert!(matches!(
            source.place(&groups, &row, &home, None),
            Some(GroupChange::Place {
                session: 11,
                group: None
            })
        ));
        groups.version += 1;
        assert!(source.place(&groups, &row, &home, None).is_none());
        groups.version -= 1;
        groups.archived.insert(row.id);
        assert!(source.place(&groups, &row, &home, None).is_none());
        groups.archived.clear();
        row.pid += 1;
        assert!(source.place(&groups, &row, &home, None).is_none());
        row.pid -= 1;
        row.parent = Some(42);
        assert!(source.place(&groups, &row, &home, None).is_none());
    }
}
