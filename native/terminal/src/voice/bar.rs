//! How the voice bar behaves on the desktop: when it opens under the pointer,
//! when it rests again, and where it stands.
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use togle_native_terminal::ui::voice_bar::{BAR_ROOM, BarPhase, BarView};

/// A pointer that only passes by does not open the bar.
const OPEN_AFTER: Duration = Duration::from_millis(500);
const CLOSE_AFTER: Duration = Duration::from_millis(240);
const DONE_RESTS: Duration = Duration::from_millis(1_800);
const COPIED_RESTS: Duration = Duration::from_millis(3_500);
/// Between the bar and the lower edge of the screen.
const FOOT: f32 = 12.;

/// Where the person put the bar: a screen and a share of its free area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub screen: String,
    pub x: f32,
    pub y: f32,
}

impl Place {
    pub fn valid(&self) -> bool {
        (0. ..=1.).contains(&self.x) && (0. ..=1.).contains(&self.y)
    }

    /// The place of a bar whose foot is at `foot`.
    pub fn of(screen: &str, area: Rect, foot: Pos2) -> Self {
        let share = (foot - area.min) / area.size();
        Self {
            screen: screen.into(),
            x: share.x.clamp(0., 1.),
            y: share.y.clamp(0., 1.),
        }
    }
}

/// The surface of the bar on a screen with this free area. `scale` turns the
/// design's points into the screen's pixels.
pub fn surface(area: Rect, place: Option<&Place>, scale: f32) -> Rect {
    let size = BAR_ROOM * scale;
    let foot = match place {
        Some(place) => area.min + area.size() * vec2(place.x, place.y),
        None => pos2(area.center().x, area.bottom() - FOOT * scale),
    };
    inside(
        area,
        Rect::from_min_size(foot - vec2(size.x / 2., size.y), size),
    )
}

/// The same size, moved until it is on the screen.
pub fn inside(area: Rect, rect: Rect) -> Rect {
    let least = area.min;
    let most = (area.max - rect.size()).max(least);
    Rect::from_min_size(rect.min.clamp(least, most).round(), rect.size())
}

pub struct Bar {
    /// Kept on screen between dictations.
    keep: bool,
    view: BarView,
    /// Changes with every dictation and every step of one.
    step: (u64, BarPhase),
    resting: bool,
    rest_at: Option<Instant>,
    open: bool,
    open_at: Option<Instant>,
    close_at: Option<Instant>,
    /// The person closed it. It opens again after the pointer was away.
    must_leave: bool,
    /// Where the pointer was when the step changed. A pointer that has not
    /// moved since did not ask for anything.
    pointer_then: Option<Pos2>,
    pub dragging: bool,
}

impl Bar {
    pub fn new(keep: bool) -> Self {
        Self {
            keep,
            view: BarView::default(),
            step: (0, BarPhase::Idle),
            resting: false,
            rest_at: None,
            open: false,
            open_at: None,
            close_at: None,
            must_leave: false,
            pointer_then: None,
            dragging: false,
        }
    }

    pub fn keep(&mut self, keep: bool, pointer: Pos2) {
        if keep && !self.keep {
            self.pointer_then = Some(pointer);
            self.open_at = None;
        }
        self.keep = keep;
    }

    /// `dictation` tells one dictation from the next.
    pub fn update(&mut self, view: BarView, dictation: u64, pointer: Pos2, now: Instant) {
        let step = (dictation, view.phase);
        if step != self.step {
            if view.phase == BarPhase::Idle {
                self.fold();
            }
            self.open_at = None;
            if !self.open {
                self.pointer_then = Some(pointer);
            }
            self.resting = false;
            self.rest_at = match view.phase {
                BarPhase::Done => Some(now + DONE_RESTS),
                BarPhase::Ready if view.copied => Some(now + COPIED_RESTS),
                _ => None,
            };
            self.step = step;
        }
        self.view = view;
    }

    fn waits(&self) -> bool {
        self.view.phase == BarPhase::Ready && self.view.copied
    }

    /// What is drawn now. A result that was seen steps back, and the bar
    /// looks as it does at rest.
    pub fn shown(&self) -> BarView {
        if !self.resting || self.open && self.waits() {
            return self.view.clone();
        }
        BarView {
            phase: BarPhase::Idle,
            waiting: self.waits(),
            ..self.view.clone()
        }
    }

    pub fn visible(&self) -> bool {
        let shown = self.shown();
        self.keep || shown.phase != BarPhase::Idle || shown.waiting
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opened with a press.
    pub fn unfold(&mut self) {
        if self.visible() && !self.dragging {
            self.open = true;
            self.must_leave = false;
            self.open_at = None;
            self.close_at = None;
        }
    }

    pub fn fold(&mut self) {
        self.open = false;
        self.must_leave = true;
        self.pointer_then = None;
        self.open_at = None;
        self.close_at = None;
    }

    /// The room in which the pointer counts, from the foot of the bar.
    pub fn room(&self) -> Vec2 {
        self.shown().size(self.open)
    }

    /// `pointer` is in points on the surface.
    pub fn over(&self, pointer: Pos2) -> bool {
        let room = self.room();
        let corner = pos2((BAR_ROOM.x - room.x) / 2., BAR_ROOM.y - room.y);
        Rect::from_min_size(corner, room).contains(pointer)
    }

    pub fn pointer(&mut self, over: bool, pointer: Pos2, now: Instant) {
        if self.dragging {
            return;
        }
        if !over {
            self.open_at = None;
            self.must_leave = false;
            self.pointer_then = None;
            if self.open && self.close_at.is_none() {
                self.close_at = Some(now + CLOSE_AFTER);
            }
            return;
        }
        self.close_at = None;
        let still = self
            .pointer_then
            .is_some_and(|then| then.distance(pointer) < 3.);
        if !self.open && !self.must_leave && !still && self.open_at.is_none() {
            self.open_at = Some(now + OPEN_AFTER);
        }
    }

    /// Whether the pointer has to be watched: Windows says when it comes, but
    /// not always when it goes.
    pub fn watches(&self) -> bool {
        self.open || self.open_at.is_some() || self.dragging
    }

    /// Returns whether something changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        let due = |at: &mut Option<Instant>| at.take_if(|at| *at <= now).is_some();
        let mut changed = false;
        if due(&mut self.open_at) {
            self.open = true;
            changed = true;
        }
        if due(&mut self.close_at) {
            self.open = false;
            changed = true;
        }
        if due(&mut self.rest_at) {
            self.resting = true;
            changed = true;
        }
        changed
    }

    pub fn next(&self) -> Option<Instant> {
        let times = [self.open_at, self.close_at, self.rest_at];
        times.into_iter().flatten().min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(phase: BarPhase) -> BarView {
        BarView {
            phase,
            ..BarView::default()
        }
    }

    const AWAY: Pos2 = pos2(0., 0.);
    const ON: Pos2 = pos2(176., 255.);

    #[test]
    fn it_opens_under_a_resting_pointer_and_closes_after_it() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut bar = Bar::new(true);
        assert!(bar.visible() && bar.over(ON) && !bar.over(AWAY));
        bar.pointer(true, ON, start);
        assert_eq!(bar.next(), Some(at(500)));
        assert!(!bar.tick(at(400)));
        assert!(bar.tick(at(500)) && bar.is_open());
        // The open bar has more room, so its buttons are inside it.
        assert!(bar.over(pos2(290., 200.)));
        bar.pointer(false, AWAY, at(600));
        bar.pointer(true, ON, at(700));
        assert!(!bar.tick(at(2_000)));
        bar.pointer(false, AWAY, at(2_100));
        assert!(bar.tick(at(2_340)) && !bar.is_open());
        // Closed with a press: it stays closed until the pointer was away.
        bar.unfold();
        bar.fold();
        bar.pointer(true, ON, at(3_000));
        assert!(!bar.watches());
        bar.pointer(false, AWAY, at(3_100));
        bar.pointer(true, ON, at(3_200));
        assert!(bar.watches());
    }

    #[test]
    fn a_pointer_that_does_not_move_opens_nothing_when_the_step_changes() {
        let now = Instant::now();
        let mut bar = Bar::new(true);
        bar.update(view(BarPhase::Listening), 1, ON, now);
        bar.pointer(true, ON, now);
        assert!(!bar.watches());
        bar.pointer(true, ON + vec2(5., 0.), now);
        assert!(bar.watches());
    }

    #[test]
    fn results_step_back_and_a_copied_one_opens_again() {
        let start = Instant::now();
        let mut bar = Bar::new(false);
        assert!(!bar.visible());
        bar.update(view(BarPhase::Done), 1, AWAY, start);
        assert!(bar.visible());
        assert!(!bar.tick(start + Duration::from_secs(1)));
        assert!(bar.tick(start + Duration::from_secs(2)));
        assert!(!bar.visible());

        let copied = BarView {
            copied: true,
            text: "words".into(),
            ..view(BarPhase::Ready)
        };
        bar.update(copied, 2, AWAY, start);
        bar.tick(start + Duration::from_secs(4));
        assert_eq!(bar.shown().phase, BarPhase::Idle);
        assert!(bar.shown().waiting && bar.visible());
        bar.unfold();
        assert_eq!(bar.shown().phase, BarPhase::Ready);
        assert_eq!(bar.room(), BAR_ROOM);
        // Words that nobody copied stay until the person puts them away.
        bar.update(view(BarPhase::Ready), 3, AWAY, start);
        assert!(!bar.tick(start + Duration::from_secs(60)));
    }

    #[test]
    fn it_stands_at_the_foot_of_the_screen_or_where_the_person_put_it() {
        let area = Rect::from_min_size(pos2(1920., 0.), vec2(2560., 1392.));
        let bar = surface(area, None, 1.5);
        assert_eq!(bar.size(), BAR_ROOM * 1.5);
        assert_eq!(bar.center().x, area.center().x);
        assert_eq!(bar.bottom(), 1392. - 18.);
        let foot = pos2(bar.center().x + 300., bar.bottom() - 200.);
        let place = Place::of("two", area, foot);
        assert!(place.valid());
        let moved = surface(area, Some(&place), 1.5);
        assert!((moved.center().x - foot.x).abs() <= 1.);
        assert!((moved.bottom() - foot.y).abs() <= 1.);
        // A smaller screen keeps all of it in view.
        let small = Rect::from_min_size(Pos2::ZERO, vec2(800., 560.));
        let corner = Place {
            screen: "one".into(),
            x: 1.,
            y: 0.,
        };
        assert!(small.contains_rect(surface(small, Some(&corner), 1.)));
    }
}
