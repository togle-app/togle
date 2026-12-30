//! Sessions that are over. The host keeps the last of them in memory, so their
//! screens stay readable. The conversations of all others open from the disk.
use super::Host;
use std::{collections::BTreeSet, sync::mpsc};
use togle_session::Session;

/// How many ended terminals keep their screen.
const KEPT: usize = 24;
/// The runs of schedules in the list of sessions. The history of a schedule
/// has them all.
const LISTED_RUNS: usize = 200;
/// The list of sessions stays below the largest message.
const LIST: usize = 3 * 1024 * 1024;
/// So many sessions fit in any case.
const FITS: usize = 1000;

type Saved = (Session, Option<crate::cli::found::Thread>);

/// The saved sessions that the host did not wait for when it started.
pub(super) struct Older(Option<mpsc::Receiver<Saved>>);

impl Older {
    pub fn read() -> Self {
        let (tell, older) = mpsc::sync_channel(256);
        let started = std::thread::Builder::new()
            .name("togle-saved".into())
            .spawn(move || {
                let _ = crate::codex::older_sessions(|session| tell.send(session).is_ok());
            });
        Self(started.is_ok().then_some(older))
    }
}

/// The number of the first saved run that the list of sessions still has.
pub(super) fn first_listed(saved: &[Session]) -> u64 {
    let runs = saved.iter().filter(|row| row.scheduled_run());
    let mut runs: Vec<_> = runs.map(|row| row.id).collect();
    if runs.len() <= LISTED_RUNS {
        return 0;
    }
    let first = runs.len() - LISTED_RUNS;
    *runs.select_nth_unstable(first).1
}

/// The list as one message takes it. The oldest ended sessions stay out of a
/// list that is too long.
pub(super) fn fitting(rows: Vec<Session>) -> Vec<Session> {
    if rows.len() <= FITS {
        return rows;
    }
    let size = |row: &Session| serde_json::to_vec(row).map_or(0, |row| row.len() + 1);
    let mut order: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.ended && !row.queued_start,
                std::cmp::Reverse(row.updated_at),
                row.id,
                size(row),
            )
        })
        .collect();
    order.sort_unstable();
    let mut left = LIST;
    let fits = order.into_iter().take_while(|(.., size)| {
        let fits = *size <= left;
        left = left.saturating_sub(*size);
        fits
    });
    let fits: BTreeSet<_> = fits.map(|(.., id, _)| id).collect();
    let mut rows = rows;
    rows.retain(|row| fits.contains(&row.id));
    rows
}

impl Host {
    pub(super) fn take_older(&mut self) {
        let Some(older) = &self.older.0 else {
            return;
        };
        let known: BTreeSet<_> = self.saved.iter().map(|session| session.id).collect();
        loop {
            match older.try_recv() {
                Ok((session, thread)) => {
                    if known.contains(&session.id) || self.cli.contains_key(&session.id) {
                        continue;
                    }
                    if let Some(thread) = thread {
                        self.threads.insert(session.id, thread);
                    }
                    self.saved.push(session);
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        self.older.0 = None;
    }

    /// Ended sessions leave the memory once there are many, the oldest first.
    /// A running one never ends for that.
    pub(super) fn forget_ended(&mut self) {
        let open: BTreeSet<_> = self
            .sessions
            .values()
            .filter(|state| !state.process.ended())
            .filter_map(|state| state.process.session.parent)
            .collect();
        let mut ended: Vec<_> = self
            .sessions
            .iter()
            // Another pane can still be opened from the session of an open
            // one, and someone may have one on the screen.
            .filter(|(id, state)| {
                state.process.ended() && !state.entry.hold().has_viewers() && !open.contains(*id)
            })
            .map(|(&id, state)| (state.process.updated_millis(), id))
            .collect();
        ended.sort_unstable();
        let extra = (ended.len() + 1).saturating_sub(KEPT);
        for (_, id) in ended.into_iter().take(extra) {
            self.sessions.remove(&id);
            if let Some(journal) = self.cli.remove(&id) {
                self.saved.retain(|session| session.id != id);
                self.saved.push(journal.live());
                if let Some(thread) = journal.thread() {
                    self.threads.insert(id, thread);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{process::Process, workspace::Workspace};
    use std::time::{Duration, Instant, SystemTime};

    fn session(id: u64, run: bool) -> Session {
        let job = run.then_some(3);
        let row = serde_json::json!({
            "id": id, "pid": 0, "folder": "/work/example", "ended": true,
            "updated_at": id, "background_job": job, "label": "x".repeat(400),
        });
        serde_json::from_value(row).unwrap()
    }

    /// 40 of 300 terminals run, and each new one starts beside them.
    #[test]
    fn any_number_of_terminals_can_run() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let mut host = Host::new(Workspace::open(root.path())?, root.path().to_owned())?;
        host.sessions.clear();
        let first = SystemTime::now() - Duration::from_secs(4_000);
        let begun = Instant::now();
        for id in 1..=300 {
            let mut session = session(id, false);
            session.ended = id % 15 > 1;
            session.updated_at = 0;
            host.forget_ended();
            let updated = first + Duration::from_secs(id);
            host.insert(Process::pretended(session, updated))?;
        }
        let opened = begun.elapsed();
        host.forget_ended();
        let running = |host: &Host| {
            let all = host.sessions.values();
            all.filter(|state| !state.process.ended()).count()
        };
        assert_eq!(running(&host), 40);
        assert_eq!(host.sessions.len(), 40 + KEPT - 1);
        // The latest ones keep their screen.
        assert!(host.sessions.contains_key(&299) && !host.sessions.contains_key(&2));

        // One that a window shows stays, and one with an open pane as well.
        host.sessions
            .get(&299)
            .unwrap()
            .entry
            .hold()
            .add_local_viewer(7);
        for id in 1_000..1_100 {
            host.forget_ended();
            let mut session = session(id, false);
            session.parent = (id == 1_000).then_some(298);
            session.ended = id != 1_000;
            host.insert(Process::pretended(session, SystemTime::now()))?;
        }
        assert_eq!(running(&host), 41);
        assert!(host.sessions.contains_key(&299) && host.sessions.contains_key(&298));

        // A year of conversations that are saved.
        host.saved = (2_000..7_000).map(|id| session(id, id % 4 == 0)).collect();
        let begun = Instant::now();
        let rows = fitting(host.own_sessions());
        let listed = begun.elapsed();
        let runs = rows.iter().filter(|row| row.background_job.is_some());
        assert_eq!(runs.count(), LISTED_RUNS);
        assert!(serde_json::to_vec(&rows)?.len() <= LIST + 2);
        assert!(rows.iter().filter(|row| !row.ended).count() == 41);
        println!(
            "300 terminals: {opened:.2?}, list of {}: {listed:.2?}",
            rows.len()
        );
        Ok(())
    }

    #[test]
    fn the_list_has_the_last_runs_and_every_other_session() {
        let runs = |many| -> Vec<_> { (1..=many).map(|id| session(id, id % 2 == 0)).collect() };
        assert_eq!(first_listed(&runs(300)), 0);
        assert_eq!(first_listed(&runs(1000)), 602);
    }

    #[test]
    fn a_list_that_is_too_long_drops_the_oldest_ended_sessions() {
        let mut rows: Vec<_> = (1..=9_000).map(|id| session(id, false)).collect();
        rows[0].ended = false;
        rows[1].queued_start = true;
        let whole = fitting(rows[..900].to_vec());
        assert_eq!(whole.len(), 900);
        let part = fitting(rows);
        assert!(serde_json::to_vec(&part).unwrap().len() <= LIST + 2);
        assert_eq!((part[0].id, part.last().unwrap().id), (1, 9_000));
        assert_eq!(part[1].id, 2);
        assert!(part.len() > 5_000 && part[2].id > 3);
    }
}
