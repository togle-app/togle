//! The screen of one terminal in the window, on this computer or on a paired
//! one. It draws, marks and scrolls, and collects what a person types, pastes
//! and drops on it. The pane around it decides where that goes.
use crate::clipboard::{self, Clip, Reading};
use anyhow::Result;
use eframe::egui::{
    self, Align2, Color32, Event, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    WidgetInfo, WidgetType, pos2, vec2,
};
use std::{
    path::PathBuf,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    Frame,
    canvas::{Grid, Selection, draw_selectable_terminal},
    keyboard,
    theme::palette,
    ui::{
        Icon, MenuItem, NoteAction, PaneNote,
        typing::{Takes, takes},
    },
};
use togle_session::ScreenView;

/// How long a note stays, unless someone puts it away.
const NOTE: Duration = Duration::from_secs(15);
/// The row of the button under the screen.
const FOOT: f32 = 31.;

struct Note {
    title: String,
    text: String,
    until: Option<Instant>,
    /// Opens with "Open anyway".
    link: Option<String>,
}

#[derive(Default)]
pub(crate) struct Screen {
    pub frame: Option<Frame>,
    pub view: ScreenView,
    selection: Selection,
    composing: bool,
    note: Option<Note>,
    clip: Option<Reading>,
}

/// How a screen stands in its pane this time.
pub(crate) struct Look<'a> {
    pub title: &'a str,
    /// Shrinks a screen that is larger than the pane.
    pub fit: bool,
    /// The program takes keys from here.
    pub writable: bool,
    /// Takes the keyboard now. The key that led here belongs to the button.
    pub focus: bool,
    /// Something else takes the keys that came with this frame.
    pub quiet: bool,
    /// Whether files can go in, and whether that works at the moment.
    pub files: Option<bool>,
    /// The program runs on another computer.
    pub away: bool,
}

/// Pictures and files whose paths go to the program.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Files {
    pub paths: Vec<PathBuf>,
    /// Stand in front of the paths.
    pub words: String,
    /// Pasted. More words follow the ones that a person chose or dropped.
    pub pasted: bool,
}

impl Files {
    /// The words and the paths as one line for the program.
    pub fn line(&self) -> Result<String> {
        let words = self.words.split(char::is_control);
        let words: Vec<_> = words.filter(|part| !part.is_empty()).collect();
        let mut line = words.join(" ").trim().to_owned();
        for path in &self.paths {
            if !line.is_empty() {
                line.push(' ');
            }
            line += &keyboard::path_words(path)?;
        }
        if !self.pasted {
            line.push(' ');
        }
        Ok(line)
    }
}

/// On Linux a program reads Ctrl+V itself, and Ctrl+Shift+V pastes words.
fn program_pastes(linux: bool, away: bool, modifiers: egui::Modifiers) -> bool {
    linux && !away && modifiers.ctrl && !modifiers.shift
}

/// What a person did with a screen.
pub(crate) struct Touched {
    pub response: egui::Response,
    /// Keys and pasted words, in their order.
    pub words: String,
    pub files: Option<Files>,
    /// Rows to look further back, or forward below zero.
    pub scroll: i32,
    /// The place of the screen without what stands under it.
    pub room: Rect,
}

impl Screen {
    /// The marked words stay marked while the screen changes under them.
    pub fn set(&mut self, frame: Frame, view: ScreenView) {
        if let Some(before) = &self.frame {
            let marks = &self.view.marks;
            self.selection
                .follow(before, &frame, |row| marks.wrapped.contains(&(row as u16)));
        }
        self.frame = Some(frame);
        self.view = view;
    }

    pub fn note(&mut self, title: &str, text: impl Into<String>) {
        self.note = Some(Note {
            title: title.to_owned(),
            text: text.into(),
            until: Some(Instant::now() + NOTE),
            link: None,
        });
    }

    /// What the program's host says about the last keys. The first sentence
    /// is the title.
    pub fn told(&mut self, text: &str) {
        let (title, rest) = text.split_once(". ").unwrap_or((text, ""));
        let end = if rest.is_empty() { "" } else { "." };
        self.note(&format!("{title}{end}"), rest);
    }

    /// Stays until something else takes its place.
    pub fn progress(&mut self, title: &str, text: &str) {
        self.note(title, text);
        self.note.iter_mut().for_each(|note| note.until = None);
    }

    /// Puts a progress note away once it is over.
    pub fn progress_over(&mut self) {
        self.note.take_if(|note| note.until.is_none());
    }

    /// A person is in the middle of a word, or a paste is on its way.
    pub fn busy(&self) -> bool {
        self.composing || self.clip.is_some()
    }

    pub fn stop_typing(&mut self) {
        self.composing = false;
        self.clip = None;
    }

    pub fn show(&mut self, ui: &mut Ui, look: &Look<'_>) -> Touched {
        let pane = ui.available_rect_before_wrap();
        let mut foot = look.files.map(|_| FOOT).unwrap_or_default();
        if pane.height() < 90. {
            foot = 0.;
        }
        let mut room = pane;
        room.max.y -= foot;
        let mut screen = ui.new_child(UiBuilder::new().max_rect(room));
        screen.set_clip_rect(room.intersect(ui.clip_rect()));
        let mut touched = self.grid(&mut screen, look);
        ui.advance_cursor_after_rect(pane);
        let ctx = ui.ctx().clone();
        // The clipboard and files.
        let mut dropped = Vec::new();
        if look.files.is_some() && !look.quiet {
            dropped = dropped_on(&ctx, pane);
        }
        if foot > 0.
            && look.files.is_some()
            && attach(ui, room.left_bottom(), look.files == Some(true))
        {
            dropped = rfd::FileDialog::new().pick_files().unwrap_or_default();
            touched.response.request_focus();
        }
        if !dropped.is_empty() {
            touched.files = Some(Files {
                paths: dropped,
                ..Files::default()
            });
        }
        self.pasted(&ctx, look, &mut touched);
        touched
    }

    fn grid(&mut self, ui: &mut Ui, look: &Look<'_>) -> Touched {
        let blank = Frame {
            rows: Vec::new(),
            background: togle_session::Rgb(0, 0, 0),
            cursor: None,
        };
        let grid = Grid {
            frame: self.frame.as_ref().unwrap_or(&blank),
            marks: &self.view.marks,
            room: look.fit.then(|| ui.available_size()),
            title: look.title,
            typing: look.writable,
        };
        let mut paste = false;
        let selection = &mut self.selection;
        let mut menu = |ui: &mut Ui| {
            paste |= MenuItem::new("Paste").show(ui, look.writable);
        };
        let (response, link) = if look.fit {
            draw_selectable_terminal(ui, &grid, selection, &mut menu)
        } else {
            let area = egui::ScrollArea::both();
            area.show(ui, |ui| {
                draw_selectable_terminal(ui, &grid, selection, &mut menu)
            })
            .inner
        };
        if let Some(link) = link {
            if look.away && answers_there(&link) {
                self.note(
                    "Sign in to Codex on the server.",
                    "Press Esc and choose Sign in with Device Code. This browser link needs port forwarding.",
                );
                self.note
                    .iter_mut()
                    .for_each(|note| note.link = Some(link.clone()));
            } else {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
        }
        if look.focus {
            response.request_focus();
        }
        let spoken = if look.writable {
            Takes::Line
        } else {
            Takes::Nothing
        };
        takes(ui.ctx(), response.id, spoken);
        let mut touched = Touched {
            words: String::new(),
            files: None,
            scroll: 0,
            room: ui.max_rect(),
            response,
        };
        if look.fit && touched.response.hovered() {
            let delta = ui.input(|input| input.smooth_scroll_delta.y);
            if delta.abs() >= 1. {
                ui.input_mut(|input| input.smooth_scroll_delta.y = 0.);
                let rows = (delta / 15.).round() as i32;
                touched.scroll = if rows == 0 {
                    delta.signum() as i32
                } else {
                    rows
                };
                ui.ctx().request_repaint();
            }
        }
        // A key that pressed a control of the pane must not reach the program.
        let typing = !look.focus && !look.quiet && touched.response.has_focus();
        if typing && look.writable {
            let (events, modifiers) = ui.input(|input| (input.events.clone(), input.modifiers));
            let own = program_pastes(cfg!(target_os = "linux"), look.away, modifiers);
            paste |= self.typed(&events, own, look, &mut touched);
        } else {
            self.composing = false;
        }
        if paste {
            self.read_clipboard();
        }
        touched
    }

    /// Returns whether a paste came without words. `own` leaves the paste to
    /// the program.
    fn typed(
        &mut self,
        events: &[Event],
        own: bool,
        look: &Look<'_>,
        touched: &mut Touched,
    ) -> bool {
        let mut empty = false;
        let mut problem = None;
        for part in
            events.chunk_by(|a, b| !matches!(a, Event::Paste(_)) && !matches!(b, Event::Paste(_)))
        {
            if let [Event::Paste(words)] = part {
                if own {
                    touched.words.push('\x16');
                } else {
                    empty |= words.is_empty();
                    self.paste(words, look, touched);
                }
                continue;
            }
            match keyboard::capture(part, &mut self.composing, &mut Default::default()) {
                Ok(words) => touched.words += &words,
                Err(error) => problem = Some(error.to_string()),
            }
        }
        if let Some(problem) = problem {
            self.note("Couldn’t paste.", problem);
        }
        if !touched.words.is_empty() {
            self.selection.clear();
        }
        empty
    }

    fn paste(&mut self, words: &str, look: &Look<'_>, touched: &mut Touched) {
        if look.away
            && look.files == Some(true)
            && let Some((picture, words)) = clipboard::shown_picture(words)
        {
            touched.files = Some(Files {
                paths: vec![picture],
                words,
                pasted: true,
            });
        } else {
            touched.words += &keyboard::paste(words, self.view.pastes);
        }
    }

    fn read_clipboard(&mut self) {
        if self.clip.is_some() {
            return;
        }
        let read =
            togle_native_host::dev_home().and_then(|folder| clipboard::read(folder.join("pasted")));
        match read {
            Ok(reading) => self.clip = Some(reading),
            Err(error) => self.note("Couldn’t paste.", error.to_string()),
        }
    }

    /// Adds what the clipboard held, once it is read.
    fn pasted(&mut self, ctx: &egui::Context, look: &Look<'_>, touched: &mut Touched) {
        let Some(reading) = &self.clip else { return };
        let clip = match reading.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(40));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("There was no picture to paste."))
            }
            Ok(clip) => clip,
        };
        self.clip = None;
        match clip {
            Ok(_) if !look.writable => {}
            Ok(Clip::Empty) => {}
            Ok(Clip::Words(words)) => self.paste(&words, look, touched),
            Ok(Clip::Files(paths)) => {
                touched.files = Some(Files {
                    paths,
                    pasted: true,
                    ..Files::default()
                });
            }
            Err(error) => self.note("The picture was not pasted.", error.to_string()),
        }
    }

    /// Notes stand over the screen and leave the program its rows. `banner`
    /// says that the connection ended, with a button when it can start again.
    /// Returns whether someone pressed that button.
    pub fn notes(&mut self, ui: &mut Ui, pane: Rect, banner: Option<(&str, Option<&str>)>) -> bool {
        let id = ui.id().with("terminal-notes");
        let mut room = pane.shrink(12.);
        let mut again = false;
        if let Some((text, action)) = banner {
            let shown = PaneNote {
                title: None,
                text,
                action,
            }
            .show(ui, id.with("banner"), room);
            again = shown.0 == Some(NoteAction::Act);
            room = shown.1;
        }
        if let Some(note) = &self.note {
            let left = note
                .until
                .map(|until| until.saturating_duration_since(Instant::now()));
            let shown = PaneNote {
                title: Some(&note.title),
                text: &note.text,
                action: note.link.as_ref().map(|_| "Open anyway"),
            }
            .show(ui, id, room);
            if let Some(left) = left {
                ui.ctx().request_repaint_after(left);
            }
            if shown.0 == Some(NoteAction::Act)
                && let Some(link) = &note.link
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
            if shown.0.is_some() || left.is_some_and(|left| left.is_zero()) {
                self.note = None;
            }
        }
        again
    }
}

/// A Codex sign-in that returns to a port of the computer it started on.
fn answers_there(link: &str) -> bool {
    let Ok(link) = url::Url::parse(link) else {
        return false;
    };
    let page = link.origin().ascii_serialization() == "https://auth.openai.com"
        && matches!(link.path(), "/oauth/authorize" | "/authorize");
    let back = link
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")
        .and_then(|(_, back)| url::Url::parse(&back).ok());
    page && back.is_some_and(|back| {
        back.scheme() == "http"
            && matches!(back.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            && back.port().is_some()
            && back.path() == "/auth/callback"
    })
}

/// Stands over the last rows of a screen that looks back.
pub(crate) fn latest(ui: &mut Ui, pane: Rect, id: Id) -> bool {
    const LABEL: &str = "Jump to latest";
    let colors = palette(ui.visuals());
    let font = egui::FontId::proportional(12.);
    let words = ui.painter().layout_no_wrap(LABEL.into(), font, colors.ink);
    let size = words.size() + vec2(20., 10.);
    let corner = pane.right_bottom() - vec2(12., FOOT + 8.);
    let place = Align2::RIGHT_BOTTOM.anchor_size(corner, size);
    let press = ui.interact(place, id, Sense::click());
    press.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, LABEL));
    let fill = if press.hovered() || press.has_focus() {
        colors.raised
    } else {
        colors.surface
    };
    let edge = Stroke::new(1_f32, colors.line);
    ui.painter().rect(place, 8, fill, edge, StrokeKind::Inside);
    let at = place.center() - words.size() / 2.;
    ui.painter().galley(at, words, colors.ink);
    press.clicked()
}

/// The button under the screen that adds files.
fn attach(ui: &mut Ui, corner: Pos2, enabled: bool) -> bool {
    const LABEL: &str = "Attach files";
    let place = Rect::from_min_size(corner + vec2(0., 3.), vec2(36., 28.));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let press = ui.interact(place, ui.id().with("attach-files"), sense);
    press.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, LABEL));
    let colors = palette(ui.visuals());
    let over = enabled && (press.hovered() || press.has_focus());
    let fill = if over {
        colors.raised
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(place, 8, fill);
    let icon = Rect::from_center_size(place.center(), vec2(18., 18.));
    let ink = if over { colors.ink } else { colors.muted };
    let ink = if enabled {
        ink
    } else {
        ink.gamma_multiply(0.5)
    };
    Icon::Plus.paint(ui, icon, ink);
    press.on_hover_text(LABEL).clicked()
}

/// Files that someone dropped on this pane.
fn dropped_on(ctx: &egui::Context, pane: Rect) -> Vec<PathBuf> {
    let files: Vec<_> = ctx.input(|input| {
        let files = input.raw.dropped_files.iter();
        files.filter_map(|file| file.path.clone()).collect()
    });
    if files.is_empty() || !drop_point(ctx).is_some_and(|at| pane.contains(at)) {
        return Vec::new();
    }
    files
}

/// The system does not report the pointer while it carries files.
fn drop_point(ctx: &egui::Context) -> Option<Pos2> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
        let mut at = POINT { x: 0, y: 0 };
        let window = ctx.input(|input| input.viewport().inner_rect);
        if let Some(window) = window
            && unsafe { GetCursorPos(&mut at) } != 0
        {
            let scale = ctx.pixels_per_point();
            let at = pos2(at.x as f32 / scale, at.y as f32 / scale);
            return Some(at - window.min.to_vec2());
        }
    }
    ctx.pointer_latest_pos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::{Cell, Rgb};

    fn screen(pastes: bool) -> Screen {
        let cell = Cell {
            text: "x".into(),
            foreground: Rgb(250, 250, 250),
            background: Rgb(20, 20, 20),
            selected: false,
            style: Default::default(),
        };
        let mut screen = Screen::default();
        let frame = Frame {
            rows: vec![vec![cell; 20]; 5],
            background: Rgb(20, 20, 20),
            cursor: Some((0, 0)),
        };
        let view = ScreenView {
            pastes,
            ..Default::default()
        };
        screen.set(frame, view);
        screen
    }

    const LOOK: Look<'static> = Look {
        title: "Terminal",
        fit: true,
        writable: true,
        focus: false,
        quiet: false,
        files: Some(true),
        away: false,
    };

    /// What a focused screen makes of these events.
    fn typed(screen: &mut Screen, look: &Look<'_>, events: &[Event]) -> Touched {
        let ctx = egui::Context::default();
        let mut touched = None;
        for (focus, events) in [(true, vec![]), (false, events.to_vec())] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 300.))),
                events,
                ..Default::default()
            };
            let look = Look { focus, ..*look };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    touched = Some(screen.show(ui, &look));
                });
            });
        }
        touched.unwrap()
    }

    fn picture() -> &'static str {
        if cfg!(windows) {
            "C:\\Togle data\\pictures\\show-2026-12-23T04-05-06-789Z.png"
        } else {
            "/togle data/pictures/show-2026-12-23T04-05-06-789Z.png"
        }
    }

    #[test]
    fn keys_and_pasted_lines_keep_their_order() {
        let events = [
            Event::Text("a".into()),
            Event::Paste("one\r\ntwo".into()),
            Event::Text("b".into()),
        ];
        let whole = typed(&mut screen(true), &LOOK, &events);
        assert_eq!(whole.words, "a\x1b[200~one\rtwo\x1b[201~b");
        let plain = typed(&mut screen(false), &LOOK, &events);
        assert_eq!((plain.words.as_str(), plain.files), ("aone twob", None));
        let locked = Look {
            writable: false,
            ..LOOK
        };
        assert_eq!(typed(&mut screen(true), &locked, &events).words, "");
        let quiet = Look {
            quiet: true,
            ..LOOK
        };
        assert_eq!(typed(&mut screen(true), &quiet, &events).words, "");
    }

    #[test]
    fn a_shown_picture_goes_along_only_to_another_computer() {
        let events = [Event::Paste(format!("\"{}\" What is this?", picture()))];
        let away = Look { away: true, ..LOOK };
        let sent = typed(&mut screen(true), &away, &events);
        let files = Files {
            paths: vec![picture().into()],
            words: "What is this?".into(),
            pasted: true,
        };
        assert_eq!((sent.words.as_str(), sent.files), ("", Some(files)));
        let here = typed(&mut screen(false), &LOOK, &events);
        assert!(here.files.is_none() && here.words.ends_with("What is this?"));
        // A device that takes no files gets the words.
        let old = Look {
            files: Some(false),
            ..away
        };
        assert!(typed(&mut screen(true), &old, &events).files.is_none());
        for other in ["show-1.png", "/tmp/a.png", "What is this?", ""] {
            assert_eq!(clipboard::shown_picture(other), None);
        }
    }

    #[test]
    fn paths_follow_their_words_on_one_line() {
        let mut files = Files {
            paths: vec!["/tmp/my file.png".into(), "/tmp/b.txt".into()],
            words: " Read\nthese \x1b ".into(),
            pasted: false,
        };
        let line = files.line().unwrap();
        assert_eq!(line, "Read these \"/tmp/my file.png\" /tmp/b.txt ");
        files.words.clear();
        files.pasted = true;
        let line = files.line().unwrap();
        assert_eq!(line, "\"/tmp/my file.png\" /tmp/b.txt");
        files.paths.push("/tmp/a\nb".into());
        assert!(files.line().is_err());
    }

    #[test]
    fn ctrl_v_belongs_to_a_program_on_this_linux_computer() {
        let ctrl = egui::Modifiers::CTRL;
        assert!(program_pastes(true, false, ctrl));
        assert!(!program_pastes(true, false, ctrl | egui::Modifiers::SHIFT));
        assert!(!program_pastes(true, true, ctrl));
        assert!(!program_pastes(false, false, ctrl));
    }

    #[test]
    fn a_sign_in_that_returns_to_the_server_explains_itself() {
        let page = "https://auth.openai.com/oauth/authorize?client_id=a&redirect_uri=";
        let back = "http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback";
        assert!(answers_there(&format!("{page}{back}")));
        let elsewhere = "https%3A%2F%2Fexample.test%2Fauth%2Fcallback";
        assert!(!answers_there(&format!("{page}{elsewhere}")));
        assert!(!answers_there("https://example.test/"));
    }

    #[test]
    fn a_note_about_work_ends_with_the_work() {
        let mut screen = Screen::default();
        screen.told("The queue is full. Try again.");
        screen.progress_over();
        let note = screen.note.as_ref().unwrap();
        assert_eq!(
            (note.title.as_str(), note.text.as_str()),
            ("The queue is full.", "Try again.")
        );
        screen.progress("Uploading files…", "Wait.");
        assert!(screen.note.as_ref().unwrap().until.is_none());
        screen.progress_over();
        assert!(screen.note.is_none());
        screen.told("Update Togle.");
        assert_eq!(screen.note.unwrap().title, "Update Togle.");
    }
}
