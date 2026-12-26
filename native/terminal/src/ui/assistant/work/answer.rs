//! Controls below the particular answer that offered them. They are not
//! reconstructed from saved text or from another computer's chat history.
use super::{Place, Review, Show};
use std::time::{Duration, Instant};
use togle_session::geni_work::Outcome;

/// A tap is either navigation, a draft or a review. None sends a request
/// to an agent or changes anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Show(Show),
    Review(Box<Review>),
    Draft(String),
    /// The schedules, after a request on this device made one.
    Scheduled,
    /// A task that Geni started for a request about the to-dos.
    OpenTask(u64),
    StopTodos,
}

pub(crate) struct Below {
    at: Instant,
    outcome: Outcome,
}

impl Below {
    pub(crate) fn new(outcome: Outcome) -> Option<Box<Self>> {
        (!outcome.is_empty()).then(|| {
            Box::new(Self {
                at: Instant::now(),
                outcome,
            })
        })
    }

    /// What came with the answer, and whether its reviews can still be used.
    pub(crate) fn outcome(&self) -> (&Outcome, bool) {
        (&self.outcome, self.fresh())
    }

    fn fresh(&self) -> bool {
        self.at.elapsed() < Duration::from_secs(15 * 60)
    }

    pub(crate) fn settle(&mut self, tickets: &[String]) {
        self.outcome
            .reviews
            .retain(|review| !tickets.contains(&review.ticket));
    }
}

/// The words on a button that leads there.
pub fn link(show: &Show) -> Option<&'static str> {
    match show {
        Show::Open {
            place: Place::Unknown,
            ..
        }
        | Show::Unknown
        | Show::Review { .. } => None,
        Show::Open { place, .. } => Some(place.label()),
        Show::Session { .. } => Some("View session"),
        Show::Meeting { .. } => Some("View meeting"),
        Show::Back => Some("Back"),
    }
}
