//! The place of the chosen task in the visible list. The bar over its page
//! leads to its neighbors.
use super::TaskTarget;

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
        Some(Self {
            position: index + 1,
            count: ids.len(),
            previous: index.checked_sub(1).map(|previous| ids[previous].clone()),
            next: ids.get(index + 1).cloned(),
        })
    }

    pub(super) fn shown(&self) -> (usize, usize) {
        (self.position, self.count)
    }
}
