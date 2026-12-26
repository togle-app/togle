//! The runs of a schedule before the ones that its computer sends with every
//! report. They come in parts while someone looks at them.
use togle_session::schedules::{Details, RunSummary, Runs};

#[derive(Default)]
pub struct Older {
    /// All of them, also the ones of the last report, the newest first.
    pub runs: Vec<RunSummary>,
    /// Where the next part ends. None before the first one and after the last.
    pub next: Option<u64>,
    read: bool,
}

impl Older {
    pub fn new(details: &Details) -> Self {
        let mut older = Self::default();
        older.add(&details.history);
        older
    }

    fn add(&mut self, runs: &[RunSummary]) {
        for run in runs {
            self.runs.retain(|known| known.at != run.at);
            self.runs.push(*run);
        }
        self.runs.sort_by_key(|run| std::cmp::Reverse(run.at));
    }

    pub fn receive(&mut self, part: &Runs) {
        self.read = true;
        self.next = part.next;
        self.add(&part.runs);
    }

    /// A new report came. False says that runs are missing between it and
    /// these, so they have to be read again.
    pub fn follow(&mut self, details: &Details) -> bool {
        let known = |run: &RunSummary| self.runs.iter().any(|one| one.at == run.at);
        let connected = details.history.iter().any(known);
        self.add(&details.history);
        connected
    }

    /// Whether its computer has runs before these.
    pub fn more(&self, details: &Details) -> bool {
        if self.read {
            self.next.is_some()
        } else {
            details.earlier
        }
    }
}
