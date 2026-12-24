//! Grouping and search are pure. Moving a row never changes its launch directory.
use crate::agent_group::places::{Places, WORKING};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::PathBuf;
use togle_native_terminal::ui::{SessionFilter, SessionNames, SessionStatus};
use togle_session::{AgentGroups, Session, project_folder};

pub(super) struct Card<'a> {
    pub key: String,
    pub name: String,
    pub folder: Option<PathBuf>,
    pub recent: Vec<&'a Session>,
    pub earlier: Vec<&'a Session>,
}

pub(super) struct Directory<'a> {
    pub cards: Vec<Card<'a>>,
    pub archived: Vec<&'a Session>,
    pub matches: Vec<&'a Session>,
    pub counts: [usize; 4],
    pub filtering: bool,
    pub names: &'a SessionNames,
}

fn newest(a: &&Session, b: &&Session) -> std::cmp::Ordering {
    (b.updated_at, b.id).cmp(&(a.updated_at, a.id))
}

/// Agents that work follow each other by name. In the other parts the last
/// one that came is first.
fn order(rows: &mut [&Session], groups: &AgentGroups, places: &Places<u64>) {
    rows.sort_by_cached_key(|row| {
        let (part, at) = places.of(&row.id);
        let name = (part == WORKING).then(|| groups.title(row).to_lowercase());
        (part, name, at, row.id)
    })
}

impl<'a> Directory<'a> {
    pub fn build(
        rows: &'a [Session],
        groups: &AgentGroups,
        names: &'a SessionNames,
        places: &Places<u64>,
        filter: SessionFilter,
        search: &str,
        now: u64,
    ) -> Self {
        let search = search.trim().to_lowercase();
        let filtering = filter != SessionFilter::All || !search.is_empty();
        let mut result = Self {
            cards: Vec::new(),
            archived: Vec::new(),
            matches: Vec::new(),
            counts: [0; 4],
            filtering,
            names,
        };
        let mut automatic = BTreeMap::new();
        for session in rows.iter().filter(|row| row.agent_item()) {
            if groups.archived.contains(&session.id) {
                result.archived.push(session);
                continue;
            }
            let home = AgentGroups::home(session);
            let key = groups.group(session);
            if key == home && key.starts_with("project:") {
                let path = project_folder(&session.folder.to_string_lossy()).to_owned();
                automatic.insert(key, Some(PathBuf::from(path)));
            } else if !key.starts_with("made:") {
                automatic.entry(key).or_insert(None);
            }
        }
        for custom in &groups.made {
            result.cards.push(Card {
                key: custom.key.clone(),
                name: custom.name.clone(),
                folder: None,
                recent: Vec::new(),
                earlier: Vec::new(),
            });
        }
        let start = result.cards.len();
        for (key, real_folder) in automatic {
            let folder = real_folder.or_else(|| key.strip_prefix("project:").map(PathBuf::from));
            let name = crate::agent_group::name(groups, &key, folder.as_deref());
            result.cards.push(Card {
                key,
                name,
                folder,
                recent: Vec::new(),
                earlier: Vec::new(),
            });
        }
        result.cards[start..]
            .sort_by_cached_key(|card| (card.key != "everyday", card.name.to_lowercase()));
        let index: BTreeMap<_, _> = result
            .cards
            .iter()
            .enumerate()
            .map(|(i, group)| (group.key.clone(), i))
            .collect();
        for row in rows
            .iter()
            .filter(|row| row.agent_item() && !groups.archived.contains(&row.id))
        {
            let state = SessionStatus::from_local(row);
            let key = groups.group(row);
            let Some(&index) = index.get(&key) else {
                continue;
            };
            let card = &mut result.cards[index];
            let searchable = || {
                let mut text = format!(
                    "{} {} {} {}",
                    result.names.session(row),
                    card.name,
                    row.folder.display(),
                    state.heading()
                );
                if let Some(profile) = &row.cli {
                    text.push_str(&format!(" {} {}", profile.provider.label(), profile.name));
                } else if let Some(profile) = &row.codex_profile {
                    text.push_str(&format!(" Codex {profile}"));
                } else if let Some(program) = &row.program {
                    text.push(' ');
                    text.push_str(&program.name);
                }
                if let Some(heading) = groups.subject(row) {
                    text.push(' ');
                    text.push_str(heading);
                }
                text.to_lowercase().contains(&search)
            };
            if search.is_empty() || searchable() {
                SessionFilter::count(&mut result.counts, state, row.updated_at, now);
                if filtering && filter.matches(state, row.updated_at, now) {
                    result.matches.push(row);
                }
            }
            if matches!(
                state,
                SessionStatus::Waiting
                    | SessionStatus::Working
                    | SessionStatus::Ready
                    | SessionStatus::Failed
            ) || row.new_turn.is_some()
                || (row.updated_at == 0 && !row.ended)
                || SessionFilter::Recent.matches(state, row.updated_at, now)
            {
                card.recent.push(row);
            } else {
                card.earlier.push(row);
            }
        }
        for card in &mut result.cards {
            order(&mut card.recent, groups, places);
            order(&mut card.earlier, groups, places);
        }
        result.archived.sort_by(newest);
        let newest = |row: &&Session| (places.of(&row.id).1, Reverse(row.id));
        result.matches.sort_by_key(newest);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::agents::standing;
    use serde_json::json;
    use togle_session::AgentGroup;

    fn places(rows: &[Session]) -> Places<u64> {
        let mut places = Places::default();
        places.follow(rows.iter().map(standing), false);
        places
    }

    fn session(id: u64, folder: &str) -> Session {
        serde_json::from_value(json!({
            "id":id,"pid":302, "folder":folder,
            "cli":{"id":"profile-1","name":"Work","provider":"claude"}
        }))
        .unwrap()
    }

    #[test]
    fn cards_use_the_project_folder_but_never_include_splits_or_jobs() {
        let mut rows = [
            session(1, "/work/project"),
            session(2, "/work/project/.claude/worktrees/demo/nested"),
            session(3, "/work/other"),
            session(4, "/work/background"),
            session(5, "/work/project"),
            session(6, "/work/standalone"),
            session(7, "/work/sign-in"),
        ];
        rows[3].background_job = Some(9);
        rows[4].parent = Some(1);
        rows[5].cli = None;
        rows[6].sign_in = true;
        rows[1].ended = true;
        let groups = AgentGroups::default();
        let names = SessionNames::local(&rows, &groups);
        let dir = Directory::build(
            &rows,
            &groups,
            &names,
            &places(&rows),
            SessionFilter::All,
            "",
            86_400_010,
        );
        assert_eq!(dir.cards.len(), 2);
        assert_eq!(dir.cards[1].name, "project");
        assert_eq!(dir.cards[1].recent[0].id, 1);
        assert_eq!(dir.cards[1].earlier[0].id, 2);
        assert_eq!(dir.counts, [3, 0, 0, 0]);
    }

    #[test]
    fn active_work_is_stable_and_an_old_unread_result_stays_ahead_of_recent_idle_items() {
        let mut rows = [1, 2, 3, 4, 5, 6].map(|id| session(id, "/work/project"));
        for row in &mut rows {
            row.updated_at = row.id;
        }
        rows[1].working = true;
        rows[2].working = true;
        rows[3].new_turn = Some(4);
        rows[4].waiting = 1;
        rows[5].updated_at = 150_000_000;
        let mut groups = AgentGroups::default();
        groups.titles.insert(2, "Alpha".into());
        groups.titles.insert(3, "Beta".into());
        let names = SessionNames::local(&rows, &groups);
        let dir = Directory::build(
            &rows,
            &groups,
            &names,
            &places(&rows),
            SessionFilter::All,
            "",
            151_000_000,
        );
        assert_eq!(
            dir.cards[0].recent.iter().map(|r| r.id).collect::<Vec<_>>(),
            [5, 2, 3, 4, 6]
        );
        assert_eq!(dir.cards[0].earlier[0].id, 1);
    }

    #[test]
    fn filtering_by_number_finds_the_same_master_and_leaves_its_title_unchanged() {
        let rows = [session(8, "/app"), session(19, "/app")];
        let groups = AgentGroups::default();
        let names = SessionNames::local(&rows, &groups);
        let directory = Directory::build(
            &rows,
            &groups,
            &names,
            &places(&rows),
            SessionFilter::All,
            "#19",
            300,
        );
        assert_eq!(directory.matches.len(), 1);
        assert_eq!(directory.matches[0].id, 19);
        assert!(!groups.title(&rows[1]).contains('#'));
    }

    #[test]
    fn filter_by_agent_name_or_custom_group_excludes_archived_items() {
        let mut rows = [session(1, "/app"), session(2, "/dev"), session(3, "/misc")];
        rows[1].waiting = 1;
        let mut groups = AgentGroups::default();
        groups.made.push(AgentGroup {
            key: "made:5".into(),
            name: "Follow ups".into(),
        });
        groups.placed.insert(2, "made:5".into());
        groups.archived.insert(3);
        let names = SessionNames::local(&rows, &groups);
        let dir = Directory::build(
            &rows,
            &groups,
            &names,
            &places(&rows),
            SessionFilter::Waiting,
            "claude",
            300,
        );
        assert_eq!(dir.matches.len(), 1);
        assert_eq!(dir.matches[0].id, 2);
        assert_eq!(dir.counts, [2, 1, 0, 0]);
        assert_eq!(dir.archived[0].id, 3);
        let names = SessionNames::local(&rows, &groups);
        let dir = Directory::build(
            &rows,
            &groups,
            &names,
            &places(&rows),
            SessionFilter::All,
            "follow",
            300,
        );
        assert_eq!(dir.matches.len(), 1);
        assert_eq!(dir.cards[0].name, "Follow ups");
    }
}
