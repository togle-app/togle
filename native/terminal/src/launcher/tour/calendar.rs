//! What the made-up host says about the calendar and meetings, and steps
//! through them: the agenda and the week, a brief with its sources, a free
//! time for everyone, invitations, and a live meeting with its recap.
mod computer;
mod host;
mod meetings;
pub(super) mod steps;

pub use host::{State, answer};
