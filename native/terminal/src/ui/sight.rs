//! Whether someone had all of a text in view. What is longer than its place
//! scrolls, and an answer that allows something waits until the end of the
//! text was in view, so nobody says yes to words that they could not see. A
//! text that fits counts at once. Neither another size of the window nor other
//! words turn an unread text into a read one.
use crate::theme::palette;
use egui::{
    EventFilter, FontId, Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    WidgetType, pos2, scroll_area::ScrollAreaOutput, vec2,
};

/// It stands at the lower edge of a text that goes on.
pub const MORE: &str = "More below";
/// So much of the last line may be out of sight.
const SLACK: f32 = 4.;
/// What stays in view after a page.
const KEEPS: f32 = 24.;
/// How far an arrow key goes.
const STEP: f32 = 36.;

/// How a text stands in its place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    /// Its end was in view.
    read: bool,
    /// The height of the text, and of the place that it scrolls in.
    text: f32,
    room: f32,
    /// How far it is scrolled.
    from: f32,
    /// It was drawn before.
    known: bool,
}

/// What one frame showed of a text.
#[derive(Clone, Copy, Debug)]
struct Frame {
    text: f32,
    room: f32,
    from: f32,
    /// Its last line was in view.
    end: bool,
}

fn same(one: f32, other: f32) -> bool {
    (one - other).abs() < 0.5
}

/// Whether something that ends here is in view down to its end.
fn ends_in(clip: Rect, bottom: f32) -> bool {
    clip.is_positive() && bottom >= clip.top() && bottom <= clip.bottom() + SLACK
}

impl Look {
    fn fits(self) -> bool {
        self.known && self.text <= self.room + 1.
    }

    /// Whether someone could read all of it. What fits is in view as long as
    /// it fits, so this says nothing about a smaller window later.
    fn whole(self) -> bool {
        self.read || self.fits()
    }

    /// Takes in what a frame showed. In a new layout the same part of the text
    /// stays in view, and nothing counts as read by that alone. Returns where
    /// the text has to go for it.
    fn take(&mut self, now: Frame) -> Option<f32> {
        let before = *self;
        *self = Self {
            read: before.read,
            text: now.text,
            room: now.room,
            from: now.from,
            known: true,
        };
        if self.whole() {
            return None;
        }
        if before.known && same(before.text, now.text) && same(before.room, now.room) {
            self.read = now.end;
            return None;
        }
        let far = before.text - before.room;
        let part = if before.known && far > 1. {
            (before.from / far).clamp(0., 1.)
        } else {
            0.
        };
        self.from = part * (now.text - now.room);
        Some(self.from)
    }
}

/// Where someone wants to go in a text, with the keys or a screen reader.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Go {
    pages: f32,
    lines: f32,
    start: bool,
    end: bool,
}

impl Go {
    /// A screen reader asks the text itself. The keys belong to it while it
    /// has the focus, and with `keys` also before.
    fn read(ui: &Ui, id: Id, focused: bool, keys: bool) -> Self {
        let mut go = Self::default();
        #[cfg(feature = "terminal-accessibility")]
        ui.input_mut(|input| {
            use egui::accesskit::Action;
            input.consume_accesskit_action_requests(id, |request| {
                match request.action {
                    Action::ScrollDown | Action::Click => go.pages += 1.,
                    Action::ScrollUp => go.pages -= 1.,
                    _ => return false,
                }
                true
            });
        });
        if !focused && !keys {
            return go;
        }
        if focused {
            let filter = EventFilter {
                vertical_arrows: true,
                ..EventFilter::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        }
        ui.input_mut(|input| {
            let mut times = |key| input.count_and_consume_key(Modifiers::NONE, key) as f32;
            go.pages += times(Key::PageDown) - times(Key::PageUp);
            if focused {
                go.lines += times(Key::ArrowDown) - times(Key::ArrowUp);
            }
            go.start = times(Key::Home) > 0.;
            go.end = times(Key::End) > 0.;
        });
        go
    }

    /// How far that is in a place of this height.
    fn far(self, room: f32) -> f32 {
        self.pages * (room - KEEPS).max(room / 2.) + self.lines * STEP
    }
}

/// The text as something that takes the focus and that a screen reader can
/// scroll.
fn reader(ui: &Ui, id: Id, place: Rect, unread: bool, up: bool, down: bool) {
    let reader = ui.interact(place, id, Sense::focusable_noninteractive());
    if unread {
        reader.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, MORE));
    }
    #[cfg(feature = "terminal-accessibility")]
    ui.ctx().accesskit_node_builder(id, |node| {
        use egui::accesskit::{Action, Role};
        node.set_role(Role::ScrollView);
        if down {
            node.add_action(Action::ScrollDown);
        }
        if up {
            node.add_action(Action::ScrollUp);
        }
        // For a screen reader that knows no other way to scroll.
        if unread {
            node.add_action(Action::Click);
        }
    });
    #[cfg(not(feature = "terminal-accessibility"))]
    let _ = (up, down);
    if reader.gained_focus() {
        reader.scroll_to_me(None);
    }
    if reader.has_focus() {
        let line = Stroke::new(2_f32, palette(ui.visuals()).accent);
        let ring = place.expand(4.).intersect(ui.clip_rect());
        ui.painter().rect_stroke(ring, 4, line, StrokeKind::Inside);
    }
}

/// Says at the lower edge of this place that the text goes on.
fn say_more(ui: &Ui, place: Rect) {
    if !place.is_positive() {
        return;
    }
    let colors = palette(ui.visuals());
    let font = FontId::proportional(11.);
    let painter = ui.painter_at(place);
    let words = painter.layout_no_wrap(MORE.to_owned(), font, colors.muted);
    let size = words.size() + vec2(16., 6.);
    let left = place.center().x - size.x / 2.;
    let back = Rect::from_min_size(pos2(left, place.bottom() - size.y - 4.), size);
    let line = Stroke::new(1_f32, colors.line);
    painter.rect(back, 9, colors.surface, line, StrokeKind::Inside);
    painter.galley(back.min + vec2(8., 3.), words, colors.muted);
}

/// What a scroll area showed. Take it where its contents end.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Painted {
    bottom: f32,
    clip: Rect,
}

impl Painted {
    pub fn of(ui: &Ui) -> Self {
        Self {
            bottom: ui.min_rect().bottom(),
            clip: ui.clip_rect(),
        }
    }
}

/// Follows a text in a scroll area. `key` stands for exactly this text. With
/// `keys`, Page Down and its like work before the text has the focus. Returns
/// whether someone could read all of it.
pub(crate) fn follow<R>(
    ui: &Ui,
    key: Id,
    out: &ScrollAreaOutput<R>,
    painted: Painted,
    keys: bool,
) -> bool {
    let ctx = ui.ctx();
    let before = ctx.data(|data| data.get_temp::<Look>(key));
    let before = before.unwrap_or_default();
    let mut look = before;
    let at = out.state.offset.y;
    let shows = ui.is_visible() && !ui.is_sizing_pass();
    let mut to = look
        .take(Frame {
            text: out.content_size.y,
            room: out.inner_rect.height(),
            from: at,
            end: shows && ends_in(painted.clip, painted.bottom),
        })
        .unwrap_or(at);
    if !look.fits() {
        let id = key.with("reader");
        let unread = !look.whole();
        let far = look.text - look.room;
        let focused = ui.memory(|memory| memory.has_focus(id));
        let go = Go::read(ui, id, focused, keys);
        if go != Go::default() {
            let next = match (go.start, go.end) {
                (true, _) => 0.,
                (_, true) => far,
                _ => to + go.far(look.room),
            };
            to = next.clamp(0., far);
        }
        let place = out.inner_rect.intersect(painted.clip);
        reader(ui, id, place, unread, to > 0.5, to < far - 0.5);
        if unread {
            say_more(ui, place);
        }
    }
    look.from = to;
    if !same(to, at) {
        let mut state = out.state;
        state.offset.y = to;
        state.store(ctx, out.id);
    }
    if look != before {
        ctx.data_mut(|data| data.insert_temp(key, look));
        // What waits for it hears about it in the next frame.
        ctx.request_repaint();
    }
    look.whole()
}

/// Whether someone could read all of the text with this key when it was last
/// drawn.
pub(crate) fn was_read(ctx: &egui::Context, key: Id) -> bool {
    ctx.data(|data| data.get_temp::<Look>(key))
        .is_some_and(Look::whole)
}

/// Draws `contents`, which show `words`, in a place of at most this height.
/// With `keys`, Page Down and its like work there until someone read all of
/// it. Returns whether someone could.
#[cfg(feature = "window")]
pub(crate) fn boxed(
    ui: &mut Ui,
    name: &str,
    words: &str,
    height: f32,
    keys: bool,
    contents: impl FnOnce(&mut Ui),
) -> bool {
    let key = ui.id().with(("in-view", name, words));
    let keys = keys && !was_read(ui.ctx(), key);
    // Other words start at their first line again.
    let out = egui::ScrollArea::vertical()
        .id_salt((name, words))
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            contents(ui);
            Painted::of(ui)
        });
    follow(ui, key, &out, out.inner, keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn frame(text: f32, room: f32, from: f32, end: bool) -> Frame {
        Frame {
            text,
            room,
            from,
            end,
        }
    }

    #[test]
    fn a_text_that_fits_counts_at_once_and_only_as_long_as_it_fits() {
        let mut look = Look::default();
        assert!(!look.whole(), "Nobody drew it yet.");
        look.take(frame(80., 220., 0., true));
        assert!(look.whole());
        // The window got narrower, and its end is out of sight now.
        look.take(frame(400., 220., 0., false));
        assert!(!look.whole());
        look.take(frame(400., 220., 0., false));
        assert!(!look.whole());
    }

    #[test]
    fn a_long_text_counts_when_its_end_was_in_view() {
        let mut look = Look::default();
        for from in [0., 0., 300., 700.] {
            look.take(frame(1000., 220., from, false));
            assert!(!look.whole());
        }
        look.take(frame(1000., 220., 780., true));
        assert!(look.whole());
        // Going back or another window doesn't take that away.
        look.take(frame(1000., 220., 0., false));
        look.take(frame(2000., 120., 0., false));
        assert!(look.whole());
    }

    #[test]
    fn another_size_never_brings_the_end_into_view() {
        let mut look = Look::default();
        look.take(frame(1000., 220., 0., false));
        look.take(frame(1000., 220., 390., false));
        // A wider window makes the text shorter. egui would stop at its end.
        let to = look.take(frame(500., 220., 280., true));
        assert_eq!(to, Some(140.));
        assert!(!look.whole());
        look.take(frame(500., 220., 140., false));
        assert!(!look.whole());
        look.take(frame(500., 220., 280., true));
        assert!(look.whole());
    }

    #[test]
    fn a_saved_place_at_the_end_does_not_count_as_read() {
        let mut look = Look::default();
        assert_eq!(look.take(frame(1000., 220., 780., true)), Some(0.));
        assert!(!look.whole());
    }
}
