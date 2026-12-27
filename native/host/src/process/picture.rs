//! The pictures of a terminal for a device. The renderer can need a while after
//! a burst of output or a new size. Whoever holds the session table only asks
//! here, and waits beside it.
use super::{Line, Process};
use crate::renderer::{Snapshot, patience};
use anyhow::{Context, Result};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError},
    },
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
    /// The picture shows at least what the program had drawn then.
    pub asked: Instant,
    size: (u16, u16),
    observed: u64,
    picture: Receiver<Result<Snapshot>>,
    until: Instant,
    came: Option<Result<Snapshot>>,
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
        let asked = Instant::now();
        Ok(Coming {
            of: self.clone(),
            after,
            rows_back,
            asked,
            size: *size,
            observed,
            picture: renderer.ask(after, rows_back, false)?,
            until: asked + patience(),
            came: None,
        })
    }
}

impl Coming {
    pub(crate) fn wait(mut self) -> Result<Snapshot> {
        self.here(self.until);
        self.came.context("Ghostty renderer did not answer")?
    }

    /// Waits until then at most. False says that it is still on its way. If
    /// the terminal gets another size meanwhile, this asks once more.
    pub(crate) fn here(&mut self, until: Instant) -> bool {
        while self.came.is_none() {
            let left = until.min(self.until);
            let left = left.saturating_duration_since(Instant::now());
            let came = match self.picture.recv_timeout(left) {
                Err(RecvTimeoutError::Timeout) if Instant::now() < self.until => return false,
                came => came.context("Ghostty renderer did not answer").flatten(),
            };
            let again = came.is_ok() && !self.fits();
            let came = match again.then(|| self.of.ask(self.after, self.rows_back)) {
                Some(Ok(again)) => {
                    *self = Self {
                        until: self.until,
                        ..again
                    };
                    continue;
                }
                Some(Err(error)) => Err(error),
                None => came,
            };
            if let Ok(picture) = &came
                && let Some(read) = self.of.line.screen_read(self.of.program)
            {
                read.inspect(self.rows_back, self.observed, picture);
            }
            self.came = Some(came);
        }
        true
    }

    fn fits(&self) -> bool {
        *self.of.line.size.lock().unwrap() == self.size
    }

    /// Whether it still belongs to this program in its size.
    pub(crate) fn shows(&self, process: &Process) -> bool {
        Arc::ptr_eq(&self.of.line, &process.line) && self.fits()
    }
}

#[cfg(test)]
#[test]
fn a_picture_belongs_to_one_program_and_one_size() -> Result<()> {
    use crate::{cli::scripted::screen, renderer::Renderer};
    let (renderer, asked, show) = Renderer::held();
    let mut process = super::waiting()?;
    let _typed = process.draws_with(renderer);
    let mut coming = process.pictures().ask(None, 0)?;
    assert!(!coming.here(Instant::now()));
    process.resize(100, 30)?;
    show.send(screen("\nearlier"))?;
    show.send(screen("\nwords"))?;
    assert!(coming.here(Instant::now() + patience()));
    assert_eq!(asked.try_iter().count(), 2);
    assert!(coming.shows(&process) && !coming.shows(&super::waiting()?));
    process.resize(90, 30)?;
    assert!(!coming.shows(&process));
    assert_eq!(coming.wait()?.frame(), Some(&screen("\nwords")));
    Ok(())
}
