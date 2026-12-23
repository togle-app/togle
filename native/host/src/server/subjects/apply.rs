use super::{Task, request::LIMIT};
use crate::geni::subjects::settle;
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use togle_session::{AgentGroups, Session, SortedTask};

pub(super) fn labels(
    groups: &mut AgentGroups,
    sessions: &[Session],
    group: &str,
    subset: &[&Task],
    choices: Vec<Option<String>>,
) -> Result<()> {
    ensure!(subset.len() == choices.len(), "The set of tasks changed.");
    let before = subset
        .iter()
        .map(|t| t.previous.clone())
        .collect::<Vec<_>>();
    let decided = settle(&before, choices);
    let mut renamed = BTreeMap::new();
    for (old, new) in before.iter().zip(&decided) {
        if let (Some(old), Some(new)) = (old, new)
            && old != new
        {
            renamed.insert(old.to_lowercase(), new.clone());
        }
    }
    let sorted = &mut groups.subjects.sorted;
    let joined = sorted
        .values()
        .map(|v| v.joined)
        .max()
        .unwrap_or_default()
        .saturating_add(1);
    // Update absent members of this batch at most once even when headings
    // merge. A task the person placed manually follows the visible heading.
    let rename = |value: &mut String| {
        if let Some(new) = renamed.get(&value.to_lowercase()) {
            value.clone_from(new);
        }
    };
    if !renamed.is_empty() {
        for row in sessions
            .iter()
            .filter(|row| row.agent_item() && AgentGroups::home(row) == group)
        {
            if let Some(old) = sorted.get_mut(&row.id).and_then(|v| v.subject.as_mut()) {
                rename(old);
            }
        }
        for (id, value) in &mut groups.subjects.placed {
            if groups.placed.get(id).is_some_and(|g| g == group) {
                rename(value);
            }
        }
        let mut unique = BTreeSet::new();
        groups.subjects.folded.retain_mut(|fold| {
            if fold.group != group {
                return true;
            }
            rename(&mut fold.subject);
            unique.insert((fold.subject.to_lowercase(), fold.earlier))
        });
    }
    for (row, subject) in subset.iter().zip(decided) {
        sorted.insert(
            row.id,
            SortedTask {
                subject,
                revision: row.revision,
                joined: row.joined.unwrap_or(joined),
            },
        );
    }
    if sorted.len() > LIMIT {
        let mut expired = sorted
            .iter()
            .map(|(&id, task)| (task.joined, id))
            .collect::<Vec<_>>();
        expired.sort_unstable();
        for (_, id) in expired.into_iter().take(sorted.len() - LIMIT) {
            sorted.remove(&id);
        }
    }
    Ok(())
}
