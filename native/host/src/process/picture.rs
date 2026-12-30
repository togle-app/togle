//! The pictures of a terminal for a device. The renderer can need a while after
//! a burst of output or a new size. Whoever holds the session table only asks
//! here, and waits beside it.
use super::{Line, Look, Process, attached::Editor};
use crate::renderer::{Snapshot, patience};
use anyhow::{Context, Result};
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::Instant,
};
use togle_session::Provider;

/// Everything that a picture of this program needs, without the host.
#[derive(Clone)]
pub(crate) struct Pictures {
    line: Arc<Line>,
    program: bool,
}

/// A picture that the renderer was asked for.
pub(crate) struct Coming {
    of: Pictures,
    viewer_size: Option<(u16, u16)>,
    after: Option<u64>,
    rows_back: u32,
    /// The picture shows at least what the program had drawn then.
    pub asked: Instant,
    size: (u16, u16),
    observed: (u64, bool),
    /// Only for keys: when the first look for them began, and how many there
    /// were.
    tries: Option<(Instant, u8)>,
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
    pub(crate) fn ask(&self, after: Option<u64>, rows_back: u32) -> Coming {
        self.ask_for(None, after, rows_back)
    }

    pub(crate) fn ask_for(
        &self,
        viewer_size: Option<(u16, u16)>,
        after: Option<u64>,
        rows_back: u32,
    ) -> Coming {
        self.line.looked();
        // A new size goes to the renderer under this lock too, so the picture
        // has this one.
        let size = self.line.size.lock().unwrap();
        let output = self.line.transcript.lock().unwrap();
        let observed = (output.revision, output.pending_input);
        drop(output);
        let asked = Instant::now();
        let renderer = self.line.renderer.as_ref();
        let renderer = renderer.context("This terminal has no screen");
        let picture = renderer.and_then(|renderer| {
            renderer.ask_for(viewer_size, after, rows_back, viewer_size.is_some())
        });
        let (picture, came) = match picture {
            Ok(picture) => (picture, None),
            Err(error) => (mpsc::channel().1, Some(Err(error))),
        };
        Coming {
            of: self.clone(),
            viewer_size,
            after,
            rows_back,
            asked,
            size: *size,
            observed,
            tries: None,
            picture,
            until: asked + patience(),
            came,
        }
    }

    /// Asks for what some keys depend on. `earlier` came too late for them.
    pub(crate) fn ask_for_keys(&self, earlier: Option<Look>) -> Coming {
        let coming = self.ask(None, 0);
        let tries = earlier.map_or((coming.asked, 0), |look| (look.began, look.count));
        Coming {
            tries: Some(tries),
            ..coming
        }
    }
}

impl Coming {
    /// What the keys go into. Without a picture nobody knows it. None if
    /// nobody asked for keys.
    pub(crate) fn look(self, agent: Option<Provider>) -> Option<Look> {
        let ((began, count), agent) = self.tries.zip(agent)?;
        let (owner, at) = (Arc::downgrade(&self.of.line.transcript), self.observed);
        let picture = self.wait().ok();
        let frame = picture.as_ref().and_then(Snapshot::frame);
        Some(Look {
            owner,
            at,
            editor: frame.map(|frame| Editor::read(frame, agent)),
            began,
            count: count + 1,
        })
    }

    pub(crate) fn for_keys(&self) -> bool {
        self.tries.is_some()
    }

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
            if came.is_ok() && !self.fits() {
                *self = Self {
                    until: self.until,
                    tries: self.tries,
                    ..self
                        .of
                        .ask_for(self.viewer_size, self.after, self.rows_back)
                };
                continue;
            }
            if let Ok(picture) = &came
                && self.viewer_size.is_none()
                && let Some(read) = self.of.line.screen_read(self.of.program)
            {
                read.inspect(self.rows_back, self.observed.0, picture);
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
    let mut coming = process.pictures().ask(None, 0);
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
