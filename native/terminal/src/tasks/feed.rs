//! Tasks, the review pager and the filtered view share one display order.
use super::{SharedTask, TaskRows, TaskStamp, TaskStatus, TaskTarget, task_order, task_time};
use eframe::egui;
use std::{borrow::Cow, cmp::Reverse, collections::BTreeMap};
use togle_native_terminal::ui::{
    Density, TaskOwner, TaskRow,
    motion::{Curve, Pace, glide},
    task_age,
};

pub(super) struct FeedRow<'a> {
    pub key: TaskTarget,
    title: &'a str,
    detail: Option<&'a str>,
    unavailable: bool,
    sessions: &'a [u64],
    status: TaskStatus,
    updated: u64,
    order: u64,
    owner: TaskOwner<'a>,
}

/// The coordinates are relative to the scroll content. Scrolling, filtering
/// or opening another group shouldn't animate a task to an unrelated place.
pub(super) struct Layout {
    pub id: egui::Id,
    pub top: f32,
    pub devices: bool,
    pub now: u64,
}

impl FeedRow<'_> {
    fn caption<'a>(
        &'a self,
        selected: bool,
        progress: Option<(u64, &'a str)>,
        devices: bool,
    ) -> Option<Cow<'a, str>> {
        let detail = match self.status {
            // The ring and its word already say that it works.
            TaskStatus::Working if !self.owner.paired() => progress
                .filter(|(session, _)| selected && self.sessions.contains(session))
                .and_then(|(_, text)| text.trim().lines().next()),
            TaskStatus::Open if self.unavailable => Some("Session unavailable"),
            _ => self.detail,
        };
        let detail = detail.filter(|text| !self.status.repeats(text));
        if devices {
            let name = self.owner.name();
            return Some(match detail.filter(|text| !text.is_empty()) {
                Some(detail) if !self.owner.paired() => Cow::Owned(format!("{detail}  ·  {name}")),
                Some(detail) => Cow::Owned(format!("{name}  ·  {detail}")),
                None => Cow::Borrowed(name),
            });
        }
        detail.map(Cow::Borrowed)
    }

    pub fn show(
        &self,
        ui: &mut egui::Ui,
        layout: &Layout,
        selected: bool,
        progress: Option<(u64, &str)>,
    ) -> bool {
        let slot = ui.available_rect_before_wrap();
        let y = slot.top() - layout.top;
        let id = layout.id.with(&self.key);
        let animated = glide(ui.ctx(), id, y, y, Pace(0.240, Curve::Passing));
        let offset = egui::vec2(0., animated - y);
        // Move the hit area with the paint. Reserve the final slot so that
        // adjacent rows move independently, even when titles wrap.
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .id(ui.id().with(&self.key))
                .max_rect(slot.translate(offset)),
        );
        let age = task_age(self.updated, layout.now);
        let detail = self.caption(selected, progress, layout.devices);
        let action = TaskRow {
            title: self.title,
            detail: detail.as_deref(),
            status: self.status,
            age: age.as_deref(),
            selected,
            owner: None,
            controls: Default::default(),
        }
        .show(&mut row, Density::Desktop);
        ui.advance_cursor_after_rect(row.min_rect().translate(-offset));
        action.is_some()
    }
}

/// Keep exact device identities, even for two tasks with the same number.
/// The stable sort preserves each source's tie-breaks for simultaneous changes.
pub(super) fn combined<'a>(
    local: TaskRows<'a>,
    shared: Vec<&'a SharedTask>,
    stamps: &BTreeMap<u64, TaskStamp>,
    sessions: &[togle_session::Session],
) -> Vec<FeedRow<'a>> {
    let local = local.into_iter().map(|(task, status)| FeedRow {
        key: TaskTarget::Local(task.id),
        title: &task.title,
        detail: super::visible_notes(task).lines().next(),
        unavailable: status == TaskStatus::Open
            && !task.sessions.is_empty()
            && !sessions
                .iter()
                .any(|row| task.sessions.contains(&row.id) && super::active_agent(row)),
        sessions: &task.sessions,
        status,
        updated: task_time(task, stamps.get(&task.id)),
        order: task_order(task, stamps.get(&task.id)),
        owner: TaskOwner::ThisComputer,
    });
    let shared = shared.into_iter().map(|task| FeedRow {
        key: task.key(),
        title: &task.title,
        detail: task.activity.project.as_deref(),
        unavailable: false,
        sessions: &[],
        status: task.activity.status,
        updated: task.activity.updated_at,
        order: task.activity.moved_at,
        owner: task.owner(),
    });
    let mut all: Vec<_> = local.chain(shared).collect();
    all.sort_by_key(|row| Reverse(row.order));
    all
}

#[cfg(test)]
mod tests;
