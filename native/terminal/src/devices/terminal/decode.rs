//! Paired screens are complete ANSI snapshots, so a newer pending screen
//! can replace an older one. Keep controls and receipts on the UI thread.
use super::Pane;
use anyhow::{Result, anyhow};
use eframe::egui;
use std::{
    path::Path,
    sync::{
        Arc,
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
};
use togle_native_terminal::{Engine, Frame, Terminal};
use togle_session::{CursorShape, PairedTerminalScreen};

type Screen = Arc<PairedTerminalScreen>;

pub(super) struct Picture {
    pub frame: Frame,
    pub cursor: CursorShape,
    pub pastes: bool,
}

fn decode(
    engine: &mut Option<Engine>,
    ghostty: &Path,
    screen: &PairedTerminalScreen,
) -> Result<Picture> {
    // Reuse the verified engine, never the previous screen's parser state.
    // Only the terminal on the host answers queries from the program.
    let mut decoder = match engine {
        Some(engine) => engine.terminal(screen.cols, screen.rows)?,
        None => {
            let decoder = unsafe { Terminal::load(ghostty, screen.cols, screen.rows)? };
            *engine = Some(decoder.engine());
            decoder
        }
    };
    decoder.write(screen.ansi.as_bytes());
    Ok(Picture {
        frame: decoder.frame()?,
        cursor: decoder.cursor_shape()?,
        pastes: decoder.pastes()?,
    })
}

struct Worker {
    send: SyncSender<Screen>,
    ready: Receiver<Result<Picture>>,
}

impl Worker {
    fn start(ctx: &egui::Context, ghostty: &Path) -> Result<Self> {
        let (send, requests) = sync_channel::<Screen>(1);
        let (reply, ready) = sync_channel(1);
        let path = ghostty.to_owned();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("paired-terminal-decoder".into())
            .spawn(move || {
                let mut engine = None;
                for screen in requests {
                    if reply.send(decode(&mut engine, &path, &screen)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        Ok(Self { send, ready })
    }
}

#[derive(Default)]
pub(super) struct Decoder {
    worker: Option<Worker>,
    active: Option<Screen>,
    pending: Option<Screen>,
    /// The active one is a page that nobody looks at yet.
    further: bool,
}

impl Decoder {
    pub(super) fn target(&self) -> Option<u32> {
        let active = self.active.as_ref().filter(|_| !self.further);
        self.pending.as_ref().or(active).map(|s| s.history)
    }

    /// Decodes a page for later. Every other screen is more urgent.
    pub(super) fn submit_further(
        &mut self,
        ctx: &egui::Context,
        ghostty: &Path,
        screen: Screen,
    ) -> Result<()> {
        if self.active.is_none() {
            self.submit(ctx, ghostty, screen)?;
            self.further = true;
        }
        Ok(())
    }

    pub(super) fn submit(
        &mut self,
        ctx: &egui::Context,
        ghostty: &Path,
        screen: Screen,
    ) -> Result<()> {
        if self.active.is_some() {
            self.pending = Some(screen);
            return Ok(());
        }
        if self.worker.is_none() {
            self.worker = Some(Worker::start(ctx, ghostty)?);
        }
        self.launch(screen)
    }

    fn launch(&mut self, screen: Screen) -> Result<()> {
        self.worker
            .as_ref()
            .unwrap()
            .send
            .try_send(screen.clone())
            .map_err(|_| anyhow!("This terminal view stopped. Open it again."))?;
        self.active = Some(screen);
        Ok(())
    }

    fn poll(&mut self) -> Result<Option<(Screen, Picture, bool)>> {
        if self.active.is_none() {
            return Ok(None);
        }
        let result = match self.worker.as_ref().unwrap().ready.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => {
                return Err(anyhow!("This terminal view stopped. Open it again."));
            }
        };
        let screen = self.active.take().unwrap();
        let further = std::mem::take(&mut self.further);
        if let Some(next) = self.pending.take() {
            // Continuous output must make progress, even when the decoder
            // is slower than the stream. Never paint an obsolete viewport.
            let same =
                (next.cols, next.rows, next.history) == (screen.cols, screen.rows, screen.history);
            self.launch(next)?;
            if !same && !further {
                return Ok(None);
            }
        }
        Ok(Some((screen, result?, further)))
    }
}

impl Pane {
    pub(super) fn collect_picture(&mut self) -> Result<()> {
        let target = self.position();
        if let Some((screen, picture, further)) = self.decoder.poll()? {
            if further {
                let (back, printed) = (screen.history, screen.scrolled);
                self.keep_page(back, &picture.frame, &screen.marks, printed);
                // Someone can have gone there meanwhile.
                self.show_known(target);
                return Ok(());
            }
            // A wheel turn or a jump to the prompt can precede the next
            // network reply. Don't pull the reader back during that gap.
            if screen.history == target
                || (target > 0
                    && screen.history > 0
                    && (self.history.min(target)..self.history.max(target))
                        .contains(&screen.history))
            {
                self.display(&screen, picture);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn finish_decoding(&mut self) -> Result<()> {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        while self.decoder.target().is_some() {
            self.collect_picture()?;
            anyhow::ensure!(start.elapsed() < Duration::from_secs(5), "decoder stalled");
            std::thread::yield_now();
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn install(
        &mut self,
        ghostty: &Path,
        view: togle_session::PairedTerminalView,
        pushed: bool,
    ) -> Result<Option<Vec<togle_session::SharedTerminalPane>>> {
        let controls = self.accept(&egui::Context::default(), ghostty, view, pushed)?;
        self.finish_decoding()?;
        Ok(controls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{AgentStatus, PairedTerminalView};

    fn snapshot(history: u32, scrolled: u64) -> PairedTerminalScreen {
        PairedTerminalScreen {
            fills: false,
            cols: 80,
            rows: 24,
            history,
            scrolled,
            kept: Some(scrolled),
            taken: None,
            drawing: None,
            clicks: None,
            ansi: String::new(),
            wheel: Default::default(),
            marks: Default::default(),
        }
    }

    fn picture() -> Result<Picture> {
        Ok(Picture {
            frame: Frame {
                rows: vec![],
                background: Default::default(),
                cursor: None,
            },
            cursor: CursorShape::Block,
            pastes: true,
        })
    }

    fn stalled() -> (Decoder, Receiver<Screen>, SyncSender<Result<Picture>>) {
        let (send, requests) = sync_channel(1);
        let (reply, ready) = sync_channel(1);
        let decoder = Decoder {
            worker: Some(Worker { send, ready }),
            ..Default::default()
        };
        (decoder, requests, reply)
    }

    #[test]
    fn a_burst_keeps_just_the_newest_pending_snapshot_without_starving_output() {
        let (mut decoder, requests, reply) = stalled();
        let ctx = egui::Context::default();
        for frame in 1..=100 {
            decoder
                .submit(&ctx, Path::new("unused"), Arc::new(snapshot(0, frame)))
                .unwrap();
        }
        assert_eq!(requests.try_recv().unwrap().scrolled, 1);
        assert!(requests.try_recv().is_err());
        assert!(decoder.poll().unwrap().is_none());
        reply.send(picture()).unwrap();
        assert_eq!(decoder.poll().unwrap().unwrap().0.scrolled, 1);
        assert_eq!(requests.try_recv().unwrap().scrolled, 100);
        reply.send(picture()).unwrap();
        assert_eq!(decoder.poll().unwrap().unwrap().0.scrolled, 100);
        assert!(decoder.target().is_none() && requests.try_recv().is_err());
    }

    #[test]
    fn a_jump_or_resize_supersedes_old_pixels_and_dropping_the_lease_discards_results() {
        let ctx = egui::Context::default();
        for mut old in [snapshot(5, 10), snapshot(0, 10)] {
            if old.history == 0 {
                old.cols = 100;
            }
            let (mut decoder, requests, reply) = stalled();
            decoder
                .submit(&ctx, Path::new("unused"), Arc::new(old))
                .unwrap();
            requests.try_recv().unwrap();
            decoder
                .submit(&ctx, Path::new("unused"), Arc::new(snapshot(0, 12)))
                .unwrap();
            assert_eq!(decoder.target(), Some(0));
            reply.send(picture()).unwrap();
            assert!(decoder.poll().unwrap().is_none());
            assert_eq!(requests.try_recv().unwrap().scrolled, 12);
            drop(decoder);
            assert!(reply.send(picture()).is_err());
        }
    }

    #[test]
    fn a_slow_picture_cannot_delay_exit_status_or_input_revocation() {
        let (decoder, _requests, _reply) = stalled();
        let mut pane = Pane {
            handle: Some(5),
            input: "discard".into(),
            decoder,
            ..Default::default()
        };
        pane.live.on = true;
        let view = PairedTerminalView {
            handle: 5,
            screen: Some(snapshot(0, 42)),
            taken: Some(7),
            panes: Some(Vec::new()),
            master_ended: true,
            ..Default::default()
        };
        pane.accept(&egui::Context::default(), Path::new("unused"), view, true)
            .unwrap();
        pane.collect_picture().unwrap();
        assert!(pane.screen.frame.is_none() && pane.read_only && pane.input.is_empty());
        assert_eq!(pane.live.taken, Some(7));
        assert_eq!(pane.status, Some(AgentStatus::Stopped));
    }
}
