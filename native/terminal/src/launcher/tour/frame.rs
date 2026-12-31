//! What the made-up host says about the frame of the window, and steps through
//! it: the navigation, the edge of the sidebar, Jump to, the keys and the
//! settings, in a wide window, in a smaller one and in a narrow one.
use super::{super::person::Someone, Page, Tour, sample::Work};
use crate::launcher::computers::Place;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit, pos2, vec2};
use serde_json::Value;

/// The widths of the sidebar: its usual one, the least one with names, and the
/// one with nothing but icons.
const USUAL: f32 = 246.;
const NAMES: f32 = 200.;
const ICONS: f32 = 62.;

/// Comes before the answers that all areas share.
pub fn answer(_work: &mut Work, _name: &str, _action: &Value) -> Option<Value> {
    None
}

const PAGES: [(&str, Page, Key); 7] = [
    ("Today", Page::Today, Key::Num1),
    ("Tasks", Page::Tasks, Key::Num2),
    ("Sessions", Page::Sessions, Key::Num3),
    ("Inbox", Page::Inbox, Key::Num4),
    ("Calendar", Page::Meetings, Key::Num5),
    ("Devices", Page::Devices, Key::Num6),
    ("Teams", Page::Teams, Key::Num7),
];

impl Tour {
    /// The window in this size, with a made-up person.
    fn frame_of(width: f32, height: f32) -> Option<Self> {
        let mut tour = Self::begin()?;
        tour.window.around.person = Someone::named("Alex Morgan");
        tour.size = vec2(width, height);
        tour.rest(1.5);
        Some(tour)
    }

    fn sidebar(&self) -> f32 {
        self.window.sides(&self.ctx).sidebar
    }

    fn shows(&self, name: &str) -> bool {
        self.texts().iter().any(|text| text.starts_with(name))
    }

    fn write(&mut self, words: &str) {
        self.frame(vec![Event::Text(words.to_owned())]);
        self.rest(0.2);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![button(from, true)]);
        for step in 1..=8 {
            let at = from + (to - from) * (step as f32 / 8.);
            self.frame(vec![Event::PointerMoved(at)]);
        }
        self.frame(vec![button(to, false)]);
        self.rest(0.3);
    }

    /// Nothing has the keyboard.
    fn free_the_keyboard(&mut self) {
        let ctx = self.ctx.clone();
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        self.rest(0.1);
    }

    /// Presses a place of the navigation: at the top left of a wide window, at
    /// the bottom of a narrow one.
    fn go_to(&mut self, name: &str) {
        let scale = f64::from(self.ctx.pixels_per_point());
        let size = self.size;
        let ours = |place: &accesskit::Rect| {
            let (x, y) = (place.x0 / scale, place.y0 / scale);
            if size.x < 740. {
                y > f64::from(size.y) - 63.
            } else {
                x < f64::from(ICONS) && y < 300.
            }
        };
        let found = self.nodes.iter().find_map(|(_, node)| {
            let place = node.bounds().filter(ours)?;
            let named = node.label().is_some_and(|label| label.starts_with(name));
            (named && node.supports_action(accesskit::Action::Click)).then_some(place)
        });
        let place = found.unwrap_or_else(|| panic!("no {name}: {:#?}", self.texts()));
        let middle = |from: f64, to: f64| ((from + to) / 2. / scale) as f32;
        self.click(pos2(middle(place.x0, place.x1), middle(place.y0, place.y1)));
    }

    /// Goes to every page, by its place in the navigation and by its keys. The
    /// sessions are below the navigation, and a narrow window has Devices on
    /// Today.
    fn walk(&mut self, look: &str) {
        assert_eq!(self.window.page, Page::Today, "Today comes first");
        let narrow = self.size.x < 740.;
        for (name, page, key) in PAGES {
            if page == Page::Sessions || narrow && page == Page::Devices {
                self.free_the_keyboard();
                self.key(key, Modifiers::ALT);
            } else {
                self.go_to(name);
            }
            assert_eq!(self.window.page, page, "{name}");
            self.rest(0.8);
            self.picture(&format!("frame-{}-{look}", name.to_lowercase()));
            // A Geni session covers the navigation of a narrow window.
            if narrow && self.shows("Back to list") {
                self.press("Back to list");
                self.rest(0.5);
            }
        }
        self.free_the_keyboard();
        for (name, page, key) in PAGES {
            self.key(key, Modifiers::ALT);
            assert_eq!(self.window.page, page, "the keys of {name}");
            self.free_the_keyboard();
        }
    }

    /// Finds things with Jump to and asks Geni what it does not find.
    fn jump_around(&mut self, look: &str) {
        self.key(Key::K, Modifiers::COMMAND);
        self.see("Agent usage");
        self.picture(&format!("frame-jump-{look}"));
        self.key(Key::Escape, Modifiers::NONE);
        assert!(self.window.jump.is_none(), "Escape closes it");
        self.free_the_keyboard();
        self.write("/");
        self.write("open inbox");
        self.key(Key::Enter, Modifiers::NONE);
        assert!(self.window.jump.is_none());
        assert_eq!(self.window.page, Page::Inbox);
        self.press("Search and commands");
        self.write("new terminal");
        self.key(Key::Enter, Modifiers::NONE);
        self.see("New session");
        self.key(Key::Escape, Modifiers::NONE);
        self.press("Search and commands");
        self.write("Tokyo, Berlin or Paris?");
        self.see("Ask Geni about");
        self.key(Key::Enter, Modifiers::NONE);
        assert!(self.window.geni.open, "Geni gets the question");
        self.free_the_keyboard();
        self.key(Key::G, Modifiers::ALT);
        assert!(!self.window.geni.open);
    }

    /// The settings lie over the page and leave it as it was.
    fn settle(&mut self) {
        self.go_to("Tasks");
        self.window.show_preferences(&self.ctx.clone());
        self.rest(0.5);
        assert_eq!(self.window.page, Page::AiConnection);
        assert_eq!(self.window.in_view(), Page::Tasks);
        self.window.leave_settings();
        self.rest(0.3);
        assert_eq!(self.window.page, Page::Tasks);
    }

    /// A Geni session lies over the page until someone closes it.
    fn look_into_a_lead(&mut self) {
        let lead = || Place::Local(11);
        self.go_to("Tasks");
        let ctx = self.ctx.clone();
        self.window.open_lead(&ctx, lead());
        self.rest(0.5);
        assert_eq!(self.window.over(), Some(&lead()));
        assert_eq!(self.window.page, Page::Tasks, "the page stays below it");
        self.free_the_keyboard();
        self.key(Key::Escape, Modifiers::NONE);
        assert_eq!(self.window.over(), None);
        assert_eq!(self.window.page, Page::Tasks);
        // Another page closes it as well.
        self.window.open_lead(&ctx, lead());
        self.rest(0.3);
        if self.size.x < 740. {
            // The sheet covers the bottom bar. The window's shortcuts still
            // navigate away from it, even when there is no visible tab.
            self.see("Close Geni session");
            self.free_the_keyboard();
            self.key(Key::Num4, Modifiers::ALT);
        } else {
            self.go_to("Inbox");
        }
        assert_eq!((self.window.over(), self.window.page), (None, Page::Inbox));
        // The session takes the panel of Ask Geni, which comes back after it.
        self.window.geni.open = true;
        self.rest(0.3);
        self.window.open_lead(&ctx, lead());
        self.rest(0.3);
        assert!(!self.window.geni.open);
        self.window.close_over(&ctx);
        self.rest(0.3);
        assert!(self.window.geni.open);
        self.window.geni.open = false;
        self.rest(0.3);
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_the_frame_in_a_wide_window() {
    let Some(mut tour) = Tour::frame_of(1440., 900.) else {
        return;
    };
    tour.walk("wide");
    tour.jump_around("wide");
    tour.settle();
    tour.look_into_a_lead();

    // The edge of the sidebar follows the pointer.
    tour.go_to("Tasks");
    assert_eq!(tour.sidebar(), USUAL);
    let edge = |width: f32| pos2(width, 500.);
    tour.drag(edge(USUAL), edge(310.));
    assert_eq!(tour.sidebar(), 310.);
    tour.picture("frame-edge-wide");
    tour.drag(edge(310.), edge(90.));
    assert_eq!(tour.sidebar(), ICONS);
    tour.picture("frame-icons-wide");
    tour.drag(edge(ICONS), edge(150.));
    assert_eq!(tour.sidebar(), NAMES);
    let places = [edge(NAMES), edge(NAMES)];
    for pos in places {
        for pressed in [true, false] {
            tour.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
    }
    tour.rest(0.3);
    assert_eq!(tour.sidebar(), USUAL, "a double click brings the usual one");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_the_frame_in_a_smaller_window() {
    let Some(mut tour) = Tour::frame_of(1180., 760.) else {
        return;
    };
    tour.walk("smaller");
    tour.jump_around("smaller");
    tour.settle();
    tour.look_into_a_lead();
    // Geni beside the page leaves the names at their narrowest.
    tour.go_to("Tasks");
    assert_eq!(tour.sidebar(), USUAL);
    tour.free_the_keyboard();
    tour.key(Key::G, Modifiers::ALT);
    assert!(tour.window.geni.open);
    assert_eq!(tour.sidebar(), NAMES);
    tour.picture("frame-geni-smaller");
    tour.key(Key::G, Modifiers::ALT);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_of_the_frame_in_a_narrow_window() {
    let Some(mut tour) = Tour::frame_of(700., 900.) else {
        return;
    };
    tour.walk("narrow");
    tour.jump_around("narrow");
    tour.settle();
    tour.look_into_a_lead();
    // Geni has the whole window there, without the navigation below it.
    tour.go_to("Tasks");
    tour.free_the_keyboard();
    tour.key(Key::G, Modifiers::ALT);
    assert!(!tour.shows("Calendar"), "{:#?}", tour.texts());
    tour.picture("frame-geni-narrow");
    tour.key(Key::Escape, Modifiers::NONE);
    assert!(!tour.window.geni.open);
    assert!(tour.shows("Calendar"));
}
