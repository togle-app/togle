//! One connection reaches every device. A request that waits for a slow one
//! gives way when someone needs the connection for another device.
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Ends a request that waits, from any thread. Its connection stays good.
#[derive(Clone, Default)]
pub struct Way(Arc<AtomicBool>);

impl Way {
    pub fn give(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub(super) fn is_given(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// The request ended before its device answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GaveWay;

impl fmt::Display for GaveWay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Another request needed the connection.")
    }
}

impl std::error::Error for GaveWay {}

/// A read deadline expired. The handshake and the session list are
/// separate steps, even when they share a deadline.
#[derive(Debug)]
pub(super) struct ReplyTimeout;

impl fmt::Display for ReplyTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("The host did not reply")
    }
}

impl std::error::Error for ReplyTimeout {}

/// The channel opened, but the requested session list did not arrive.
#[derive(Debug)]
pub struct SessionListTimeout;

impl fmt::Display for SessionListTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("The host did not reply")
    }
}

impl std::error::Error for SessionListTimeout {}

/// How long someone waits for a device.
#[derive(Clone, Default)]
pub struct Patience {
    pub(super) until: Option<Instant>,
    pub(super) way: Way,
}

impl Patience {
    pub fn new(until: Option<Instant>, way: Way) -> Self {
        Self { until, way }
    }
}

impl From<Option<Instant>> for Patience {
    fn from(until: Option<Instant>) -> Self {
        Self::new(until, Way::default())
    }
}
