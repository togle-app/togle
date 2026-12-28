//! The whole window beside a host with made-up work. It opens every page, uses
//! its controls and saves pictures of it. Nothing of the person who runs it is
//! read or changed:
//! `TOGLE_TOUR=<folder> TOGLE_NATIVE_DEV_DATA=<empty folder> cargo test
//! -p togle-native-terminal --bins --features window -- --ignored tour`
mod accounts;
mod automation;
mod busy;
mod calendar;
mod damage;
mod earlier;
mod ending;
mod failing;
mod far_shells;
mod focus;
mod frame;
mod geni;
mod goals;
mod host;
mod inbox;
mod keys;
mod looks;
mod notices;
mod overview;
mod plans;
mod ports;
mod profiles;
mod recover;
mod sample;
mod settings;
mod starts;
#[path = "../../examples/astra/studio.rs"]
mod studio;
mod tasks;
mod team;
mod tree;
mod watch;

use super::{Launcher, Page};
use eframe::{
    App,
    egui::{
        Context, Event, Key, Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect, Theme,
        Vec2, ViewportCommand, ViewportEvent, ViewportId,
        accesskit::{Action, ActionRequest, Node, NodeId},
        vec2,
    },
    egui_wgpu::Renderer,
};
use host::Host;
pub(crate) use host::listen;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use studio::Studio;

/// How long the window rests between two frames.
const FRAME: Duration = Duration::from_millis(25);

struct Tour {
    window: Launcher,
    frame: eframe::Frame,
    ctx: Context,
    studio: Studio,
    renderer: Renderer,
    size: Vec2,
    began: Instant,
    nodes: Vec<(NodeId, Node)>,
    /// What the window last put on the clipboard.
    copied: Option<String>,
    /// Someone presses the cross of the window in the next frame.
    crossed: bool,
    /// The window asked the system to close it.
    closed: bool,
    host: Host,
}

impl Tour {
    /// None unless someone asks for the tour and gives it a home of its own.
    fn begin() -> Option<Self> {
        Self::beside(sample::Work::new())
    }

    fn beside(work: sample::Work) -> Option<Self> {
        let folder = PathBuf::from(std::env::var_os("TOGLE_TOUR")?);
        let home = std::env::var_os("TOGLE_NATIVE_DEV_DATA").map(PathBuf::from)?;
        std::fs::create_dir_all(&folder).unwrap();
        // An earlier tour leaves the width of its sidebar and the like.
        for file in std::fs::read_dir(&home).into_iter().flatten().flatten() {
            if file.path().is_file() {
                // Another tour can be faster.
                let _ = std::fs::remove_file(file.path());
            }
        }
        let host = Host::start(work);
        let library = std::env::var_os("TOGLE_GHOSTTY_VT").map(PathBuf::from);
        let window = Launcher::connect(library.unwrap_or_default(), host.endpoint.clone(), None);
        let mut window = window.unwrap();
        // Tours that run together would find each other's questions.
        static TOURS: AtomicUsize = AtomicUsize::new(0);
        let tour = TOURS.fetch_add(1, Ordering::Relaxed);
        let chats = home.join(format!("chats-{tour}"));
        let _ = std::fs::remove_dir_all(&chats);
        std::fs::create_dir_all(&chats).unwrap();
        window.geni.areas.keep_in(chats);
        let ctx = Context::default();
        ctx.enable_accesskit();
        togle_native_terminal::theme::apply_desktop(&ctx);
        ctx.set_theme(Theme::Dark);
        let studio = Studio::new(&folder, Vec::new());
        Some(Self {
            window,
            frame: eframe::Frame::_new_kittest(),
            ctx,
            renderer: studio.renderer(),
            studio,
            size: vec2(1440., 900.),
            began: Instant::now(),
            nodes: Vec::new(),
            copied: None,
            crossed: false,
            closed: false,
            host,
        })
    }

    fn frame(&mut self, events: Vec<Event>) -> eframe::egui::FullOutput {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.began.elapsed().as_secs_f64()),
            focused: true,
            events,
            ..Default::default()
        };
        if std::mem::take(&mut self.crossed) {
            let window = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
            window.events.push(ViewportEvent::Close);
        }
        self.window.raw_input_hook(&self.ctx, &mut input);
        let (window, frame) = (&mut self.window, &mut self.frame);
        let output = self.ctx.run(input, |ctx| window.update(ctx, frame));
        self.studio.take(&mut self.renderer, &output);
        let window = &output.viewport_output[&ViewportId::ROOT];
        self.closed |= window.commands.contains(&ViewportCommand::Close);
        for command in &output.platform_output.commands {
            if let OutputCommand::CopyText(text) = command {
                self.copied = Some(text.clone());
            }
        }
        if let Some(update) = &output.platform_output.accesskit_update {
            // The program would end here while a screen reader listens.
            let there = update.nodes.iter().any(|(id, _)| *id == update.focus);
            assert!(
                there,
                "the focus is on {:?}, which isn't there",
                update.focus
            );
            self.nodes.clone_from(&update.nodes);
        }
        output
    }

    /// Lets the window run for a while, as it does before someone looks.
    fn rest(&mut self, time: f32) {
        let end = Instant::now() + Duration::from_secs_f32(time);
        while Instant::now() < end {
            self.frame(Vec::new());
            std::thread::sleep(FRAME);
        }
    }

    fn texts(&self) -> Vec<String> {
        let texts = self.nodes.iter();
        texts
            .flat_map(|(_, node)| [node.label().or_else(|| node.value()), node.description()])
            .flatten()
            .map(str::to_owned)
            .collect()
    }

    /// Waits until these words are on the screen.
    #[track_caller]
    fn see(&mut self, words: &str) {
        let end = Instant::now() + Duration::from_secs(8);
        while !self.texts().iter().any(|text| text.contains(words)) {
            let texts = self.texts();
            assert!(Instant::now() < end, "“{words}” is not there: {texts:#?}");
            self.rest(0.1);
        }
    }

    /// Waits until this is so, however long the host and the window take.
    #[track_caller]
    fn until(&mut self, what: &str, so: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !so(self) {
            let texts = self.texts();
            assert!(Instant::now() < end, "not yet: {what}. {texts:#?}");
            self.rest(0.1);
        }
    }

    /// Presses the control whose name starts with these words.
    #[track_caller]
    fn press(&mut self, name: &str) {
        let end = Instant::now() + Duration::from_secs(8);
        let target = loop {
            let offers = |node: &Node| node.supports_action(Action::Click) && !node.is_disabled();
            let named = |node: &Node| node.label().is_some_and(|label| label.starts_with(name));
            let mut nodes = self.nodes.iter();
            if let Some((id, _)) = nodes.find(|(_, node)| offers(node) && named(node)) {
                break *id;
            }
            let texts = self.texts();
            assert!(
                Instant::now() < end,
                "“{name}” can’t be pressed: {texts:#?}"
            );
            self.rest(0.1);
        };
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target,
            data: None,
        })]);
        self.rest(0.4);
    }

    #[allow(dead_code)]
    fn click(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), button(true)]);
        self.frame(vec![button(false)]);
        self.rest(0.3);
    }

    #[allow(dead_code)]
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.rest(0.2);
    }

    /// Saves the window in both themes.
    fn picture(&mut self, name: &str) {
        for (theme, mode) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
            self.ctx.set_theme(theme);
            self.rest(0.2);
            let output = self.frame(Vec::new());
            let size = [self.size.x, self.size.y];
            let name = format!("{name}-{mode}");
            self.studio
                .keep(&mut self.renderer, &self.ctx, output, (&name, size));
        }
    }

    fn open(&mut self, page: Page) {
        self.window.page = page;
        self.rest(1.);
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_wide_window() {
    pictures([1440., 900.], "wide");
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_narrow_window() {
    pictures([700., 900.], "narrow");
}

fn pictures(size: [f32; 2], look: &str) {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.size = size.into();
    tour.rest(1.5);
    for (page, name) in [
        (Page::Today, "today"),
        (Page::Devices, "devices"),
        (Page::Tasks, "tasks"),
        (Page::Inbox, "inbox"),
        (Page::Meetings, "calendar"),
        (Page::AiConnection, "settings"),
    ] {
        tour.open(page);
        tour.picture(&format!("{name}-{look}"));
    }
    let unknown = tour.host.unknown();
    println!("not answered: {unknown:?}");
}

/// An agent asks something, and the answer goes back to it from Today.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_answers_a_question_from_today() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.see("Review the welcome screen");
    tour.press("First-time visitors");
    let asked = tour.host.asked("codex_answer");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("First-time visitors"), "{asked:?}");
}

/// The terminal says that its agent waits for an answer. The task of the agent
/// has the choices.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_a_question_from_the_terminal() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.open(Page::Agents);
    let place = super::computers::Place::Local(12);
    tour.window.enter_place(&tour.ctx.clone(), place);
    tour.see("The agent needs an answer before it can continue.");
    assert!(!tour.mentions("Returning users"), "{:#?}", tour.texts());
    tour.picture("session-question");
    tour.press("Open question");
    tour.see("Review the welcome screen");
    tour.see("Returning users");
    tour.see("Reply to task");
}

/// A command turns its letters around with a sign that nobody sees. Today
/// takes no yes for it. The session names the sign and lets the person decide.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_a_command_with_a_hidden_sign() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let work = tour.host.work.clone();
    let waits = || {
        let mut work = work.lock().unwrap();
        work.team.waits_with("rm notes-\u{202e}txt.exe");
    };
    waits();
    tour.open(Page::Today);
    tour.see("Review the welcome screen");
    let why = togle_session::whole::Unseen::Hidden.words();
    tour.see(why);
    tour.see("It wants to run a command.");
    let offers = |tour: &Tour, name: &str| tour.texts().iter().any(|text| text == name);
    assert!(offers(&tour, "Open session") && offers(&tour, "Refuse"));
    assert!(!offers(&tour, "Approve") && !tour.mentions("txt.exe"));
    tour.picture("today-hidden-sign");

    tour.press("Open session");
    tour.see("The agent needs permission for one command.");
    assert!(!tour.mentions("Approve once"), "{:#?}", tour.texts());
    tour.press("Review command");
    tour.see(togle_session::whole::HIDES);
    tour.see("rm notes-[U+202E right-to-left override]txt.exe");
    tour.picture("session-hidden-sign");
    tour.press("Approve once");
    tour.rest(1.);
    let decided = tour.host.asked("codex_decide");
    assert_eq!(decided.len(), 1, "{decided:?}");
    assert!(decided[0].contains("\"allow\":true"), "{decided:?}");

    waits();
    tour.open(Page::Today);
    tour.see(why);
    tour.press("Refuse");
    tour.rest(1.);
    let decided = tour.host.asked("codex_decide");
    assert_eq!(decided.len(), 2, "{decided:?}");
    assert!(decided[1].contains("\"allow\":false"), "{decided:?}");
}
