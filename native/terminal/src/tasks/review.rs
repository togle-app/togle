//! The place of the chosen task in the visible list. The bar over its page
//! leads to its neighbors.
use super::TaskTarget;
use togle_native_terminal::ui::{TaskPager, ToolbarEvent};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pager {
    pub position: usize,
    pub count: usize,
    pub previous: Option<TaskTarget>,
    pub next: Option<TaskTarget>,
}

impl Pager {
    pub(super) fn locate(ids: &[TaskTarget], selected: &TaskTarget) -> Option<Self> {
        let index = ids.iter().position(|id| id == selected)?;
        (ids.len() > 1).then(|| Self {
            position: index + 1,
            count: ids.len(),
            previous: index.checked_sub(1).map(|previous| ids[previous].clone()),
            next: ids.get(index + 1).cloned(),
        })
    }

    pub(super) fn shown(&self) -> TaskPager {
        TaskPager {
            position: self.position,
            count: self.count,
        }
    }

    /// The task that an arrow of the bar leads to.
    pub(super) fn target(self, event: ToolbarEvent) -> Option<TaskTarget> {
        match event {
            ToolbarEvent::Previous => self.previous,
            ToolbarEvent::Next => self.next,
            _ => None,
        }
    }
}
