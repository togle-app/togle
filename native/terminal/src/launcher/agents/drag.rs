//! Only a local master can be dragged. Carry identity and the observed
//! group revision through the gesture so a refresh cannot retarget a drop.
use super::model::Directory;
use eframe::egui::{self, DragAndDrop, Id, PointerButton, Response, Ui};
use std::sync::Arc;
use std::time::{Duration, Instant};
use togle_native_terminal::theme::palette;
use togle_session::{AgentGroups, GroupChange, Session};

const OPEN_DELAY: Duration = Duration::from_millis(500);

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
    over: Option<(Id, Instant)>,
    on_subject: bool,
}

impl Drag {
    pub fn begin_frame(&mut self, ctx: &egui::Context) -> Option<Arc<AgentGroups>> {
        self.on_subject = false;
        if !DragAndDrop::has_payload_of_type::<Source>(ctx) {
            *self = Self::default();
        }
        self.observed.clone()
    }

    pub fn row(&mut self, button: &Response, session: &Session, groups: &AgentGroups) {
        let button = button.interact(egui::Sense::drag());
        if button.drag_started_by(PointerButton::Primary) {
            let source = Source {
                id: session.id,
                pid: session.pid,
                version: groups.version,
            };
            self.observed = Some(Arc::new(groups.clone()));
            self.source = Some(source);
            self.over = None;
            button.dnd_set_drag_payload(source);
        }
        if button.dragged_by(PointerButton::Primary) {
            button.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }

    pub fn preview(&self, id: Id) -> bool {
        self.over
            .is_some_and(|(target, since)| id == target && since.elapsed() >= OPEN_DELAY)
    }

    pub fn target(
        &mut self,
        ui: &Ui,
        card: &Response,
        group: &str,
        subject: Option<(&str, bool)>,
        directory: &Directory<'_>,
        groups: &AgentGroups,
    ) -> Option<GroupChange> {
        // The inner heading takes precedence over its project card, even
        // for a no-op drop back into the same heading.
        if subject.is_none() && self.on_subject {
            return None;
        }
        let Some(source) = card.dnd_hover_payload::<Source>() else {
            if self.over.is_some_and(|(id, _)| id == ui.id()) {
                self.over = None;
            }
            return None;
        };
        if self.source != Some(*source) || group == "scheduled" || source.version != groups.version
        {
            return None;
        }
        let row = directory
            .cards
            .iter()
            .flat_map(|entry| entry.recent.iter().chain(&entry.earlier))
            .find(|row| row.id == source.id)?;
        self.on_subject = subject.is_some();
        let change = source.place(groups, row, group, subject)?;
        let p = palette(ui.visuals());
        ui.painter().rect_stroke(
            card.rect,
            12,
            egui::Stroke::new(2.0_f32, p.accent),
            egui::StrokeKind::Inside,
        );
        let id = ui.id();
        if self.over.is_none_or(|(current, _)| current != id) {
            self.over = Some((id, Instant::now()));
            ui.ctx().request_repaint_after(OPEN_DELAY);
        }
        if !ui.input(|input| input.pointer.primary_released())
            || card.dnd_release_payload::<Source>().is_none()
        {
            return None;
        }
        *self = Self::default();
        Some(change)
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
