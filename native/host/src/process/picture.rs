//! The pictures of a terminal for a device. The renderer can need a while after
//! a burst of output or a new size. Whoever holds the session table only asks
//! here, and waits beside it.
use super::{Line, Process};
use crate::renderer::{Snapshot, patience};
use anyhow::{Context, Result};
use std::{
    sync::{Arc, mpsc::Receiver},
    time::Instant,
};

/// Everything that a picture of this program needs, without the host.
#[derive(Clone)]
pub(crate) struct Pictures {
    line: Arc<Line>,
    program: bool,
}

/// A picture that the renderer was asked for.
pub(crate) struct Coming {
    of: Pictures,
    after: Option<u64>,
    rows_back: u32,
    size: (u16, u16),
    observed: u64,
    picture: Receiver<Result<Snapshot>>,
    until: Instant,
}

/// A picture that is there.
pub(crate) struct Came {
    of: Pictures,
    size: (u16, u16),
    pub picture: Snapshot,
}

impl Process {
    pub(crate) fn pictures(&self) -> Pictures {
        Pictures {
            line: self.line.clone(),
            program: self.session.program.is_some(),
        }
    }
}

impl Pictures {
    pub(crate) fn ask(&self, after: Option<u64>, rows_back: u32) -> Result<Coming> {
        self.line.looked();
        let renderer = self.line.renderer.as_ref();
        let renderer = renderer.context("This terminal has no screen")?;
        // A new size goes to the renderer under this lock too, so the picture
        // has this one.
        let size = self.line.size.lock().unwrap();
        let observed = self.line.transcript.lock().unwrap().revision;
        Ok(Coming {
            of: self.clone(),
            after,
            rows_back,
            size: *size,
            observed,
            picture: renderer.ask(after, rows_back, false)?,
            until: Instant::now() + patience(),
        })
    }
}

impl Coming {
    /// If the terminal gets another size meanwhile, this asks once more.
    pub(crate) fn wait(mut self) -> Result<Came> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            let picture = self.picture.recv_timeout(left);
            let came = Came {
                of: self.of,
                size: self.size,
                picture: picture.context("Ghostty renderer did not answer")??,
            };
            if came.fits() {
                if let Some(read) = came.of.line.screen_read(came.of.program) {
                    read.inspect(self.rows_back, self.observed, &came.picture);
                }
                return Ok(came);
            }
            self = Self {
                until: self.until,
                ..came.of.ask(self.after, self.rows_back)?
            };
        }
    }
}

impl Came {
    fn fits(&self) -> bool {
        *self.of.line.size.lock().unwrap() == self.size
    }
}
