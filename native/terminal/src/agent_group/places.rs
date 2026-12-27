//! Where the rows of a list of agents stand. A row moves when its agent
//! starts, asks or finishes. It stays when someone opens it, reads its answer
//! or types into its terminal, although that is its last activity.
use eframe::egui::Ui;
use std::{cmp::Reverse, collections::HashMap, hash::Hash};
use togle_native_terminal::ui::SessionStatus;

const WAITING: u8 = 0;
pub(crate) const WORKING: u8 = 1;
const ANSWERED: u8 = 2;
const OTHERS: u8 = 3;

/// A click can follow this long after the pointer moved.
const AIMS: f32 = 1.2;

/// The part of the list, from its top, and when the agent came into it. The
/// last one that did is first.
pub(crate) type Place = (u8, Reverse<u64>);

/// What a list reports about an agent.
pub(crate) struct Report<K> {
    pub key: K,
    pub status: SessionStatus,
    /// Its last answer, while nobody has seen it.
    pub answer: Option<u64>,
    pub updated: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct Known {
    place: Place,
    answer: Option<u64>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Places<K: Eq + Hash>(HashMap<K, Known>);

impl<K: Eq + Hash> Default for Places<K> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Eq + Hash> Places<K> {
    /// `held` leaves every row where it is, for the next time.
    pub fn follow(&mut self, reports: impl IntoIterator<Item = Report<K>>, held: bool) {
        let mut before = std::mem::take(&mut self.0);
        for report in reports {
            let part = match report.status {
                SessionStatus::Waiting => WAITING,
                SessionStatus::Working => WORKING,
                SessionStatus::Ready => ANSWERED,
                SessionStatus::Idle if report.answer.is_some() => ANSWERED,
                _ => OTHERS,
            };
            let stays = |known: &Known| {
                let read = known.place.0 == ANSWERED && part == OTHERS;
                let same = known.place.0 == part
                    && (report.answer.is_none() || report.answer == known.answer);
                held || read || same
            };
            let known = before.remove(&report.key).filter(stays);
            let known = known.unwrap_or(Known {
                place: (part, Reverse(report.updated)),
                answer: report.answer,
            });
            self.0.insert(report.key, known);
        }
    }

    pub fn of(&self, key: &K) -> Place {
        let known = self.0.get(key);
        known.map_or((OTHERS, Reverse(0)), |known| known.place)
    }
}

/// Whether the pointer is on its way to something in this part of the window.
/// A row that moves now would leave another one under the click.
pub(crate) fn aims(ui: &Ui) -> bool {
    let list = ui.clip_rect();
    ui.input(|input| {
        let pointer = &input.pointer;
        pointer.latest_pos().is_some_and(|at| list.contains(at))
            && (pointer.any_down() || pointer.time_since_last_movement() < AIMS)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use SessionStatus::{Idle, Stopped, Waiting, Working};

    fn order(places: &Places<u64>) -> Vec<u64> {
        let mut rows: Vec<_> = places.0.keys().copied().collect();
        rows.sort_by_key(|key| (places.of(key), *key));
        rows
    }

    type Told = (u64, SessionStatus, Option<u64>, u64);

    fn follow(places: &mut Places<u64>, rows: &[Told], held: bool) -> Vec<u64> {
        let reports = rows.iter().map(|&(key, status, answer, updated)| Report {
            key,
            status,
            answer,
            updated,
        });
        places.follow(reports, held);
        order(places)
    }

    #[test]
    fn a_row_stays_while_someone_reads_and_types_and_moves_with_its_agent() {
        let mut places = Places::default();
        let mut rows = [
            (1, Idle, Some(4), 50),
            (2, Idle, Some(7), 40),
            (3, Idle, None, 90),
            (4, Stopped, None, 80),
        ];
        assert_eq!(follow(&mut places, &rows, false), [1, 2, 3, 4]);
        // Someone reads the first, types into it and continues the last.
        rows[0] = (1, Idle, None, 100);
        rows[3] = (4, Idle, None, 110);
        assert_eq!(follow(&mut places, &rows, false), [1, 2, 3, 4]);
        // The third works, asks and finishes.
        rows[2] = (3, Working, None, 120);
        assert_eq!(follow(&mut places, &rows, false), [3, 1, 2, 4]);
        rows[1] = (2, Waiting, None, 121);
        assert_eq!(follow(&mut places, &rows, false), [2, 3, 1, 4]);
        rows[2] = (3, Idle, Some(9), 125);
        assert_eq!(follow(&mut places, &rows, false), [2, 3, 1, 4]);
        // A turn can be over before the list is read again.
        rows[0] = (1, Idle, Some(5), 130);
        assert_eq!(follow(&mut places, &rows, false), [2, 1, 3, 4]);
        // Nothing moves away from under the pointer. It catches up later.
        rows[3] = (4, Waiting, None, 140);
        assert_eq!(follow(&mut places, &rows, true), [2, 1, 3, 4]);
        assert_eq!(follow(&mut places, &rows, false), [4, 2, 1, 3]);
        assert_eq!(follow(&mut places, &rows[..1], false), [1]);
    }
}
