//! The main window while nobody sees it, and what other programs ask of it.
//! Without a picture of a page nothing in it counts as read. The task box,
//! notifications and requests go on.
use super::Launcher;
use eframe::egui::{Context, Id, ViewportCommand};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use togle_native_host::{Client, togle::let_window_rise};
use togle_native_terminal::view;
use togle_session::{Action, Reply, WindowRequest};

/// How often the window looks for requests.
const LOOK: Duration = Duration::from_millis(500);

/// Hidden in the tray, or minimized.
#[cfg(windows)]
fn unseen(frame: &eframe::Frame) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
    let Ok(handle) = frame.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let window = handle.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 }
}

#[cfg(not(windows))]
fn unseen(_: &eframe::Frame) -> bool {
    false
}

#[derive(Default)]
pub(super) struct Sight {
    /// It was on the screen. The first frame comes before that.
    seen: bool,
    gone: bool,
    /// The field with the cursor. egui forgets it when no page is there.
    cursor: Option<Id>,
    /// A test has no real window that it could minimize.
    #[cfg(test)]
    pub(super) minimized: bool,
}

impl Sight {
    fn look(&mut self, ctx: &Context, unseen: bool) -> bool {
        self.seen |= !unseen;
        let gone = self.seen && unseen;
        if gone && !self.gone {
            self.cursor = ctx.memory(|memory| memory.focused());
        } else if self.gone
            && !gone
            && let Some(cursor) = self.cursor.take()
        {
            ctx.memory_mut(|memory| memory.request_focus(cursor));
        }
        self.gone = gone;
        gone
    }
}

impl Launcher {
    pub(super) fn is_unseen(&mut self, ctx: &Context, frame: &eframe::Frame) -> bool {
        let unseen = unseen(frame);
        #[cfg(test)]
        let unseen = unseen || self.sight.minimized;
        self.look_away(ctx, unseen)
    }

    /// Without a page the cursor and the dialogs wait until it is back.
    pub(super) fn look_away(&mut self, ctx: &Context, unseen: bool) -> bool {
        let gone = self.sight.look(ctx, unseen);
        if gone {
            view::keep_dialogs(ctx);
        }
        gone
    }

    /// `togle run claude` without a task, or a second start of Togle.
    pub(super) fn take_requests(&mut self, ctx: &Context) {
        ctx.request_repaint_after(LOOK);
        let now = Instant::now();
        // The first look is due at once.
        let first = || now.checked_sub(LOOK).unwrap_or(now);
        let last = *self.looked.get_or_insert_with(first);
        if now.duration_since(last) < LOOK || !self.client.supports_agent_start() {
            return;
        }
        let Ok(program) = std::env::current_exe() else {
            return;
        };
        let action = || Action::TakeWindowRequest { program };
        let reply = self.wanted.poll_once(ctx, &self.client, last, action);
        let Some(reply) = reply else {
            return;
        };
        self.looked = Some(Instant::now());
        match reply {
            Reply::WindowRequest(Some(WindowRequest::Show)) => {
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            Reply::WindowRequest(Some(WindowRequest::TaskBox { provider, folder })) => {
                self.error = None;
                self.reload_sessions();
                let opening = crate::quick_task::Opening {
                    provider: Some(provider),
                    folder: Some(folder),
                    ..Default::default()
                };
                self.quick_task.open_with(opening, &self.setup);
            }
            _ => {}
        }
        ctx.request_repaint();
    }
}

/// Brings the open window of this program to the front, if there is one.
/// Returns whether that happened, so that no second one has to open.
pub(crate) fn raise_open_window(endpoint: &Path) -> bool {
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    let Ok(mut client) = Client::connect(endpoint) else {
        return false;
    };
    // A fresh connection has not learned the host capabilities yet. Without
    // this probe a second launch always built a second workspace.
    if client.call(Action::HostInfo).is_err() || !client.supports_agent_start() {
        return false;
    }
    let_window_rise();
    raise(&program, &mut |action| client.call(action), || {
        std::thread::sleep(Duration::from_millis(50));
    })
}

fn raise(
    program: &Path,
    call: &mut dyn FnMut(Action) -> std::io::Result<Reply>,
    pause: impl Fn(),
) -> bool {
    let mut ask = |request| {
        let program = Some(program.to_owned());
        match call(Action::AskWindow { request, program }) {
            Ok(Reply::WindowAsked { open, waits }) => Some((open, waits)),
            _ => None,
        }
    };
    let Some((true, _)) = ask(Some(WindowRequest::Show)) else {
        return false;
    };
    // A window that stopped answering must not keep Togle from opening.
    for _ in 0..30 {
        pause();
        match ask(None) {
            Some((_, false)) => return true,
            Some((_, true)) => {}
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{CentralPanel, RawInput, TextEdit};
    use std::path::PathBuf;

    #[test]
    fn a_window_that_comes_back_has_its_cursor_where_it_was() {
        let ctx = Context::default();
        let (mut sight, field) = (Sight::default(), Id::new("reply"));
        let mut words = String::new();
        let mut frame = |unseen: bool, press: bool| {
            let mut gone = false;
            let _ = ctx.run(RawInput::default(), |ctx| {
                gone = sight.look(ctx, unseen);
                if !gone {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.add(TextEdit::singleline(&mut words).id(field));
                    });
                }
                if press {
                    ctx.memory_mut(|memory| memory.request_focus(field));
                }
            });
            (gone, ctx.memory(|memory| memory.focused()))
        };
        assert_eq!(frame(true, false), (false, None), "it was never shown");
        frame(false, true);
        assert_eq!(frame(false, false), (false, Some(field)));
        for _ in 0..3 {
            assert!(frame(true, false).0);
        }
        assert_eq!(frame(false, false), (false, Some(field)));
        assert_eq!(frame(false, false), (false, Some(field)));
    }

    /// How many times the window looks before it answers, or never.
    fn start(open: bool, answers: Option<usize>) -> (bool, usize) {
        let own = PathBuf::from("togle.exe");
        let mut asked = 0;
        let mut call = |action| {
            let Action::AskWindow { request, program } = action else {
                panic!("only the window is asked")
            };
            assert_eq!(program, Some(own.clone()));
            assert_eq!(request, (asked == 0).then_some(WindowRequest::Show));
            asked += 1;
            let waits = open && answers.is_none_or(|count| asked <= count);
            Ok(Reply::WindowAsked { open, waits })
        };
        (raise(&own, &mut call, || ()), asked)
    }

    #[test]
    fn a_second_start_leaves_only_when_the_open_window_answers() {
        assert_eq!(start(true, Some(3)), (true, 4));
        assert_eq!(start(false, None), (false, 1), "no window is open");
        assert_eq!(start(true, None), (false, 31), "it does not answer");
    }
}
