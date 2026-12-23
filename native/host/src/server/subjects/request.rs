//! Choose a stable set of tasks for a single project. Nothing here requests a
//! terminal snapshot or writes to an agent. Text is only held for the request.
use crate::geni::subjects::public_line;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use togle_session::{AgentGroups, Session, project_folder};

pub(super) const LIMIT: usize = 2000;
const MOST_SENT: usize = 80;

pub(super) struct Task {
    pub id: u64,
    pub revision: u64,
    pub place: String,
    pub name: String,
    pub asked: Option<String>,
    pub previous: Option<String>,
    pub joined: Option<u64>,
    pub waiting: bool,
}

pub(super) type Projects = BTreeMap<String, Vec<Task>>;

pub(super) fn projects(
    groups: &AgentGroups,
    sessions: &[Session],
    opening: impl Fn(u64) -> Option<String>,
) -> Projects {
    let mut projects = Projects::new();
    let mut eligible = sessions
        .iter()
        .filter(|row| {
            // Titles of sessions from outside Togle stay on this computer.
            row.agent_item()
                && row.outside.is_none()
                && !groups.archived.contains(&row.id)
                && !groups.placed.contains_key(&row.id)
        })
        .collect::<Vec<_>>();
    eligible.sort_unstable_by_key(|row| std::cmp::Reverse(row.id));
    for row in eligible.into_iter().take(LIMIT).rev() {
        let home = AgentGroups::home(row);
        let place = if home == "everyday" {
            "Everyday".into()
        } else {
            let folder = row.folder.to_string_lossy();
            let Some(name) = project_folder(&folder)
                .rsplit(['/', '\\'])
                .find(|s| !s.is_empty())
                .and_then(|s| public_line(s, 80))
            else {
                continue;
            };
            format!("project {name}")
        };
        let name = groups.titles.get(&row.id).or_else(|| {
            row.label.as_ref().filter(|label| {
                row.cli
                    .as_ref()
                    .is_none_or(|profile| **label != profile.label())
                    && row.codex_profile.is_none()
            })
        });
        // Never substitute an account name for a missing task title.
        let asked = opening(row.id).and_then(|line| public_line(&line, 300));
        let name = match name {
            Some(value) => match public_line(value, 120) {
                Some(s) => s,
                None => continue,
            },
            None if asked.is_some() => "Untitled".into(),
            None => continue,
        };
        let asked = asked.filter(|value| !name.to_lowercase().starts_with(&value.to_lowercase()));
        let mut hash = Sha256::new();
        for part in [&home, &name, asked.as_deref().unwrap_or_default()] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        let revision = u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap());
        let kept = groups.subjects.sorted.get(&row.id);
        projects.entry(home).or_default().push(Task {
            id: row.id,
            revision,
            place,
            name,
            asked,
            previous: kept.and_then(|v| v.subject.clone()),
            joined: kept.map(|v| v.joined),
            waiting: kept.is_none_or(|v| v.subject.is_none() && revision != v.revision),
        });
    }
    projects
}

pub(super) struct Selection {
    pub prompt: String,
    pub selected: Vec<(u64, u64)>,
}

pub(super) fn select(rows: &[Task]) -> Option<Selection> {
    let mut order = rows.iter().filter(|row| row.waiting).collect::<Vec<_>>();
    if order.is_empty() || rows.len() < 2 {
        return None;
    }
    let mut sorted = rows.iter().filter(|row| !row.waiting).collect::<Vec<_>>();
    sorted.sort_by_key(|row| std::cmp::Reverse((row.joined, row.id)));
    order.extend(sorted);
    let place = &order[0].place;
    let mut tasks: Vec<Value> = Vec::new();
    let mut selected = Vec::new();
    let mut budget = 7900usize.saturating_sub(place.len());
    for row in order.into_iter().take(MOST_SENT) {
        let mut task = json!({"id":format!("t{}",tasks.len()+1),"name":row.name});
        if let Some(asked) = &row.asked {
            task["asked"] = json!(asked);
        }
        if let Some(previous) = &row.previous {
            task["now"] = json!(previous);
        }
        let bytes = task.to_string().len() + 1;
        if bytes > budget {
            break;
        }
        budget -= bytes;
        selected.push((row.id, row.revision));
        tasks.push(task);
    }
    let prompt = json!({"place":place,"tasks":tasks}).to_string();
    (selected.len() >= 2 && prompt.len() <= 8000).then_some(Selection { prompt, selected })
}
