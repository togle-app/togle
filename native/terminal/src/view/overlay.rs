//! What lies over the page: dialogs, and notes that go away by themselves.
use super::{
    El, Look, Scroll, Seen, Wrap, btn_icon, col, colors, flex, h2, icon, press, row, show, text,
};
use crate::{
    theme::Palette,
    ui::{Symbol, edges::edges, motion::Curve},
};
use egui::{
    Align, Area, Context, Event, Id, Key, LayerId, Modifiers, Order, RawInput, Rect, Sense, Vec2,
    ViewportId, vec2,
};
use std::{sync::Arc, time::Duration};
use taffy::prelude::{AlignItems, Dimension, FlexDirection, JustifyContent};

/// `<Modal>`: a dialog over a page that nobody can use meanwhile.
pub struct Dialog<'a, A> {
    pub title: String,
    /// 478 for most, 797 for a wide one.
    pub width: f32,
    pub body: El<'a, A>,
    /// The buttons at its end.
    pub footer: Vec<El<'a, A>>,
    /// What the cross, the Escape key and a press beside it mean.
    pub close: A,
}

/// What sets a dialog apart from the usual ones.
#[derive(Clone, Copy, Debug, Default)]
pub struct Form {
    /// The room around its body.
    pub pad: Option<f32>,
    /// The field that has the focus when the dialog opens.
    pub start: Option<Id>,
    /// In a narrow window the buttons at its end share the whole width.
    pub shares: bool,
    /// Stands for exactly what the body says. The dialog then follows whether
    /// someone had all of it in view.
    pub reads: Option<Id>,
}

/// A large dialog that keeps its size, whatever its body shows. The body
/// fills it up to its edges and scrolls by itself.
pub struct Sheet<'a, A> {
    pub title: String,
    /// The most that it takes of the window.
    pub size: Vec2,
    pub body: El<'a, A>,
    /// What the cross, the Escape key and a press beside it mean.
    pub close: A,
}

/// The dialogs that are open, the lowest one first.
#[derive(Clone, Default)]
struct Open(Vec<Keys>);

#[derive(Clone, Copy)]
struct Keys {
    layer: LayerId,
    /// The first and the last pass that showed the dialog.
    opened: u64,
    pass: u64,
    /// What had the focus when it opened.
    before: Option<Id>,
    /// The field that still has to get the focus.
    start: Option<Id>,
    /// The last frame that showed it, and whether someone did something in
    /// that frame that can close it.
    frame: u64,
    acted: bool,
    /// What had the focus at the end of its last pass.
    last: Option<Id>,
}

/// What a dialog leaves behind. The page below it gets its keys back only one
/// frame later.
#[derive(Clone, Default)]
struct Left {
    /// The frame that brought these words.
    frame: u64,
    words: Vec<Event>,
    /// The keys that went down in the dialog, as long as someone holds them.
    held: Vec<Key>,
}

/// A dialog has the keys for itself. What had them before gets them back when
/// the dialog is gone.
fn keep_keys(ctx: &Context, layer: LayerId, start: Option<Id>) {
    let list = Id::new(("dialogs-open", ctx.viewport_id()));
    let pass = ctx.cumulative_pass_nr();
    let known = |id| ctx.read_response(id).map(|known| known.layer_id);
    let focused = ctx.memory(|memory| memory.focused());
    let before = focused.filter(|id| known(*id) != Some(layer));
    let frame = ctx.cumulative_frame_nr();
    let acted = ctx.input(|input| input.raw.events.iter().any(acts));
    let keys = ctx.data_mut(|data| {
        let open = data.get_temp_mut_or_default::<Open>(list);
        let at = open.0.iter().position(|keys| keys.layer == layer);
        let at = at.unwrap_or_else(|| {
            open.0.push(Keys {
                layer,
                opened: pass,
                pass,
                before,
                start,
                frame: 0,
                acted: false,
                last: None,
            });
            open.0.len() - 1
        });
        let keys = &mut open.0[at];
        keys.pass = pass;
        // The second pass of a frame has no events.
        if keys.frame != frame {
            (keys.frame, keys.acted) = (frame, acted);
        }
        // Fields are not ready in the first pass of a new area.
        if focused == keys.start || pass > keys.opened + 3 {
            keys.start = None;
        }
        *keys
    });
    let below = |id| {
        let layer = known(id);
        layer.is_some_and(|layer| !ctx.memory(|memory| memory.is_above_modal_layer(layer)))
    };
    if let Some(start) = keys.start {
        ctx.memory_mut(|memory| memory.request_focus(start));
    } else if let Some(focused) = focused
        && (keys.opened == pass && before.is_some() || below(focused))
    {
        ctx.memory_mut(|memory| memory.surrender_focus(focused));
    }
    let watched = Id::new("dialogs-watched");
    if !ctx.data(|data| data.get_temp::<bool>(watched).unwrap_or_default()) {
        ctx.data_mut(|data| data.insert_temp(watched, true));
        ctx.on_end_pass("dialogs", Arc::new(give_back_keys));
    }
}

/// Someone can close a dialog with that.
fn acts(event: &Event) -> bool {
    match event {
        Event::Key { key, pressed, .. } => *pressed && matches!(key, Key::Enter | Key::Escape),
        Event::PointerButton { .. } | Event::Touch { .. } => true,
        #[cfg(feature = "terminal-accessibility")]
        Event::AccessKitActionRequest(_) => true,
        _ => false,
    }
}

/// This pass draws no page, because nobody sees the window. The dialogs on it
/// are still open. They keep the keys, and also know what had them before,
/// for when the window comes back.
pub fn keep_dialogs(ctx: &Context) {
    let list = Id::new(("dialogs-open", ctx.viewport_id()));
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        for keys in &mut data.get_temp_mut_or_default::<Open>(list).0 {
            keys.pass = pass;
        }
    });
}

/// The window starts to draw. When something fails before `pass_is_whole`, the
/// dialogs that were not drawn are still open, and the keys stay where they
/// are. Otherwise what someone types next would go to the page below them.
pub fn pass_begins(ctx: &Context) {
    let half = half(ctx.viewport_id());
    let dialog = ctx.memory(|memory| memory.top_modal_layer().is_some());
    // It is still true after a pass that failed below a dialog.
    ctx.data_mut(|data| *data.get_temp_mut_or_default::<bool>(half) |= dialog);
}

/// The window drew all that it has.
pub fn pass_is_whole(ctx: &Context) {
    let half = half(ctx.viewport_id());
    ctx.data_mut(|data| data.remove::<bool>(half));
}

/// A dialog has the keys, so the page below it takes none. egui knows only the
/// dialogs that the last pass drew. After a failed pass the ones before count.
pub fn under_dialog(ctx: &Context) -> bool {
    let half = half(ctx.viewport_id());
    ctx.memory(|memory| memory.top_modal_layer().is_some())
        || ctx.data(|data| data.get_temp::<bool>(half).unwrap_or_default())
}

/// Known while a pass is half done: whether it began below a dialog.
fn half(window: ViewportId) -> Id {
    Id::new(("pass-half-done", window))
}

fn give_back_keys(ctx: &Context) {
    let half = half(ctx.viewport_id());
    if ctx.data(|data| data.get_temp::<bool>(half).is_some()) {
        keep_dialogs(ctx);
        return;
    }
    let list = Id::new(("dialogs-open", ctx.viewport_id()));
    let pass = ctx.cumulative_pass_nr();
    let focused = ctx.memory(|memory| memory.focused());
    let (gone, alone) = ctx.data_mut(|data| {
        let open = data.get_temp_mut_or_default::<Open>(list);
        let all = std::mem::take(&mut open.0);
        let (still, gone): (Vec<_>, Vec<_>) = all.into_iter().partition(|keys| keys.pass >= pass);
        open.0 = still;
        open.0.iter_mut().for_each(|keys| keys.last = focused);
        (gone, open.0.is_empty())
    });
    let of_gone = |id| {
        let known = ctx.read_response(id);
        known.is_none_or(|known| gone.iter().any(|keys| keys.layer == known.layer_id))
    };
    if alone && gone.iter().all(|keys| keys.last.is_none_or(of_gone)) {
        leave(ctx, &gone);
    }
    let Some(before) = gone.iter().find_map(|keys| keys.before) else {
        return;
    };
    // Something else can have taken the focus meanwhile.
    if focused.is_none_or(of_gone) {
        ctx.memory_mut(|memory| memory.request_focus(before));
        ctx.request_repaint();
    }
}

/// This pass was the first one without these dialogs, and nothing below them
/// got its keys. Someone who closed one types for the page by now. A dialog
/// that closes by itself can still have a letter coming, so that goes nowhere.
fn leave(ctx: &Context, gone: &[Keys]) {
    let frame = ctx.cumulative_frame_nr();
    let closed = |keys: &Keys| keys.acted && frame == keys.frame + 1;
    let closed = gone.iter().any(closed);
    let (words, held) = ctx.input(|input| {
        // A key that went down in this frame is not from the dialog.
        let older = |down: &&Key| {
            !input.events.iter().any(|event| {
                matches!(event, Event::Key { key, pressed: true, repeat: false, .. } if key == *down)
            })
        };
        let words = closed.then(|| late_words(&input.events));
        let held: Vec<_> = input.keys_down.iter().filter(older).copied().collect();
        (words.unwrap_or_default(), held)
    });
    if words.is_empty() && held.is_empty() {
        return;
    }
    let left = Left { frame, words, held };
    // Asked before, because it takes the same lock.
    let id = left_behind(ctx.viewport_id());
    ctx.data_mut(|data| data.insert_temp(id, left));
    ctx.request_repaint();
}

/// The letters of a frame up to the first key that is more than one. Another
/// Enter can still be for the dialog.
fn late_words(events: &[Event]) -> Vec<Event> {
    let mut words = Vec::new();
    let mut events = events.iter().peekable();
    while let Some(event) = events.next() {
        match event {
            Event::Key {
                pressed: true,
                repeat: true,
                ..
            } => drop(events.next_if(|next| matches!(next, Event::Text(_)))),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => match events.peek() {
                // The terminal needs only the text of a letter.
                Some(Event::Text(_)) => {}
                _ if matches!(key, Key::Enter | Key::Escape)
                    || modifiers.alt
                    || modifiers.ctrl
                    || modifiers.command =>
                {
                    break;
                }
                _ => words.push(event.clone()),
            },
            Event::Text(_) | Event::Paste(_) => words.push(event.clone()),
            Event::Copy | Event::Cut => break,
            _ => {}
        }
    }
    words
}

fn left_behind(window: ViewportId) -> Id {
    Id::new(("dialog-left", window))
}

/// Runs before egui sees the input of a frame. What someone typed right after
/// they closed a dialog comes with this frame, when `types` says that the page
/// below takes it now. A key that went down in the dialog stays out of the page
/// until someone lets it go.
pub fn after_dialog(ctx: &Context, input: &mut RawInput, types: impl FnOnce() -> bool) {
    let place = left_behind(ctx.viewport_id());
    let left = ctx.data_mut(|data| data.remove_temp::<Left>(place));
    let Some(Left {
        frame,
        words,
        mut held,
    }) = left
    else {
        return;
    };
    ctx.input(|input| held.retain(|key| input.keys_down.contains(key)));
    let mut led = false;
    input.events.retain(|event| match event {
        Event::Key { key, pressed, .. } => {
            if !pressed {
                held.retain(|held| held != key);
            }
            led = *pressed && held.contains(key);
            !led
        }
        Event::Text(_) => !std::mem::take(&mut led),
        _ => true,
    });
    if !words.is_empty() && ctx.cumulative_frame_nr() == frame + 1 && types() {
        input.events.splice(0..0, words);
    }
    if !held.is_empty() {
        let left = Left {
            held,
            ..Left::default()
        };
        ctx.data_mut(|data| data.insert_temp(place, left));
    }
}

/// How far a dialog or a note has appeared, from 0 to 1.
fn appeared(ctx: &Context, id: Id, seconds: f64) -> f32 {
    let (now, quick) = (
        ctx.input(|input| input.time),
        ctx.style().animation_time <= 0.,
    );
    let pass = ctx.cumulative_pass_nr();
    let start = ctx.data_mut(|data| {
        let (start, last) = data.get_temp_mut_or_insert_with(id, || (now, pass));
        if pass > *last + 2 {
            *start = now;
        }
        *last = pass;
        *start
    });
    let part = ((now - start) / seconds).clamp(0., 1.) as f32;
    if quick || part >= 1. {
        return 1.;
    }
    ctx.request_repaint();
    Curve::EasingOut.at(part)
}

/// Puts a veil over the window and a sheet over that. The caller builds the
/// sheet for the room that there is. The last number is how far it appeared.
fn over<'a, A>(
    ctx: &Context,
    id: Id,
    narrow: bool,
    close: A,
    start: Option<Id>,
    build: impl FnOnce(&'static Palette, Rect, f32) -> El<'a, A>,
) -> Seen<A> {
    let screen = ctx.content_rect();
    let area = Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .constrain(false)
        .movable(false);
    let part = appeared(ctx, id.with("appeared"), 0.15);
    let shown = area.show(ctx, |ui| {
        let p = colors(ui);
        let layer = ui.layer_id();
        // With several dialogs the keys belong to the one on top.
        let top = ctx.memory(|memory| memory.top_modal_layer().is_none_or(|top| top == layer));
        ctx.memory_mut(|memory| memory.set_modal_layer(layer));
        keep_keys(ctx, layer, start);
        ui.set_clip_rect(ctx.viewport_rect());
        let veil = ui.interact(screen, id.with("veil"), Sense::click());
        ui.painter().rect_filled(ctx.viewport_rect(), 0, p.veil);
        // The clock and the bar of a phone stay free.
        let edges = edges(ctx);
        let mut place = screen.shrink(if narrow { 8. } else { 20. });
        place.min.y += edges.top;
        place.max.y -= edges.bottom;
        let sheet = build(p, place, part);
        let page = flex()
            .justify(JustifyContent::CENTER)
            .align(if narrow {
                AlignItems::END
            } else {
                AlignItems::CENTER
            })
            .kid(sheet);
        let down = vec2(0., 3. * (1. - part));
        let mut seen = show(ui, place.translate(down), page);
        let crossed = seen
            .answer("dialog-close")
            .is_some_and(egui::Response::clicked);
        // A list that is open in it closes first.
        let list = egui::Popup::is_any_open(ctx);
        let escape =
            top && !list && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let beside = !list
            && veil.is_pointer_button_down_on()
            && ctx.input(|input| input.pointer.any_pressed());
        if crossed || escape || beside {
            seen.actions.push(close);
        }
        seen
    });
    shown.inner
}

/// The top of a dialog on the phone, for one whose body egui draws. The answer
/// "dialog-close" is its cross.
pub(crate) fn title_bar<'a>(p: &'static Palette, title: &str) -> El<'a, ()> {
    header(p, true, title)
}

/// Its title and the cross.
fn header<'a, A>(p: &'static Palette, narrow: bool, title: &str) -> El<'a, A> {
    row()
        .pad(if narrow {
            (11., 15., 11., 15.)
        } else {
            (16., 19., 14., 23.)
        })
        .border_b(1., p.line)
        .fixed()
        .kids([
            h2(p, title).px(if narrow { 19. } else { 21. }).grow(),
            btn_icon(p, Look::Plain, Symbol::SmallX, 19., "Close dialog")
                .sense(Sense::click())
                .id("dialog-close"),
        ])
}

/// Shows a dialog over everything else. `narrow` is a phone or a window as
/// narrow as one, where it comes from the bottom.
pub fn dialog<'a, A>(ctx: &Context, id: Id, narrow: bool, dialog: Dialog<'a, A>) -> Seen<A> {
    dialog_as(ctx, id, narrow, dialog, Form::default())
}

/// The width of most dialogs. In a narrow window they take the whole width.
/// One that is made for another width never gets wider than that.
const WIDTH: f32 = 478.;

/// The same with a form of its own.
pub fn dialog_as<'a, A>(
    ctx: &Context,
    id: Id,
    narrow: bool,
    dialog: Dialog<'a, A>,
    form: Form,
) -> Seen<A> {
    over(
        ctx,
        id,
        narrow,
        dialog.close,
        form.start,
        |p, place, part| {
            let tall = place
                .height()
                .min(if narrow { f32::INFINITY } else { 790. });
            let has_footer = !dialog.footer.is_empty();
            let shares = form.shares && narrow;
            let body = flex()
                .css(|css| css.flex_direction = FlexDirection::Column)
                .align(AlignItems::STRETCH)
                .flexes(0., 1., 0.)
                .css(|css| css.flex_basis = Dimension::auto())
                .min_h(0.)
                .pad(match form.pad {
                    Some(pad) => (pad, pad, pad, pad),
                    None if narrow => (15., 15., 15., 15.),
                    None => (20., 23., 23., 23.),
                })
                .px(14.)
                .line(1.56)
                .scrolls(Scroll::default())
                .id("dialog-body")
                .kid(dialog.body);
            let body = match form.reads {
                Some(text) => body.reads(text),
                None => body,
            };
            let footer = row()
                .pad(if narrow { (11., 15.) } else { (14., 22.) })
                .border_t(1., p.line)
                .justify(JustifyContent::FLEX_END)
                .fixed()
                .when(shares, |el| el.wrap().gap(5.).pad(10.))
                .kids(dialog.footer.into_iter().map(|button| {
                    button.when(shares, |button| {
                        button
                            .css(|css| (css.flex_grow, css.flex_shrink) = (1., 1.))
                            .min_h(39.)
                    })
                }));
            col()
                .wide()
                .max_w(if narrow && dialog.width == WIDTH {
                    f32::INFINITY
                } else {
                    dialog.width
                })
                .max_h(tall)
                .min_h(0.)
                .align(AlignItems::STRETCH)
                .fill(p.float)
                .border(1., p.border)
                .radius(if narrow { 17. } else { 18. })
                .ink(p.body)
                .floating(p)
                .clip()
                .opacity(part)
                .sense(Sense::click())
                .id("dialog")
                .label(dialog.title.clone())
                .role(egui::WidgetType::Window)
                .kids([header(p, narrow, &dialog.title), body])
                .when(has_footer, |el| el.kid(footer))
        },
    )
}

/// Puts the cursor into this field when the dialog opens. Call it after
/// [`dialog`].
pub fn starts_in(ctx: &Context, dialog: Id, field: Id) {
    let list = Id::new(("dialogs-open", ctx.viewport_id()));
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let open = data.get_temp_mut_or_default::<Open>(list);
        let mut all = open.0.iter_mut();
        if let Some(keys) = all.find(|keys| keys.layer.id == dialog && keys.opened == pass) {
            keys.start = Some(field);
        }
    });
}

/// Shows a [`Sheet`] over everything else, as [`dialog`] shows a dialog.
pub fn sheet<'a, A>(ctx: &Context, id: Id, narrow: bool, sheet: Sheet<'a, A>) -> Seen<A> {
    over(ctx, id, narrow, sheet.close, None, |p, place, part| {
        // The corners of the header and of the body follow the ones around it.
        let radius = if narrow { 14. } else { 18. };
        let inner = radius - 1.;
        col()
            .w(sheet.size.x.min(place.width()))
            .h(sheet.size.y.min(place.height()))
            .fixed()
            .align(AlignItems::STRETCH)
            .fill(p.list)
            .border(1., p.border)
            .radius(radius)
            .ink(p.body)
            .px(14.)
            .line(1.56)
            .floating(p)
            .clip()
            .opacity(part)
            .sense(Sense::click())
            .id("dialog")
            .label(sheet.title.clone())
            .role(egui::WidgetType::Window)
            .kids([
                header(p, narrow, &sheet.title)
                    .fill(p.rail)
                    .radii([inner, inner, 0., 0.]),
                flex().grow().align(AlignItems::STRETCH).kid(sheet.body),
            ])
    })
}

/// How long a note stays. One with something to do about it stays longer.
pub const fn note_stays(offer: bool) -> Duration {
    Duration::from_millis(if offer { 5_600 } else { 2_900 })
}

/// When the words of `passing` came, and when they were last here.
#[derive(Clone)]
struct Shown {
    words: String,
    since: f64,
    last: f64,
}

/// A `toast` that dismisses itself after its time.
pub fn passing<A>(
    ctx: &Context,
    narrow: bool,
    words: &str,
    offer: Option<(&str, A)>,
    dismiss: impl Fn() -> A,
) -> Seen<A> {
    let id = Id::new("toast-shown");
    let now = ctx.input(|input| input.time);
    let known = ctx.data(|data| data.get_temp::<Shown>(id));
    let since = known
        .filter(|one| one.words == words && now - one.last < 1.)
        .map_or(now, |one| one.since);
    let left = note_stays(offer.is_some()).as_secs_f64() - (now - since);
    let mut seen = toast(ctx, narrow, words, offer, dismiss());
    if left <= 0. {
        seen.actions.push(dismiss());
    }
    if seen.actions.is_empty() {
        let words = words.to_owned();
        ctx.data_mut(|data| {
            data.insert_temp(
                id,
                Shown {
                    words,
                    since,
                    last: now,
                },
            )
        });
        // Often enough to know that the words were here all the time.
        ctx.request_repaint_after(Duration::from_secs_f64(left.min(0.5)));
    } else {
        ctx.data_mut(|data| data.remove::<Shown>(id));
    }
    seen
}

/// `.toast`: a few words at the bottom of the window about what just happened.
/// `offer` is something to do about it, and `dismiss` takes the note away. So
/// does a press anywhere else, unless the note has an offer.
pub fn toast<A>(
    ctx: &Context,
    narrow: bool,
    words: &str,
    offer: Option<(&str, A)>,
    dismiss: A,
) -> Seen<A> {
    told(ctx, narrow, words, offer, dismiss, true)
}

/// A `toast` about something that went wrong.
pub fn warning<A>(ctx: &Context, narrow: bool, words: &str, dismiss: A) -> Seen<A> {
    told(ctx, narrow, words, None, dismiss, false)
}

fn told<A>(
    ctx: &Context,
    narrow: bool,
    words: &str,
    offer: Option<(&str, A)>,
    dismiss: A,
    good: bool,
) -> Seen<A> {
    let screen = ctx.content_rect();
    let id = Id::new("toast");
    let area = Area::new(id)
        .order(Order::Tooltip)
        .fixed_pos(screen.min)
        .constrain(false)
        .movable(false);
    let part = appeared(ctx, id.with(words), 0.14);
    let (label, mut offer) = offer.unzip();
    let mut dismiss = Some(dismiss);
    let shown = area.show(ctx, |ui| {
        let p = colors(ui);
        ui.set_clip_rect(screen);
        let laid = super::lay(
            ui,
            note(p, narrow, words, label, screen, good).opacity(part),
            None,
            None,
        );
        let size = laid.size();
        let bottom = screen.bottom() - if narrow { 151. } else { 92. };
        let at = egui::pos2(screen.center().x - size.x / 2., bottom - size.y);
        laid.show(ui, at + vec2(0., 3. * (1. - part)))
    });
    let mut seen = shown.inner;
    let pressed = ctx.input(|input| {
        let pointer = &input.pointer;
        pointer.interact_pos().filter(|_| pointer.any_pressed())
    });
    if label.is_none() && pressed.is_some_and(|at| !seen.rect.contains(at)) {
        seen.actions.push(Note::Dismiss);
    }
    seen.renamed(|pressed| match pressed {
        Note::Offer => offer.take(),
        Note::Dismiss => dismiss.take(),
    })
}

/// What someone pressed on a note.
enum Note {
    Offer,
    Dismiss,
}

fn note<'a>(
    p: &'static Palette,
    narrow: bool,
    words: &str,
    offer: Option<&str>,
    screen: Rect,
    good: bool,
) -> El<'a, Note> {
    let (symbol, ink) = match good {
        true => (Symbol::CheckCircle, p.ok),
        false => (Symbol::Alert, p.warn),
    };
    let offer = offer.map(|words| {
        let press = press(p).pad(5.).ink(p.accent);
        press.kid(text(words)).on(Note::Offer)
    });
    row()
        .gap(10.)
        .fill(p.float)
        .border(1., p.border)
        .radius(12.)
        .ink(p.body)
        .font(if narrow { 12. } else { 13. }, 515)
        .max_w(screen.width() - 20.)
        .pad((10., 11., 10., 15.))
        .floating(p)
        .kids([
            icon(symbol, 16.).ink(ink),
            text(words).words(Wrap::Normal).text_align(Align::Min),
        ])
        .maybe(offer)
        .kid(
            press(p)
                .pad(5.)
                .ink(p.muted)
                .kid(icon(Symbol::SmallX, 16.))
                .label("Dismiss notification")
                .tip("Dismiss")
                .on(Note::Dismiss),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::para;
    use egui::{Event, PointerButton, RawInput, pos2};

    struct Frame {
        actions: Vec<&'static str>,
        place: Option<Rect>,
        cross: Option<Rect>,
    }

    fn frame(ctx: &Context, events: Vec<Event>) -> Frame {
        let mut found = Frame {
            actions: Vec::new(),
            place: None,
            cross: None,
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
            events,
            time: Some(ctx.cumulative_pass_nr() as f64 * 0.1),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            let one = Dialog {
                title: "Link a task".to_owned(),
                width: 478.,
                body: para("Pick one."),
                footer: vec![super::super::btn(colors_of(ctx), Look::Primary, "Link").on("link")],
                close: "close",
            };
            let seen = dialog(ctx, Id::new("one"), false, one);
            found.place = seen.place("dialog");
            found.cross = seen.place("dialog-close");
            found.actions = seen.actions;
        });
        found
    }

    /// A page with a field, and dialogs over it that begin in a field.
    fn fields(ctx: &Context, open: &[&'static str], events: Vec<Event>) -> Vec<&'static str> {
        fields_until(ctx, open, events, |_| {})
    }

    fn fields_until(
        ctx: &Context,
        open: &[&'static str],
        events: Vec<Event>,
        end: impl Fn(&Context),
    ) -> Vec<&'static str> {
        let mut closed = Vec::new();
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
            events,
            focused: true,
            ..Default::default()
        };
        let page = Id::new("page");
        let types = || ctx.memory(|memory| memory.focused()) == Some(page);
        after_dialog(ctx, &mut input, types);
        let _ = ctx.run(input, |ctx| {
            crate::view::page(ctx, |ui| {
                let mut words = String::new();
                ui.add(egui::TextEdit::singleline(&mut words).id(page));
                ctx.data_mut(|data| {
                    let all = data.get_temp_mut_or_default::<String>(page);
                    all.push_str(&words);
                });
            });
            for name in open {
                let mut words = String::new();
                let field = Id::new(name).with("field");
                let one = Dialog {
                    title: (*name).to_owned(),
                    width: 478.,
                    body: crate::view::input(colors_of(ctx), field, &mut words, "", 13.),
                    footer: vec![],
                    close: *name,
                };
                let form = Form {
                    start: Some(field),
                    ..Default::default()
                };
                closed.extend(dialog_as(ctx, Id::new(name), false, one, form).actions);
            }
            end(ctx);
        });
        closed
    }

    /// The window fails before it comes to its dialog. What someone types next
    /// belongs into the dialog and not to the page below it.
    #[test]
    fn a_dialog_keeps_the_keys_when_the_window_fails_before_it() {
        let ctx = Context::default();
        crate::theme::apply_desktop_style(&ctx);
        let (page, field) = (Id::new("page"), Id::new("one").with("field"));
        let focused = || ctx.memory(|memory| memory.focused());
        let settle = |open: &[&'static str]| {
            for _ in 0..5 {
                pass_begins(&ctx);
                fields_until(&ctx, open, Vec::new(), pass_is_whole);
            }
        };
        settle(&[]);
        ctx.memory_mut(|memory| memory.request_focus(page));
        settle(&["one"]);
        assert_eq!(focused(), Some(field));
        for _ in 0..3 {
            pass_begins(&ctx);
            // eframe ends the pass and leaves the keyboard where it is.
            fields_until(&ctx, &[], Vec::new(), |ctx| {
                ctx.check_for_id_clash(field, Rect::ZERO, "");
            });
            assert_eq!(focused(), Some(field));
            // egui itself knows of no dialog now.
            assert!(under_dialog(&ctx));
        }
        // It is the same dialog, so its field isn't the first one again.
        let other = Id::new("one").with("veil");
        ctx.memory_mut(|memory| memory.request_focus(other));
        settle(&["one"]);
        assert_ne!(focused(), Some(field));
        settle(&[]);
        assert_eq!(focused(), Some(page));
        assert!(!under_dialog(&ctx));
    }

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    /// Someone typed in the page, and a dialog opened over it.
    fn over_page() -> Context {
        let ctx = Context::default();
        crate::theme::apply_desktop_style(&ctx);
        fields(&ctx, &[], Vec::new());
        ctx.memory_mut(|memory| memory.request_focus(Id::new("page")));
        let open: [&[&'static str]; 2] = [&[], &["one"]];
        for open in open {
            for _ in 0..5 {
                fields(&ctx, open, Vec::new());
            }
        }
        ctx
    }

    /// What reached the page.
    fn typed(ctx: &Context) -> String {
        let words = ctx.data(|data| data.get_temp::<String>(Id::new("page")));
        words.unwrap_or_default()
    }

    #[test]
    fn letters_right_after_a_dialog_reach_the_page_that_gets_its_keys_back() {
        let down = |which, text: &str| [key(which, true), Event::Text(text.into())];
        let (a, b) = (down(Key::A, "a"), down(Key::B, "b"));
        let enter = [true, false].map(|pressed| key(Key::Enter, pressed));
        let after = |last: &[&[Event]], next: &[&[Event]]| {
            let ctx = over_page();
            fields(&ctx, &["one"], last.concat());
            // The page has no keys yet in the first frame without the dialog.
            fields(&ctx, &[], next.concat());
            fields(&ctx, &[], down(Key::C, "c").to_vec());
            typed(&ctx)
        };
        assert_eq!(after(&[&enter], &[&a, &b]), "abc");
        let click = [true, false].map(|pressed| Event::PointerButton {
            pos: pos2(5., 5.),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        assert_eq!(after(&[&click], &[&a, &b]), "abc");
        // It closed by itself, and someone was still typing in it.
        assert_eq!(after(&[], &[&a, &b]), "c");
        assert_eq!(after(&[&a], &[&b]), "c");
        // What came with the Enter was for the dialog too.
        assert_eq!(after(&[&enter, &a], &[]), "c");
        // So can be another Enter, and all after it.
        assert_eq!(after(&[&enter], &[&a, &enter, &b]), "ac");
        // Someone holds a letter down since the dialog.
        assert_eq!(after(&[&a, &enter], &[&a, &b]), "bc");
    }

    #[test]
    fn a_key_that_went_down_in_a_dialog_stays_out_of_the_page() {
        let ctx = over_page();
        fields(&ctx, &["one"], vec![key(Key::Enter, true)]);
        for _ in 0..3 {
            // The Enter would take the cursor out of the field.
            fields(&ctx, &[], vec![key(Key::Enter, true)]);
        }
        let focused = || ctx.memory(|memory| memory.focused());
        assert_eq!(focused(), Some(Id::new("page")));
        fields(&ctx, &[], vec![key(Key::Enter, false)]);
        assert_eq!(focused(), Some(Id::new("page")));
        fields(&ctx, &[], vec![key(Key::Enter, true)]);
        assert_eq!(focused(), None);
    }

    #[test]
    fn a_dialog_takes_the_keys_and_gives_them_back() {
        let ctx = Context::default();
        crate::theme::apply_desktop_style(&ctx);
        let focused = || ctx.memory(|memory| memory.focused());
        let settle = |open: &[&'static str]| {
            for _ in 0..3 {
                fields(&ctx, open, Vec::new());
            }
        };
        settle(&[]);
        ctx.memory_mut(|memory| memory.request_focus(Id::new("page")));
        settle(&[]);
        assert_eq!(focused(), Some(Id::new("page")));

        settle(&["one"]);
        assert_eq!(focused(), Some(Id::new("one").with("field")));
        // What lies below can't take them back.
        ctx.memory_mut(|memory| memory.request_focus(Id::new("page")));
        settle(&["one"]);
        assert_ne!(focused(), Some(Id::new("page")));

        // Another dialog over it gets them, and Escape closes only that one.
        settle(&["one", "two"]);
        assert_eq!(focused(), Some(Id::new("two").with("field")));
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(fields(&ctx, &["one", "two"], vec![escape]), ["two"]);

        settle(&[]);
        assert_eq!(focused(), Some(Id::new("page")));
    }

    /// A window that is hidden or closes draws nothing in its last frame.
    #[cfg(feature = "terminal-accessibility")]
    #[test]
    fn a_dialog_in_a_window_that_draws_nothing_leaves_a_focus_that_is_there() {
        let page = Id::new("page");
        let field = Id::new("one").with("field");
        for comes_back in [false, true] {
            let ctx = Context::default();
            crate::theme::apply_desktop_style(&ctx);
            ctx.enable_accesskit();
            let focused = || ctx.memory(|memory| memory.focused());
            let settle = |open: &[&'static str]| {
                for _ in 0..3 {
                    fields(&ctx, open, Vec::new());
                }
            };
            settle(&[]);
            ctx.memory_mut(|memory| memory.request_focus(page));
            settle(&["one"]);
            assert_eq!(focused(), Some(field));
            for _ in 0..3 {
                let output = ctx.run(RawInput::default(), |ctx| {
                    if comes_back {
                        keep_dialogs(ctx);
                    }
                });
                let update = output.platform_output.accesskit_update.expect("a tree");
                let there = update.nodes.iter().any(|(id, _)| *id == update.focus);
                assert!(there, "{:?}", update.focus);
            }
            if comes_back {
                // The window puts the cursor where it was. The dialog keeps
                // it, and the page has it again after the dialog.
                ctx.memory_mut(|memory| memory.request_focus(field));
                settle(&["one"]);
                assert_eq!(focused(), Some(field));
                settle(&[]);
                assert_eq!(focused(), Some(page));
            }
        }
    }

    #[test]
    fn a_note_goes_by_itself_and_one_with_an_offer_later() {
        for (offer, stays) in [(None, 2.9), (Some(("Undo", "undo")), 5.6)] {
            let ctx = Context::default();
            crate::theme::apply_desktop_style(&ctx);
            let gone = |words: &'static str, time: f64| {
                let input = RawInput {
                    time: Some(time),
                    ..Default::default()
                };
                let mut actions = Vec::new();
                let _ = ctx.run(input, |ctx| {
                    actions = passing(ctx, false, words, offer, || "gone").actions;
                });
                actions
            };
            let mut time = 10.;
            while time < 10. + stays {
                assert!(gone("Moved", time).is_empty(), "{time}");
                time += 0.25;
            }
            assert_eq!(gone("Moved", time), ["gone"]);
            // A press beside it ends only a note without an offer.
            let press = Event::PointerButton {
                pos: pos2(5., 5.),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            };
            let input = RawInput {
                time: Some(time + 0.05),
                events: vec![Event::PointerMoved(pos2(5., 5.)), press],
                ..Default::default()
            };
            let mut ended = false;
            let _ = ctx.run(input, |ctx| {
                ended = !passing(ctx, false, "Sent", offer, || "gone")
                    .actions
                    .is_empty();
            });
            assert_eq!(ended, offer.is_none());
            // Other words, and the same words later, have their full time.
            assert!(gone("Draft added", time + 0.1).is_empty());
            assert!(gone("Draft added", time + 30.).is_empty());
        }
    }

    fn colors_of(ctx: &Context) -> &'static Palette {
        crate::theme::palette(&ctx.style().visuals)
    }

    fn click(ctx: &Context, at: egui::Pos2) -> Vec<&'static str> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut all = frame(ctx, vec![Event::PointerMoved(at)]).actions;
        all.extend(frame(ctx, vec![button(true)]).actions);
        all.extend(frame(ctx, vec![button(false)]).actions);
        all
    }

    #[test]
    fn a_dialog_is_in_the_middle_and_closes_beside_it_with_its_cross_and_with_escape() {
        let ctx = Context::default();
        crate::theme::apply_desktop_style(&ctx);
        for _ in 0..3 {
            frame(&ctx, Vec::new());
        }
        let last = frame(&ctx, Vec::new());
        let place = last.place.expect("the dialog has a place");
        let cross = last.cross.expect("the dialog has a cross");
        assert_eq!(place.width(), 478.);
        assert!(
            (place.center() - pos2(450., 350.)).length() < 1.5,
            "{place:?}"
        );
        assert!(click(&ctx, place.center()).is_empty());
        assert_eq!(click(&ctx, pos2(20., 20.)), ["close"]);
        assert_eq!(click(&ctx, cross.center()), ["close"]);
        assert_eq!(click(&ctx, place.right_bottom() - vec2(45., 30.)), ["link"]);
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, vec![escape]).actions, ["close"]);
    }
}
