//! Leave room for the paired transport envelope even with maximum-length
//! multibyte task titles. Do not silently lose projects, tasks or workers.
use crate::geni::account::digest;
use anyhow::{Result, ensure};
use togle_session::checks::{CHANGED, CheckView, Page};

const TASKS: usize = 24;
const WORKERS: usize = 48;

pub(super) fn part(mut view: CheckView, page: Option<Page>) -> Result<CheckView> {
    let count = view
        .items
        .len()
        .div_ceil(TASKS)
        .max(view.workers.len().div_ceil(WORKERS));
    if count <= 1 {
        ensure!(page.is_none(), CHANGED);
        return Ok(view);
    }
    let stamp = digest((
        &view.at,
        &view.items,
        &view.workers,
        &view.folder,
        &view.queued,
        view.open,
        view.meeting,
        view.starting,
        view.reading_usage,
    ))?;
    let index = if let Some(page) = page {
        ensure!(
            page.index > 0 && page.stamp == stamp && usize::from(page.index) < count,
            CHANGED
        );
        page.index
    } else {
        0
    };
    let start = usize::from(index);
    view.items = view
        .items
        .into_iter()
        .skip(start * TASKS)
        .take(TASKS)
        .collect();
    view.workers = view
        .workers
        .into_iter()
        .skip(start * WORKERS)
        .take(WORKERS)
        .collect();
    if start + 1 < count {
        view.more = Some(Page {
            index: index + 1,
            stamp,
        });
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::checks::{Frequency, Item, ItemRef, Worker};

    #[test]
    fn the_last_task_and_profile_fit_without_mixing_changed_pages() -> Result<()> {
        let view = CheckView {
            at: "a".repeat(64),
            sender: None,
            frequency: Frequency::Hourly,
            next: None,
            note: String::new(),
            open: 160,
            queued: vec![],
            starting: false,
            reading_usage: false,
            meeting: false,
            folder: Some("project".into()),
            items: (0..160)
                .map(|task| Item {
                    at: ItemRef {
                        task,
                        stamp: "b".repeat(64),
                    },
                    text: "例".repeat(1000),
                })
                .collect(),
            workers: (0..75)
                .map(|n| Worker {
                    key: format!("{n:064}"),
                    name: "例".repeat(120),
                    remaining: Some(75),
                    automatic: true,
                })
                .collect(),
            more: None,
            automatic: None,
        };
        let mut cursor = None;
        let mut tasks = Vec::new();
        let mut profiles = Vec::new();
        loop {
            let page = part(view.clone(), cursor)?;
            assert!(serde_json::to_vec(&page)?.len() < 112 * 1024);
            tasks.extend(page.items.into_iter().map(|item| item.at.task));
            profiles.extend(page.workers.into_iter().map(|row| row.key));
            let Some(next) = page.more else { break };
            let mut changed = view.clone();
            changed.items[0].at.stamp = "changed".into();
            assert!(part(changed, Some(next.clone())).is_err());
            let mut changed = view.clone();
            changed.workers[58].remaining = Some(10);
            assert!(part(changed, Some(next.clone())).is_err());
            cursor = Some(next);
        }
        assert_eq!(tasks, (0..160).collect::<Vec<_>>());
        assert_eq!(
            profiles,
            view.workers
                .into_iter()
                .map(|row| row.key)
                .collect::<Vec<_>>()
        );
        Ok(())
    }
}
