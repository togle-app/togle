//! The whole phone app beside made-up computers. It opens every page, uses its
//! controls and saves pictures. No account and no device is involved.
mod accounts;
mod calendar;
mod checks;
mod earlier;
mod failing;
mod first_use;
mod geni;
mod geni_computers;
mod inbox;
mod pairing;
mod sample;
mod sessions;
mod settings;
mod shells;
#[path = "../../../terminal/examples/astra/studio.rs"]
mod studio;
mod tasks;
mod team;
mod today;

use super::{Operation, Phone, Update, network};
use anyhow::{Result, anyhow};
use eframe::{
    App,
    egui::{
        Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Theme, Vec2,
        ViewportId, ViewportInfo,
        accesskit::{Action, ActionRequest, Node, NodeId},
        vec2,
    },
    egui_wgpu::Renderer,
};
use sample::{Stage, Work};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use studio::Studio;
use winit::platform::android::activity::AndroidApp;

/// How long the app rests between two frames.
const FRAME: Duration = Duration::from_millis(25);
/// The page of the design, below a status bar.
const SIZE: Vec2 = vec2(390., 844. + BAR);
const BAR: f32 = 24.;

type World = Arc<Mutex<Work>>;

/// The computers of every phone that is on a tour, by its folder.
static WORLDS: Mutex<BTreeMap<PathBuf, World>> = Mutex::new(BTreeMap::new());

fn world(store: &Path) -> Option<World> {
    WORLDS.lock().unwrap().get(store).cloned()
}

/// Whether made-up computers answer this phone.
pub(super) fn on(store: &Path) -> bool {
    world(store).is_some()
}

pub(super) fn answer(store: &Path, operation: Operation) -> Result<Update> {
    let world = world(store).ok_or_else(|| anyhow!("This phone is on no tour."))?;
    // A real computer is not faster either.
    std::thread::sleep(Duration::from_millis(15));
    let mut work = world.lock().unwrap();
    work.answer(operation)
}

/// Made-up computers for one phone, and the folder where it keeps its records.
fn computers(stage: Stage) -> (tempfile::TempDir, PathBuf, World) {
    let folder = tempfile::tempdir().unwrap();
    let store = folder.path().join("devices");
    let work = World::new(Mutex::new(Work::new(stage, store.clone())));
    // Held any longer, the lock keeps the computers of every other phone from
    // answering while this one gets its painter.
    WORLDS.lock().unwrap().insert(store.clone(), work.clone());
    (folder, store, work)
}

struct Tour {
    phone: Phone,
    frame: eframe::Frame,
    android: AndroidApp,
    ctx: Context,
    studio: Studio,
    renderer: Renderer,
    size: Vec2,
    began: Instant,
    nodes: Vec<(NodeId, Node)>,
    work: World,
    store: PathBuf,
    _folder: tempfile::TempDir,
}

impl Drop for Tour {
    fn drop(&mut self) {
        WORLDS.lock().unwrap().remove(&self.store);
    }
}

impl Tour {
    /// None unless someone asks for the tour.
    fn begin() -> Option<Self> {
        Self::begin_at(Stage::Ready)
    }

    fn begin_at(stage: Stage) -> Option<Self> {
        let pictures = PathBuf::from(std::env::var_os("TOGLE_TOUR")?);
        std::fs::create_dir_all(&pictures).unwrap();
        let (folder, store, work) = computers(stage);
        let android = AndroidApp::made_up(folder.path().to_owned());
        let ctx = Context::default();
        ctx.enable_accesskit();
        ctx.set_theme(Theme::Dark);
        togle_native_terminal::theme::apply(&ctx);
        let studio = Studio::new(&pictures, Vec::new());
        Some(Self {
            android,
            frame: eframe::Frame::_new_kittest(),
            renderer: studio.renderer(),
            studio,
            size: SIZE,
            began: Instant::now(),
            nodes: Vec::new(),
            work,
            store: store.clone(),
            _folder: folder,
            phone: Phone::restore(store, AndroidApp::default()),
            ctx,
        })
        .inspect(|tour| tour.show(Theme::Dark))
    }

    /// Android stops the app, and someone opens it again.
    fn restart(&mut self) {
        self.phone = Phone::restore(self.store.clone(), AndroidApp::default());
        self.show(Theme::Dark);
    }

    fn show(&self, theme: Theme) {
        self.phone.android.set_dark(theme == Theme::Dark);
        self.android.set_dark(theme == Theme::Dark);
    }

    fn frame(&mut self, events: Vec<Event>) -> eframe::egui::FullOutput {
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let viewport = ViewportInfo {
            native_pixels_per_point: Some(1.),
            inner_rect: Some(screen),
            ..Default::default()
        };
        let mut input = RawInput {
            viewports: std::iter::once((ViewportId::ROOT, viewport)).collect(),
            screen_rect: Some(screen),
            time: Some(self.began.elapsed().as_secs_f64()),
            focused: true,
            events,
            ..Default::default()
        };
        self.phone.raw_input_hook(&self.ctx, &mut input);
        let (phone, frame) = (&mut self.phone, &mut self.frame);
        let output = self.ctx.run(input, |ctx| phone.update(ctx, frame));
        self.studio.take(&mut self.renderer, &output);
        if let Some(update) = &output.platform_output.accesskit_update {
            self.nodes.clone_from(&update.nodes);
        }
        output
    }

    /// Lets the app run for a while, as it does before someone looks.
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

    /// Puts the cursor into this field.
    #[track_caller]
    fn focus(&mut self, name: &str) {
        let field = self
            .nodes
            .iter()
            .find(|(_, node)| node.supports_action(Action::Focus) && node.label() == Some(name));
        let target = field.expect("the field").0;
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target,
            data: None,
        })]);
        self.rest(0.2);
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
    fn tap(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), button(true)]);
        self.frame(vec![button(false), Event::PointerGone]);
        self.rest(0.3);
    }

    #[allow(dead_code)]
    fn write(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
        self.rest(0.2);
    }

    #[allow(dead_code)]
    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.rest(0.2);
    }

    /// Saves the phone in both themes.
    fn picture(&mut self, name: &str) {
        for (theme, mode) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
            self.show(theme);
            self.rest(0.2);
            let output = self.frame(Vec::new());
            let size = [self.size.x, self.size.y];
            let name = format!("{name}-{mode}");
            self.studio
                .keep(&mut self.renderer, &self.ctx, output, (&name, size));
        }
    }

    /// The colors at two places of a picture, first the light and then the
    /// dark one.
    fn colors(&mut self, name: &str, places: [[u32; 2]; 2]) -> [[[u8; 4]; 2]; 2] {
        self.picture(name);
        let folder = PathBuf::from(std::env::var_os("TOGLE_TOUR").unwrap());
        let pictures = ["light", "dark"].map(|mode| {
            let file = folder.join(format!("{name}-{mode}.png"));
            image::open(file).unwrap().to_rgba8()
        });
        places.map(|[x, y]| pictures.each_ref().map(|picture| picture.get_pixel(x, y).0))
    }

    /// Waits until these words are not on the screen any more.
    #[track_caller]
    fn gone(&mut self, words: &str) {
        let end = Instant::now() + Duration::from_secs(8);
        while self.texts().iter().any(|text| text.contains(words)) {
            assert!(Instant::now() < end, "“{words}” is still there");
            self.rest(0.1);
        }
    }

    /// Waits until a computer got more than `before` requests of this kind,
    /// for as long as the app may take to ask, and returns all of them.
    #[track_caller]
    fn asks(&mut self, kind: &str, before: usize, every: Duration) -> Vec<String> {
        let end = Instant::now() + every + Duration::from_secs(8);
        loop {
            let asked = self.asked(kind);
            if asked.len() > before {
                return asked;
            }
            assert!(Instant::now() < end, "nobody asked “{kind}”: {asked:#?}");
            self.rest(0.1);
        }
    }

    /// Every request of this kind that reached a computer.
    fn asked(&self, kind: &str) -> Vec<String> {
        let work = self.work.lock().unwrap();
        let asked = work.asked.iter().filter(|line| line.starts_with(kind));
        asked.cloned().collect()
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_all_pages() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.picture("today");
    for (place, name) in [
        ("Browse sessions", "sessions"),
        ("Tasks", "tasks"),
        ("Inbox", "inbox"),
        ("Calendar", "calendar"),
        ("Today", "today-again"),
        ("Devices", "devices"),
    ] {
        tour.press(place);
        tour.rest(1.);
        tour.picture(name);
    }
    network::set(false);
    tour.see("Reconnect phone");
    tour.picture("offline");
    network::set(true);
    tour.press("Agent usage");
    tour.rest(1.);
    tour.see("Usage & reserve");
    let work = tour.work.lock().unwrap();
    println!("not answered: {:?}", work.unknown);
}
