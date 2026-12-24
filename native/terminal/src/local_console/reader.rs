//! The helper already compares console pixels. Keep that check on its
//! reader thread and only wake the window when there is something to show.
use super::{frame, protocol};
use anyhow::Result;
use eframe::egui::Context;
use std::{
    path::PathBuf,
    sync::{
        Arc, Weak,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};
use togle_native_host::Client;

const CHECK: Duration = Duration::from_millis(1500);
const DETACH: Duration = Duration::from_secs(8);

#[derive(PartialEq, Eq)]
struct Target {
    back: u16,
    focused: bool,
}

impl Target {
    fn delay(&self, recent_input: bool) -> Duration {
        Duration::from_millis(if recent_input {
            8
        } else if self.focused {
            32
        } else {
            220
        })
    }
}

enum Poll {
    Screen(Weak<Target>),
    Check,
    Write { keys: String, submitted: bool },
}

pub(super) struct Answer {
    pub view: Option<frame::View>,
    pub back: u16,
    pub submitted: bool,
    target: Option<Weak<Target>>,
}

pub(super) struct Reader {
    _attached: Arc<()>,
    ask: SyncSender<Poll>,
    answers: Receiver<Answer>,
    target: Option<Arc<Target>>,
    checking: bool,
    checked: Option<Instant>,
    endpoint: PathBuf,
    generation: u64,
    pid: u32,
}

impl Reader {
    pub fn start(ctx: &Context, client: &Client, id: u64, pid: u32) -> Result<Self> {
        let endpoint = client.endpoint().to_owned();
        let ctx = ctx.clone();
        let (ask, work) = mpsc::sync_channel(24);
        let (reply, answers) = mpsc::channel();
        let attached = Arc::new(());
        let owner = Arc::downgrade(&attached);
        std::thread::Builder::new()
            .name("togle-console".into())
            .spawn(move || {
                let mut connection = None;
                let _ = run(&ctx, work, reply, |request| {
                    let Some((screen, back, keys)) = request else {
                        connection = None;
                        return Ok(None);
                    };
                    if connection.is_none() {
                        anyhow::ensure!(owner.strong_count() > 0, "Viewer closed");
                        connection = Some(protocol::Connection::open(&endpoint, id)?);
                    }
                    // A dropped channel can still contain queued writes.
                    // Never hand one to a helper after releasing this reader.
                    anyhow::ensure!(owner.strong_count() > 0, "Viewer closed");
                    let active = connection.as_mut().expect("verified connection");
                    let bytes = active.poll(screen, back, keys)?;
                    (!bytes.is_empty())
                        .then(|| frame::decode(&bytes))
                        .transpose()
                });
                ctx.request_repaint();
            })?;
        Ok(Self {
            _attached: attached,
            ask,
            answers,
            target: None,
            checking: false,
            checked: None,
            endpoint: client.endpoint().to_owned(),
            generation: client.generation(),
            pid,
        })
    }

    pub fn matches(&self, client: &Client, pid: u32) -> bool {
        self.pid == pid
            && self.generation == client.generation()
            && self.endpoint == client.endpoint()
    }

    pub fn pause(&mut self) {
        // No outstanding timer owns a strong reference to a hidden screen.
        self.target = None;
    }

    pub fn send(&self, keys: String, submitted: bool) -> bool {
        self.ask.try_send(Poll::Write { keys, submitted }).is_ok()
    }

    pub fn receive(&mut self) -> Result<Answer, TryRecvError> {
        let answer = self.answers.try_recv()?;
        if let Some(target) = &answer.target {
            if self
                .target
                .as_ref()
                .is_some_and(|active| target.ptr_eq(&Arc::downgrade(active)))
            {
                self.target = None;
            }
        } else if !answer.submitted {
            self.checking = false;
        }
        Ok(answer)
    }

    pub fn observe(&mut self, ctx: &Context, screen: bool, back: u16) {
        if screen {
            let target = Target {
                back,
                focused: ctx.input(|i| i.focused),
            };
            if self.target.as_deref() == Some(&target) {
                return;
            }
            let target = Arc::new(target);
            if self
                .ask
                .try_send(Poll::Screen(Arc::downgrade(&target)))
                .is_ok()
            {
                self.target = Some(target);
            } else {
                ctx.request_repaint_after(Duration::from_millis(32));
            }
        } else {
            // A task checks only that the attachment is alive. It cannot
            // subscribe to the terminal's pixels or keep a helper alive
            // when the page is hidden.
            self.pause();
            if self.checking {
                return;
            }
            let elapsed = self.checked.map_or(CHECK, |at| at.elapsed());
            if elapsed < CHECK {
                let allowance =
                    ctx.input(|i| Duration::try_from_secs_f32(i.predicted_dt).unwrap_or_default());
                ctx.request_repaint_after(CHECK - elapsed + allowance);
            } else if self.ask.try_send(Poll::Check).is_ok() {
                self.checking = true;
                self.checked = Some(Instant::now());
            } else {
                ctx.request_repaint_after(Duration::from_millis(32));
            }
        }
    }
}

/// Only screen reads can repeat. A write, even one with no visible echo,
/// is consumed exactly once. New work interrupts the wait immediately.
fn run(
    ctx: &Context,
    work: Receiver<Poll>,
    reply: mpsc::Sender<Answer>,
    mut poll: impl FnMut(Option<(bool, u16, &str)>) -> Result<Option<frame::View>>,
) -> Result<()> {
    let mut again: Option<Weak<Target>> = None;
    let mut typed: Option<Instant> = None;
    loop {
        let delay = again.as_ref().and_then(Weak::upgrade).map(|target| {
            target.delay(typed.is_some_and(|at| at.elapsed() < Duration::from_millis(180)))
        });
        let request = match work.recv_timeout(delay.unwrap_or(DETACH)) {
            Ok(request) => request,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if delay.is_some() => {
                Poll::Screen(again.take().expect("a visible target"))
            }
            Err(RecvTimeoutError::Timeout) => {
                // Detach the helper. Reopening rechecks PID and creation time.
                poll(None)?;
                let Ok(request) = work.recv() else { break };
                request
            }
        };
        let mut answer = Answer {
            view: None,
            back: 0,
            submitted: false,
            target: None,
        };
        match request {
            Poll::Screen(target) => {
                again = None;
                let Some(back) = target.upgrade().map(|target| target.back) else {
                    continue;
                };
                let Some(view) = poll(Some((true, back, "")))? else {
                    again = Some(target);
                    continue;
                };
                // Wait for the UI to take this picture before requesting
                // another. A fast console cannot fill the queue with frames.
                answer.view = Some(view);
                answer.back = back;
                answer.target = Some(target);
            }
            Poll::Check => {
                again = None;
                poll(Some((false, 0, "")))?;
            }
            Poll::Write { keys, submitted } => {
                poll(Some((false, 0, &keys)))?;
                typed = Some(Instant::now());
                if !submitted {
                    continue;
                }
                answer.submitted = true;
            }
        }
        reply.send(answer)?;
        ctx.request_repaint_after(Duration::from_millis(1));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Frame, Rgb};

    fn idle() -> Context {
        let ctx = Context::default();
        for _ in 0..3 {
            let _ = ctx.run(Default::default(), |_| {});
        }
        assert!(!ctx.has_requested_repaint());
        ctx
    }

    #[test]
    fn a_hidden_console_and_an_unchanged_screen_do_not_wake_the_window() {
        let ctx = idle();
        let (ask, work) = mpsc::sync_channel(2);
        let (reply, answers) = mpsc::channel();
        let visible = Arc::new(Target {
            back: 3,
            focused: true,
        });
        ask.send(Poll::Screen(Weak::new())).unwrap();
        ask.send(Poll::Screen(Arc::downgrade(&visible))).unwrap();
        drop(ask);
        let mut reads = 0;
        run(&ctx, work, reply, |call| {
            assert_eq!(call, Some((true, 3, "")));
            reads += 1;
            Ok(None)
        })
        .unwrap();
        assert_eq!(reads, 1);
        assert!(!ctx.has_requested_repaint());
        assert!(answers.try_recv().is_err());
    }

    #[test]
    fn a_key_interrupts_the_wait_and_is_never_sent_again_while_waiting_for_its_echo() {
        let ctx = idle();
        let (ask, work) = mpsc::sync_channel(2);
        let (reply, answers) = mpsc::channel();
        let visible = Arc::new(Target {
            back: 0,
            focused: true,
        });
        ask.send(Poll::Screen(Arc::downgrade(&visible))).unwrap();
        ask.send(Poll::Write {
            keys: "a".to_owned(),
            submitted: false,
        })
        .unwrap();
        let mut ask = Some(ask);
        let mut calls = Vec::new();
        run(&ctx, work, reply, |call| {
            let (screen, back, keys) = call.unwrap();
            calls.push((screen, back, keys.to_owned()));
            if calls.len() < 3 {
                return Ok(None);
            }
            drop(ask.take());
            Ok(Some(frame::View {
                frame: Frame {
                    rows: Vec::new(),
                    background: Rgb::default(),
                    cursor: None,
                },
                history: 0,
                offset: 0,
            }))
        })
        .unwrap();
        assert_eq!(
            calls,
            [
                (true, 0, String::new()),
                (false, 0, "a".into()),
                (true, 0, String::new()),
            ]
        );
        assert!(ctx.has_requested_repaint());
        assert!(answers.try_recv().unwrap().view.is_some());
        assert!(answers.try_recv().is_err());
    }

    #[test]
    fn task_checks_and_replies_never_request_the_console_buffer() {
        let ctx = idle();
        let (ask, work) = mpsc::sync_channel(2);
        let (reply, answers) = mpsc::channel();
        ask.send(Poll::Check).unwrap();
        ask.send(Poll::Write {
            keys: "answer".into(),
            submitted: true,
        })
        .unwrap();
        drop(ask);
        let mut written = String::new();
        run(&ctx, work, reply, |call| {
            let (screen, _, keys) = call.unwrap();
            assert!(!screen);
            written += keys;
            Ok(None)
        })
        .unwrap();
        assert_eq!(written, "answer");
        assert!(!answers.try_recv().unwrap().submitted);
        assert!(answers.try_recv().unwrap().submitted);
    }
}
