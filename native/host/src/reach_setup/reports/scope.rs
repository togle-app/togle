//! Which sessions a paired device sees, in which order, and what it reads
//! about each of them.
use super::super::{broker::shares, now, terminal::retained_master};
use crate::server::SessionState;
#[cfg(test)]
use std::path::Path;
use std::{cmp::Reverse, collections::BTreeMap};
use togle_session::{Session, SessionPage, SessionWindow};

/// How long a conversation from outside Togle stays in the report after its
/// agent last wrote to it.
const RECENT: u64 = 7 * 24 * 60 * 60 * 1000;
const RECENT_ROWS: usize = 60;
const OLDER_ROWS: usize = 24;

pub(crate) fn in_scope(session: &Session, root: &crate::reach_setup::SharedFolder) -> bool {
    !session.sign_in
        && session.imported.is_none()
        && session.parent.is_none()
        && session.background_job.is_none()
        && shares(root, &session.folder)
}

/// Match the order and limit used in the most recent shared report.
pub(crate) fn scope_sessions(
    rows: &mut Vec<Session>,
    root: &crate::reach_setup::SharedFolder,
    terminals: Option<&BTreeMap<u64, SessionState>>,
) {
    page(rows, root, terminals, None);
}

pub(super) struct Visible {
    /// Group controls cover exactly the same rows as a normal report.
    pub recent: usize,
    pub extra: Vec<usize>,
    pub history: Option<SessionPage>,
}

/// Rebuild each page from the current grant. Neither the page number nor
/// the focused session is an authorization to see an unshared project.
pub(super) fn page(
    rows: &mut Vec<Session>,
    root: &crate::reach_setup::SharedFolder,
    terminals: Option<&BTreeMap<u64, SessionState>>,
    window: Option<SessionWindow>,
) -> Visible {
    let now = now().unwrap_or_default();
    let recent = |session: &Session| {
        session.outside.is_none()
            || busy(session)
            || now.saturating_sub(session.updated_at) < RECENT
    };
    let requested = window.unwrap_or_default();
    let mut earlier = false;
    rows.retain(|session| {
        if recent(session) {
            return in_scope(session, root);
        }
        // While showing only recent sessions, stop checking old folders
        // after finding one eligible row. Older clients need no extra work.
        let include = requested.page != 0 || requested.focus == Some(session.id);
        if window.is_none()
            || (!include && earlier)
            || !session.agent_item()
            || !in_scope(session, root)
        {
            return false;
        }
        earlier = true;
        include
    });
    // A long history of stopped items must never crowd a live agent or a
    // stopped master with a surviving shell out of the report.
    rows.sort_by_cached_key(|session| {
        let open = !session.ended
            || busy(session)
            || terminals.is_some_and(|terminals| retained_master(terminals, session));
        (
            !recent(session),
            !open,
            Reverse(session.updated_at),
            Reverse(session.id),
        )
    });
    let recent = rows.partition_point(recent).min(RECENT_ROWS);
    let mut extra = Vec::new();
    let history = window.map(|request| {
        // Include the overflow of the standard list, too. Otherwise a
        // computer with more than 60 recent agents could never find them.
        let mut remaining = rows
            .iter()
            .enumerate()
            .skip(recent)
            .filter(|(_, session)| session.agent_item());
        let more = if request.page == 0 {
            earlier || remaining.next().is_some()
        } else {
            let skip = usize::from(request.page - 1) * OLDER_ROWS;
            let mut remaining = remaining.skip(skip);
            extra.extend(remaining.by_ref().take(OLDER_ROWS).map(|(index, _)| index));
            request.page < u16::MAX && remaining.next().is_some()
        };
        // Sorting can change between two polls. Keep an open chat on the
        // same ID without retaining an old report or hiding a live agent.
        if let Some(id) = request.focus
            && let Some(index) = rows.iter().position(|s| s.id == id && s.agent_item())
            && index >= recent
            && !extra.contains(&index)
        {
            extra.push(index);
        }
        SessionPage {
            page: request.page,
            more,
        }
    });
    Visible {
        recent,
        extra,
        history,
    }
}

fn busy(session: &Session) -> bool {
    session.waiting > 0 || session.working
}

pub(super) fn state(session: &Session) -> &'static str {
    session.agent_status().as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach_setup::broker::tests::sharing_everything;
    use serde_json::json;
    use togle_session::Outside;

    fn session(id: u64, folder: &Path, updated: u64) -> Session {
        serde_json::from_value(json!({
            "id": id, "pid": 0, "folder": folder, "ended": true, "updated_at": updated,
            "cli": {"id": "claude", "name": "Default", "provider": "claude"}
        }))
        .unwrap()
    }

    fn outside(id: u64, folder: &Path, updated: u64, how: Outside) -> Session {
        Session {
            outside: Some(how),
            ..session(id, folder, updated)
        }
    }

    fn ids(rows: &[Session]) -> Vec<u64> {
        rows.iter().map(|row| row.id).collect()
    }

    #[test]
    fn the_same_starting_folder_can_have_different_limits_for_each_device() {
        use crate::reach_setup::SharedFolder;
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("repos");
        let nested = folder.join("project");
        let other = root.path().join("repos-private");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir(&other).unwrap();
        let one = SharedFolder {
            folder: folder.canonicalize().unwrap(),
            everything: false,
        };
        let all = SharedFolder {
            everything: true,
            ..one.clone()
        };
        let rows = vec![
            session(1, &folder, 4),
            session(2, &nested, 3),
            session(3, &other, 2),
            Session {
                sign_in: true,
                ..session(4, &folder, 1)
            },
        ];
        for (scope, expected) in [
            (&one, vec![1, 2]),
            (&all, vec![1, 2, 3]),
            (&one, vec![1, 2]),
        ] {
            let mut sessions = rows.clone();
            scope_sessions(&mut sessions, scope, None);
            assert_eq!(ids(&sessions), expected);
        }
    }

    #[test]
    fn devices_see_open_work_first_and_a_week_of_the_rest() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().canonicalize().unwrap();
        let now = now().unwrap();
        let day = RECENT / 7;
        let mut rows = vec![
            session(1, &shared, now - 30 * day),
            outside(2, &shared, now - 2 * day, Outside::Saved),
            outside(3, &shared, now - 8 * day, Outside::Saved),
            Session {
                working: true,
                ..outside(4, &shared, now - 9 * day, Outside::Terminal)
            },
            Session {
                ended: false,
                ..session(5, &shared, now - 3 * day)
            },
            outside(6, &shared, now - day, Outside::Window),
        ];
        scope_sessions(
            &mut rows,
            &crate::reach_setup::SharedFolder::test(&shared),
            None,
        );
        // Togle's own sessions stay, however old they are.
        assert_eq!(ids(&rows), [5, 4, 6, 2, 1]);
        let states: Vec<_> = rows.iter().map(state).collect();
        assert_eq!(states, ["idle", "working", "idle", "idle", "stopped"]);
    }

    #[test]
    fn earlier_pages_keep_the_live_list_and_do_not_union_old_reports() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().canonicalize().unwrap();
        let now = now().unwrap();
        let mut rows: Vec<_> = (1..=50)
            .map(|id| outside(id, &folder, now - RECENT - id, Outside::Saved))
            .collect();
        rows.push(session(51, &folder, now - 2 * RECENT));
        rows.push(Session {
            working: true,
            ..outside(52, &folder, now - 3 * RECENT, Outside::Terminal)
        });
        let report = |number, focus| {
            let mut set = rows.clone();
            let window = SessionWindow {
                page: number,
                focus,
            };
            let visible = page(
                &mut set,
                &crate::reach_setup::SharedFolder::test(&folder),
                None,
                Some(window),
            );
            let mut keys = ids(&set[..visible.recent]);
            keys.extend(visible.extra.iter().map(|&index| set[index].id));
            let history = visible.history.unwrap();
            assert_eq!(history.page, number);
            (keys, history.more)
        };
        assert_eq!(report(0, None), (vec![52, 51], true));
        let (first, more) = report(1, None);
        assert!(more);
        assert_eq!(&first[..2], &[52, 51]);
        assert_eq!(&first[2..], (1..=24).collect::<Vec<_>>());
        let (second, more) = report(2, Some(4));
        assert!(more);
        assert_eq!(&second[2..26], (25..=48).collect::<Vec<_>>());
        assert_eq!(second[26], 4);
        assert_eq!(report(3, Some(50)), (vec![52, 51, 49, 50], false));
        assert_eq!(report(u16::MAX, None), (vec![52, 51], false));
        assert_eq!(report(0, Some(50)), (vec![52, 51, 50], true));
    }

    #[test]
    fn earlier_pages_include_recent_overflow_without_expanding_group_authority() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().canonicalize().unwrap();
        let now = now().unwrap();
        let mut rows: Vec<_> = (1..=62).map(|id| session(id, &folder, now)).collect();
        let visible = page(
            &mut rows,
            &crate::reach_setup::SharedFolder::test(&folder),
            None,
            Some(SessionWindow {
                page: 1,
                focus: None,
            }),
        );
        assert_eq!(visible.recent, 60);
        assert_eq!(visible.extra, [60, 61]);
        assert_eq!(ids(&rows[60..]), [2, 1]);
        assert!(!visible.history.unwrap().more);
    }

    #[test]
    fn a_private_project_has_no_history_hint_and_cannot_be_pinned() {
        let root = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let shared = root.path().canonicalize().unwrap();
        let hidden = private.path().canonicalize().unwrap();
        let rows = vec![
            outside(1, &hidden, 0, Outside::Saved),
            Session {
                parent: Some(1),
                ..outside(2, &shared, 0, Outside::Saved)
            },
            Session {
                sign_in: true,
                ..outside(3, &shared, 0, Outside::Saved)
            },
            Session {
                background_job: Some(4),
                ..outside(4, &shared, 0, Outside::Saved)
            },
        ];
        for number in [0, 1] {
            for focus in [None, Some(1), Some(2), Some(3), Some(4)] {
                let mut set = rows.clone();
                let visible = page(
                    &mut set,
                    &crate::reach_setup::SharedFolder::test(&shared),
                    None,
                    Some(SessionWindow {
                        page: number,
                        focus,
                    }),
                );
                assert_eq!(visible.recent, 0);
                assert!(visible.extra.is_empty());
                assert!(!visible.history.unwrap().more);
                assert!(set.is_empty());
            }
        }
    }

    #[test]
    fn a_computer_that_shares_all_its_projects_shares_a_folder_that_is_gone_too() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        let other = root.path().join("other");
        std::fs::create_dir(&shared).unwrap();
        std::fs::create_dir(&other).unwrap();
        let shared = shared.canonicalize().unwrap();
        let now = now().unwrap();
        let rows = vec![
            session(1, &shared, now),
            outside(2, &other, now, Outside::Saved),
            outside(3, &shared.join("gone"), now, Outside::Saved),
            Session {
                sign_in: true,
                ..session(4, &shared, now)
            },
            Session {
                background_job: Some(8),
                ..session(5, &shared, now)
            },
        ];
        let seen = || {
            let mut rows = rows.clone();
            scope_sessions(
                &mut rows,
                &crate::reach_setup::SharedFolder::test(&shared),
                None,
            );
            let mut ids = ids(&rows);
            ids.sort();
            ids
        };
        assert_eq!(seen(), [1]);
        assert_eq!(sharing_everything(seen), [1, 2, 3]);
    }
}
