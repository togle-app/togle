//! Which sessions a paired device sees, in which order, and what it reads
//! about each of them.
use super::super::{broker::shares, now, terminal::retained_master};
use crate::server::SessionState;
use std::{cmp::Reverse, collections::BTreeMap, path::Path};
use togle_session::Session;

/// How long a conversation from outside Togle stays in the report after its
/// agent last wrote to it.
const RECENT: u64 = 7 * 24 * 60 * 60 * 1000;

pub(crate) fn in_scope(session: &Session, root: &Path) -> bool {
    !session.sign_in
        && session.imported.is_none()
        && session.parent.is_none()
        && session.background_job.is_none()
        && shares(root, &session.folder)
}

/// Match the order and limit used in the most recent shared report.
pub(crate) fn scope_sessions(
    rows: &mut Vec<Session>,
    root: &Path,
    terminals: Option<&BTreeMap<u64, SessionState>>,
) {
    let now = now().unwrap_or_default();
    rows.retain(|session| {
        let recent = session.outside.is_none()
            || busy(session)
            || now.saturating_sub(session.updated_at) < RECENT;
        recent && in_scope(session, root)
    });
    // A long history of stopped items must never crowd a live agent or a
    // stopped master with a surviving shell out of the report.
    rows.sort_by_cached_key(|session| {
        let open = !session.ended
            || busy(session)
            || terminals.is_some_and(|terminals| retained_master(terminals, session));
        (!open, Reverse(session.updated_at), Reverse(session.id))
    });
}

fn busy(session: &Session) -> bool {
    session.waiting > 0 || session.working
}

pub(super) fn state(session: &Session) -> &'static str {
    if session.waiting > 0 {
        "waiting"
    } else if session.working {
        "working"
    } else if session.ended && session.outside.is_none() {
        "stopped"
    } else {
        // Togle never ran a conversation from outside, so it did not stop.
        "idle"
    }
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
        scope_sessions(&mut rows, &shared, None);
        // Togle's own sessions stay, however old they are.
        assert_eq!(ids(&rows), [5, 4, 6, 2, 1]);
        let states: Vec<_> = rows.iter().map(state).collect();
        assert_eq!(states, ["idle", "working", "idle", "idle", "stopped"]);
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
            scope_sessions(&mut rows, &shared, None);
            let mut ids = ids(&rows);
            ids.sort();
            ids
        };
        assert_eq!(seen(), [1]);
        assert_eq!(sharing_everything(seen), [1, 2, 3]);
    }
}
