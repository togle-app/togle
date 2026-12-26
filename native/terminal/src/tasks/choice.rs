//! Which task the page shows while the list hides the chosen one, or before
//! someone chooses.
use super::{TaskPanel, TaskTarget};
use eframe::egui::Id;

#[derive(Debug, Default)]
pub(super) struct StandIn {
    task: Option<TaskTarget>,
    filter: Option<Id>,
    /// The filter hides the chosen task.
    hidden: bool,
}

impl StandIn {
    /// The first one of the list takes the place of a hidden task, until that
    /// one is in the list again. A task that leaves a filter by itself, because
    /// its state changed, stays where someone reads it.
    fn settle(
        &mut self,
        chosen: Option<&TaskTarget>,
        list: &[TaskTarget],
        filter: Option<Id>,
        exists: impl Fn(&TaskTarget) -> bool,
    ) -> Option<TaskTarget> {
        let turned = std::mem::replace(&mut self.filter, filter) != filter;
        self.hidden |= turned;
        let stays =
            |task: &&TaskTarget, hidden: bool| list.contains(task) || !hidden && exists(task);
        let hidden = self.hidden;
        if let Some(task) = chosen.filter(|task| stays(task, hidden)) {
            self.hidden = false;
            self.task = None;
            return Some(task.clone());
        }
        self.hidden = true;
        let kept = self.task.take();
        self.task = match kept.filter(|task| stays(&task, turned)) {
            Some(task) => Some(task),
            None => list.first().cloned(),
        };
        self.task.clone()
    }
}

impl TaskPanel {
    /// The task whose page showed last.
    pub(super) fn shown(&self) -> Option<&TaskTarget> {
        let StandIn { task, hidden, .. } = &self.stand_in;
        if *hidden { task } else { &self.selected }.as_ref()
    }

    /// The task whose page shows. `list` has every task in its order.
    pub(super) fn current(&mut self, list: &[TaskTarget]) -> Option<TaskTarget> {
        let filter = self.scope().filter_id();
        let mut stand_in = std::mem::take(&mut self.stand_in);
        let exists = |task: &TaskTarget| self.exists(task);
        let task = stand_in.settle(self.selected.as_ref(), list, filter, exists);
        self.stand_in = stand_in;
        task
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(ids: &[u64]) -> Vec<TaskTarget> {
        ids.iter().map(|id| TaskTarget::Local(*id)).collect()
    }

    #[test]
    fn a_filter_shows_its_first_task_and_gives_the_chosen_one_back() {
        let (all, some) = (local(&[1, 2, 3]), local(&[3, 1]));
        let mut page = StandIn::default();
        let chosen = Some(&all[1]);
        let there = |_: &TaskTarget| true;
        let filter = Some(Id::new("notes"));
        assert_eq!(page.settle(chosen, &all, None, there), Some(all[1].clone()));
        assert_eq!(
            page.settle(chosen, &some, filter, there),
            Some(all[2].clone())
        );
        // Another order moves nobody away from what they read.
        let turned = local(&[1, 3]);
        assert_eq!(
            page.settle(chosen, &turned, filter, there),
            Some(all[2].clone())
        );
        assert_eq!(page.settle(chosen, &[], Some(Id::new("x")), there), None);
        assert_eq!(page.settle(chosen, &all, None, there), Some(all[1].clone()));
    }

    #[test]
    fn a_task_stays_open_when_its_state_takes_it_out_of_the_filter() {
        let all = local(&[1, 2]);
        let mut page = StandIn::default();
        let filter = Some(Id::new("working"));
        let there = |_: &TaskTarget| true;
        assert_eq!(
            page.settle(Some(&all[0]), &all, filter, there),
            Some(all[0].clone())
        );
        assert_eq!(
            page.settle(Some(&all[0]), &all[1..], filter, there),
            Some(all[0].clone())
        );
        // A removed one gives its place away.
        let gone = |task: &TaskTarget| *task == TaskTarget::Local(2);
        assert_eq!(
            page.settle(Some(&all[0]), &all[1..], filter, gone),
            Some(all[1].clone())
        );
    }

    #[test]
    fn a_page_that_nobody_chose_stays_while_the_order_changes() {
        let all = local(&[1, 2]);
        let mut page = StandIn::default();
        let there = |_: &TaskTarget| true;
        assert_eq!(page.settle(None, &[], None, there), None);
        assert_eq!(page.settle(None, &all, None, there), Some(all[0].clone()));
        let turned = local(&[2, 1]);
        assert_eq!(
            page.settle(None, &turned, None, there),
            Some(all[0].clone())
        );
    }
}
