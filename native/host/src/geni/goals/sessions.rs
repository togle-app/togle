//! Goal links and the local activity browser share the same roster.
//! Listing or resolving a master neither marks a notice read nor sends input.
use super::{Audience, Board, Sessions, Source};
use crate::cli::Journal;
use anyhow::{Context, Result, ensure};
use std::cmp::Reverse;
use togle_session::{
    geni_work::Detail,
    goals::{CHANGED, GoalResult, GoalState, GoalTarget, SessionUpdate, UPDATE_LIMIT},
};

/// Bytes of whole commands in one report.
const COMMANDS: usize = 40 * 1024;

impl Sessions<'_> {
    pub(crate) fn visible(&self, audience: &Audience, journal: &Journal) -> bool {
        let id = journal.session.id;
        audience.allowed(journal)
            && !self.groups.archived.contains(&id)
            && !self.active_jobs.contains(&id)
    }

    pub(super) fn recent(
        &self,
        journal: &Journal,
        terminal: bool,
        include_detail: bool,
    ) -> Option<SessionUpdate> {
        let source = journal
            .goal_source(self.groups, |_| include_detail, terminal)
            .ok()?;
        // Never treat an older answer as the result of a new user turn.
        // Only a confirmed answer to an idle agent may leave the owner.
        let detail = match source.recent.last() {
            Some((false, text)) if source.row.state == GoalState::Idle => {
                Some(crate::credentials::redacted(text, 240))
            }
            _ => None,
        };
        let marks = include_detail.then(|| {
            let mut marks = journal.marks();
            if !terminal {
                marks.read_only();
            }
            Box::new(marks)
        });
        Some(SessionUpdate {
            updated_at: journal.last_activity(),
            session: source.row,
            detail,
            marks,
        })
    }

    /// One session with its last messages. The caller checked who asks.
    pub(crate) fn detail(&self, id: u64, terminal: bool, before: Option<&str>) -> Result<Detail> {
        let journal = self.journals.get(&id).context(CHANGED)?;
        let row = self.recent(journal, terminal, true).context(CHANGED)?;
        let mut detail = Detail {
            session: row.session,
            host: crate::computer::label(),
            updated_at: row.updated_at,
            marks: row.marks.map(|marks| *marks).unwrap_or_default(),
            messages: Vec::new(),
            earlier: None,
            queue: Vec::new(),
            context: None,
        };
        journal.excerpt(before, &mut detail);
        let mut room = COMMANDS;
        detail.marks.fit(&mut room);
        Ok(detail)
    }

    /// The agents that someone can see here, together with those of paired
    /// computers. The ones that wait for a person come first.
    pub(crate) fn roster(
        &self,
        audience: &Audience,
        mut rows: Vec<SessionUpdate>,
    ) -> (Vec<SessionUpdate>, bool) {
        rows.extend(
            self.journals
                .values()
                .filter(|journal| self.visible(audience, journal))
                .filter_map(|journal| self.recent(journal, audience.terminal(), true)),
        );
        let limited = bound(&mut rows);
        (rows, limited)
    }

    pub(super) fn updates(
        &self,
        audience: &Audience,
        rows: Vec<SessionUpdate>,
        partial: bool,
    ) -> GoalResult {
        let (rows, limited) = self.roster(audience, rows);
        GoalResult::Updates {
            rows,
            partial: partial || limited,
        }
    }

    pub(super) fn locate(
        &self,
        audience: &Audience,
        target: &GoalTarget,
        board: Option<&Board>,
    ) -> Result<GoalResult> {
        let journal = self
            .journals
            .get(&target.session)
            .filter(|journal| self.visible(audience, journal))
            .context(CHANGED)?;
        let source = journal
            .goal_source(self.groups, |_| false, audience.terminal())
            .map_err(|_| anyhow::anyhow!(CHANGED))?;
        ensure!(
            source.row.target == *target && board.is_none_or(|board| board.linked(&source)),
            CHANGED
        );
        Ok(GoalResult::Located {
            target: source.row.target,
            terminal: audience.terminal(),
            process: matches!(audience, Audience::Desktop(_)).then_some(journal.session.pid),
        })
    }
}

impl Sessions<'_> {
    pub(super) fn inspect(
        &self,
        board: &Board,
        audience: &Audience,
        planning: bool,
    ) -> Vec<Source> {
        self.journals
            .values()
            .filter_map(|journal| {
                let id = journal.session.id;
                if !self.visible(audience, journal) {
                    return None;
                }
                // A planning operation cannot extract even one excerpt from
                // an unrelated journal. Check the key before reading its text.
                let expected = if planning {
                    Some(
                        board
                            .goal
                            .links
                            .iter()
                            .find(|link| link.host.is_none() && link.session == id)?,
                    )
                } else {
                    None
                };
                let source = journal
                    .goal_source(
                        self.groups,
                        |key| expected.is_some_and(|link| link.key == key),
                        audience.terminal(),
                    )
                    .ok()?;
                (!planning || board.linked(&source)).then_some(source)
            })
            .collect()
    }
}

/// Group across computers before limiting excerpts. Leave room for the
/// encrypted relay envelope and label the report if some rows cannot fit.
pub(super) fn bound(rows: &mut Vec<SessionUpdate>) -> bool {
    fn order(entry: &SessionUpdate) -> (u8, Reverse<u64>, Reverse<u64>, Option<&str>) {
        (
            match entry.session.state {
                GoalState::Waiting => 0,
                GoalState::Terminal => 1,
                GoalState::Working => 2,
                GoalState::Idle => 3,
            },
            Reverse(entry.updated_at),
            Reverse(entry.session.target.session),
            entry.session.target.host.as_deref(),
        )
    }
    rows.sort_unstable_by(|a, b| order(a).cmp(&order(b)));
    // One long command never pushes other sessions out.
    let mut room = COMMANDS;
    for marks in rows.iter_mut().filter_map(|row| row.marks.as_mut()) {
        marks.fit(&mut room);
    }
    let mut bytes = 0;
    for (index, row) in rows.iter_mut().enumerate() {
        if index >= UPDATE_LIMIT {
            row.detail = None;
        }
        bytes += serde_json::to_vec(row).map_or(128 * 1024, |data| data.len() + 1);
        if bytes > 112 * 1024 || index >= 256 {
            rows.truncate(index);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Provider, goals::GoalSession};

    fn row(id: u64, host: Option<&str>, state: GoalState, at: u64) -> SessionUpdate {
        SessionUpdate {
            session: GoalSession {
                target: GoalTarget {
                    session: id,
                    host: host.map(str::to_owned),
                    version: "v".repeat(64),
                },
                title: "Review".into(),
                project: "App".into(),
                agent: Provider::Codex,
                state,
                review: None,
                can_send: false,
            },
            detail: (state == GoalState::Idle).then_some("Saved answer".into()),
            updated_at: at,
            marks: None,
        }
    }

    #[test]
    fn waiting_and_recent_are_grouped_across_hosts_before_limiting_details() {
        let mut rows: Vec<_> = (1..=30)
            .map(|id| row(id, None, GoalState::Idle, id))
            .collect();
        rows.push(row(1, Some("vps"), GoalState::Waiting, 1));
        rows.push(row(2, Some("vps"), GoalState::Working, 3));
        rows.push(row(3, Some("vps"), GoalState::Idle, 45));
        assert!(!bound(&mut rows));
        let keys: Vec<_> = rows
            .iter()
            .take(4)
            .map(|item| item.session.target.key())
            .collect();
        assert_eq!(keys, ["vps/1", "vps/2", "vps/3", "30"]);
        assert_eq!(rows.last().unwrap().session.target.key(), "1");
        assert!(rows[UPDATE_LIMIT - 1].detail.is_some());
        assert!(
            rows[UPDATE_LIMIT..]
                .iter()
                .all(|item| item.detail.is_none())
        );
    }

    #[test]
    fn long_commands_leave_room_for_every_session() {
        use togle_session::geni_work::{Marks, Open, Whole};
        let command = Open {
            id: "2".into(),
            refuse: true,
            whole: Some(Box::new(Whole {
                text: "x".repeat(8_000),
                folder: Some("/work".into()),
                ..Whole::default()
            })),
            seal: Some("a".repeat(64)),
            ..Open::default()
        };
        let mut rows: Vec<_> = (1..=20)
            .map(|id| {
                let mut item = row(id, None, GoalState::Waiting, id);
                item.marks = Some(Box::new(Marks {
                    open: vec![command.clone(); Marks::OPEN],
                    ..Marks::default()
                }));
                item
            })
            .collect();
        assert!(!bound(&mut rows));
        let open = |row: &SessionUpdate| row.marks.as_ref().unwrap().open.clone();
        // The latest one shows its commands. The others can still be refused.
        assert!(open(&rows[0]).iter().all(Open::allows));
        let last = open(&rows[19]);
        assert!(last.iter().all(|open| !open.allows() && open.refuse));
    }

    #[test]
    fn a_large_shared_report_stays_within_the_relay_budget() {
        let mut rows: Vec<_> = (1..=300)
            .map(|id| {
                let mut item = row(id, Some("another"), GoalState::Idle, id);
                item.session.project = "員".repeat(160);
                item
            })
            .collect();
        assert!(bound(&mut rows));
        assert!(rows.len() > UPDATE_LIMIT && rows.len() < 256);
        assert!(serde_json::to_vec(&rows).unwrap().len() <= 112 * 1024 + 1);
        assert!(rows.windows(2).all(|a| a[0].updated_at > a[1].updated_at));
    }
}
