//! The voice bar: a small pill above every app that shows when Togle listens,
//! what happens to the words, and the words themselves when no field took
//! them. It has the sizes of `src/renderer/src/dictation.css`.
use super::{
    Density, Icon,
    keys::key_words,
    page::{SmallStyle, small_button},
    shadow::Shadow,
};
use crate::theme::{Palette, palette};
use egui::{
    Align, Color32, CursorIcon, FontId, Id, Label, Layout, Pos2, Rect, Response, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextureId, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
    emath::GuiRounding as _, pos2, text::LayoutJob, vec2,
};

/// The most room the bar takes. Around it the surface is clear.
pub const BAR_ROOM: Vec2 = vec2(352., 264.);
pub const WAVE: usize = 13;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarPhase {
    #[default]
    Idle,
    /// The microphone opens or is open.
    Listening,
    /// The words are being heard, cleaned up or entered.
    Busy,
    /// Entered or copied. It goes away on its own.
    Done,
    /// The words wait for the person.
    Ready,
    Failed,
}

/// Everything the bar shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarView {
    pub phase: BarPhase,
    /// As Settings writes them. Empty when they are turned off.
    pub keys: String,
    /// Another app has the keys.
    pub taken: bool,
    /// The person speaks while the key is down.
    pub hold: bool,
    /// These words belong to a picture of the screen.
    pub show: bool,
    /// What happens now, or what went wrong.
    pub message: String,
    pub text: String,
    pub picture: Option<(TextureId, Vec2)>,
    /// The result is on the clipboard.
    pub copied: bool,
    /// The bar rests, and opening it shows the copied result again.
    pub waiting: bool,
    /// Its name once it is open.
    pub microphone: Option<String>,
    /// The headset or the system has muted it.
    pub muted: bool,
    /// It has been open for a while and nothing was heard.
    pub quiet: bool,
    /// A call is going on, and the others hear the same words.
    pub in_call: bool,
    pub destination: String,
    pub copying: bool,
    pub copy_failed: bool,
}

/// What a person did with the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarAction {
    /// Start or stop speaking.
    Toggle,
    Open,
    Fold,
    /// Cancel the dictation or put its result away.
    Dismiss,
    Copy,
    ChangeKey,
    ChangeMicrophone,
    DragStart,
    Drag,
    DragEnd,
}

/// The keys that paste, as this system writes them.
pub const PASTE: &str = if cfg!(target_os = "macos") {
    "⌘V"
} else {
    "Ctrl+V"
};

impl BarView {
    fn recovery(&self) -> bool {
        matches!(self.phase, BarPhase::Ready | BarPhase::Failed)
    }

    fn held(&self) -> bool {
        self.recovery() && self.picture.is_some()
    }

    fn on_clipboard(&self) -> bool {
        self.recovery() && self.copied
    }

    fn silenced(&self) -> bool {
        self.phase == BarPhase::Listening && self.microphone.is_some() && self.muted
    }

    fn unheard(&self) -> bool {
        self.phase == BarPhase::Listening && self.microphone.is_some() && !self.muted && self.quiet
    }

    /// Done, with more to say than one line holds.
    fn long(&self) -> bool {
        self.phase == BarPhase::Done && self.message.chars().count() > 34
    }

    /// Trouble that shows without opening the bar.
    pub fn alert(&self) -> Option<String> {
        if self.phase == BarPhase::Idle && self.taken {
            let short = !self.keys.is_empty() && self.keys.len() <= 6;
            return Some(if short {
                format!("{} is taken", self.keys)
            } else {
                "Shortcut taken".into()
            });
        }
        if self.silenced() {
            return Some("Mic muted".into());
        }
        self.unheard().then(|| "No sound".into())
    }

    fn call_hears(&self) -> bool {
        self.phase == BarPhase::Listening && self.in_call && self.alert().is_none()
    }

    /// One or two words while it works. The open bar says each step.
    pub fn stage(&self) -> String {
        let copied = || format!("Copied · {PASTE}");
        match self.phase {
            BarPhase::Busy if self.show => "Finishing…".into(),
            BarPhase::Busy => "Typing…".into(),
            BarPhase::Done if self.copied => copied(),
            BarPhase::Done => "Inserted".into(),
            _ if self.copy_failed => "Copy failed".into(),
            _ if self.on_clipboard() => copied(),
            _ if self.held() => "Screenshot ready".into(),
            _ if !self.text.is_empty() => "Copy text".into(),
            BarPhase::Ready => "No speech".into(),
            _ => "Try again".into(),
        }
    }

    fn keys_or_name(&self) -> &str {
        if self.keys.is_empty() {
            "The shortcut"
        } else {
            &self.keys
        }
    }

    pub fn title(&self) -> String {
        let result = match (self.held(), self.text.is_empty()) {
            (true, false) => "Screenshot and text",
            (true, true) => "Screenshot",
            (false, _) => "Text",
        };
        let or = |other: &str| {
            if self.message.is_empty() {
                other.to_owned()
            } else {
                self.message.clone()
            }
        };
        match self.phase {
            BarPhase::Idle if self.taken => {
                format!("{} is used by another app", self.keys_or_name())
            }
            BarPhase::Idle => "Ready to dictate".into(),
            BarPhase::Listening if self.microphone.is_none() => "Opening microphone…".into(),
            BarPhase::Listening if self.silenced() => "Your microphone is muted".into(),
            BarPhase::Listening if self.unheard() => "No sound yet".into(),
            BarPhase::Listening => "Listening".into(),
            BarPhase::Busy => or("Finishing…"),
            BarPhase::Done => or("Text entered"),
            _ if self.on_clipboard() => format!("{result} copied"),
            _ if self.held() => format!("{result} ready"),
            _ if !self.text.is_empty() => "Your text is ready".into(),
            _ => "Try dictation again".into(),
        }
    }

    /// The room the pointer has, which is a little more than the bar.
    pub fn size(&self, open: bool) -> Vec2 {
        let listening = self.phase == BarPhase::Listening;
        let resting = matches!(self.phase, BarPhase::Idle | BarPhase::Listening);
        match (open, self.recovery()) {
            (true, true) => BAR_ROOM,
            (true, false) => {
                let note = self.silenced() || self.unheard() || listening && self.in_call;
                vec2(280., if note || self.long() { 100. } else { 76. })
            }
            (false, _) if !resting => vec2(156., 44.),
            _ if self.call_hears() => vec2(176., 44.),
            _ if self.alert().is_some() => vec2(128., 44.),
            _ if listening => vec2(96., 28.),
            _ => vec2(64., 28.),
        }
    }

    /// What a press on the closed bar does.
    fn press(&self, open: bool) -> BarAction {
        let show = if open {
            BarAction::Fold
        } else {
            BarAction::Open
        };
        match self.phase {
            _ if self.waiting => BarAction::Open,
            BarPhase::Idle | BarPhase::Listening => BarAction::Toggle,
            BarPhase::Busy => show,
            BarPhase::Done => BarAction::Dismiss,
            // "Copy text" copies. A panel instead would leave the person
            // pasting whatever was on the clipboard.
            _ if self.held() || self.copied || self.text.is_empty() => show,
            _ => BarAction::Copy,
        }
    }

    fn press_label(&self) -> String {
        let label = match self.phase {
            _ if self.waiting => "Show copied result",
            BarPhase::Idle => "Start dictation",
            BarPhase::Listening => "Stop dictation",
            BarPhase::Busy => return self.title(),
            BarPhase::Done => "Dismiss dictation",
            _ if self.held() => "Show captured screenshot",
            _ if self.copied => "Show dictated text",
            _ if !self.text.is_empty() => "Copy dictated text",
            _ => "Show dictation recovery",
        };
        match self.alert() {
            Some(alert) => format!("{alert}. {label}"),
            None => label.into(),
        }
    }
}

/// The last levels of the microphone, newest at the end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wave {
    levels: [f32; WAVE],
    peak: f32,
    next: f64,
    /// Something was loud enough to be a voice.
    pub heard: bool,
}

impl Wave {
    /// `level` goes from 0 to 1 and `now` counts seconds. Returns whether the
    /// picture changed: at most 16 times a second.
    pub fn push(&mut self, level: f32, now: f64) -> bool {
        self.heard |= level > 0.1;
        self.peak = self.peak.max(level);
        if now < self.next {
            return false;
        }
        self.next = now + 0.064;
        let last = self.levels[WAVE - 1];
        let weight = if self.peak > last { 0.8 } else { 0.28 };
        let level = last + (self.peak - last) * weight;
        self.peak = 0.;
        self.levels.rotate_left(1);
        self.levels[WAVE - 1] = level;
        true
    }
}

/// How long the bar takes to change its size.
const GLIDE: f64 = 0.18;
/// Sound is dark on a light pill in both themes, so it is plain that Togle
/// listens.
const LISTENING: Color32 = Color32::from_rgb(0xe9, 0xec, 0xf5);
const LISTENING_INK: Color32 = Color32::from_rgb(0x0f, 0x11, 0x15);

#[derive(Clone, Copy)]
struct Glide {
    from: Vec2,
    to: Vec2,
    start: f64,
}

impl Glide {
    fn at(self, now: f64) -> (Vec2, bool) {
        let part = ((now - self.start) / GLIDE).clamp(0., 1.) as f32;
        // Close to the curve in the style sheet: quick, then slow.
        let part = 1. - (1. - part).powi(3);
        (self.from + (self.to - self.from) * part, part < 1.)
    }
}

/// Moves to a new size from wherever it is now.
fn glide(ui: &Ui, id: Id, to: Vec2) -> Vec2 {
    let now = ui.input(|input| input.time);
    let still = ui.style().animation_time == 0.;
    let glide = ui.data_mut(|data| {
        let glide = data.get_temp_mut_or_insert_with(id, || Glide {
            from: to,
            to,
            start: 0.,
        });
        if glide.to != to {
            *glide = Glide {
                from: if still { to } else { glide.at(now).0 },
                to,
                start: now,
            };
        }
        *glide
    });
    let (size, moving) = glide.at(now);
    if moving {
        ui.ctx().request_repaint();
    }
    size
}

/// Draws the bar at the lower edge of `ui`, in the middle.
pub fn voice_bar(
    ui: &mut Ui,
    id: Id,
    view: &BarView,
    open: bool,
    wave: &Wave,
) -> Option<BarAction> {
    // What floats over other apps stays dark in every theme.
    let dark = ui.ctx().style_of(egui::Theme::Dark);
    let own = UiBuilder::new().max_rect(ui.max_rect()).style(dark);
    let ui = &mut ui.new_child(own);
    let colors = palette(ui.visuals());
    let room = ui.max_rect();
    let foot = pos2(room.center().x, room.bottom());
    let place = |size: Vec2| Rect::from_min_size(foot - vec2(size.x / 2., size.y), size);
    let size = glide(ui, id.with("size"), view.size(open));
    let bar = place(size)
        .shrink(8.)
        .round_to_pixels(ui.pixels_per_point());
    let alert = view.alert();
    let listening = view.phase == BarPhase::Listening;
    let pill = listening && !open && alert.is_none();
    let (fill, edge, radius) = if pill {
        (LISTENING, LISTENING, 99.)
    } else {
        let ok = colors.line.lerp_to_gamma(colors.ok, 0.5);
        let edge = if listening { ok } else { colors.line };
        (colors.surface, edge, if open { 18. } else { 9. })
    };
    let shadow = Shadow {
        y: 1.,
        blur: 4.,
        spread: 0.,
    };
    ui.painter()
        .add(shadow.under(bar, radius, Color32::from_black_alpha(128)));
    ui.painter().rect(
        bar,
        radius as u8,
        fill,
        Stroke::new(1_f32, edge),
        StrokeKind::Inside,
    );
    // The press on the bar itself lies below the buttons of the open bar.
    let handle = if open {
        let size = if view.phase == BarPhase::Idle || listening {
            vec2(48., 12.)
        } else {
            vec2(64., 16.)
        };
        Rect::from_min_size(
            pos2(bar.center().x - size.x / 2., bar.bottom() - size.y),
            size,
        )
    } else {
        bar
    };
    let grip = ui.interact(handle, id.with("handle"), Sense::click_and_drag());
    let label = view.press_label();
    grip.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    let mut action = None;
    let words = place(view.size(true)).shrink(8.);
    let shown = ui
        .ctx()
        .animate_bool_with_time(id.with("details"), open, 0.12);
    if shown > 0. {
        let details = UiBuilder::new().id_salt("details").max_rect(words);
        let mut ui = ui.new_child(details);
        ui.set_clip_rect(bar.intersect(ui.clip_rect()));
        ui.multiply_opacity(shown);
        if !open {
            ui.disable();
        }
        action = if view.recovery() {
            recovery(&mut ui, view, colors)
        } else {
            details_of(&mut ui, view, colors)
        };
    }
    face(ui, view, open, [bar, handle], wave);
    if grip.drag_started() {
        return Some(BarAction::DragStart);
    }
    if grip.drag_stopped() {
        return Some(BarAction::DragEnd);
    }
    if grip.dragged() {
        return Some(BarAction::Drag);
    }
    if grip.clicked() {
        return Some(view.press(open));
    }
    grip.on_hover_cursor(CursorIcon::Grab);
    action
}

/// The sound, the step or the trouble: what the closed bar shows.
fn face(ui: &Ui, view: &BarView, open: bool, [bar, handle]: [Rect; 2], wave: &Wave) {
    let colors = palette(ui.visuals());
    let alert = view.alert();
    let painter = ui.painter().with_clip_rect(bar);
    let middle = handle.center();
    let listening = view.phase == BarPhase::Listening;
    let resting = matches!(view.phase, BarPhase::Idle | BarPhase::Listening);
    if resting && alert.is_none() {
        if !listening {
            let line = Rect::from_center_size(middle, vec2(32., 2.));
            painter.rect_filled(line, 1, colors.muted);
            return;
        }
        let label = view.call_hears() && !open;
        let (step, width, ink) = if open {
            (3., 2., colors.ok)
        } else {
            (5., 3., LISTENING_INK)
        };
        let span = WAVE as f32 * step - (step - width);
        let words = label.then(|| {
            painter.layout_no_wrap(
                "Call hears you".into(),
                FontId::proportional(10.),
                LISTENING_INK,
            )
        });
        let tail = words.as_ref().map_or(0., |words| words.size().x + 8.);
        let left = middle.x - (span + tail) / 2.;
        for (at, level) in wave.levels.iter().enumerate() {
            let tall = 10. * (0.2 + level.clamp(0., 1.) * 0.8);
            let center = pos2(left + at as f32 * step + width / 2., middle.y);
            let bar = Rect::from_center_size(center, vec2(width, tall));
            painter.rect_filled(bar, 2, ink);
        }
        if let Some(words) = words {
            let at = pos2(left + span + 8., middle.y - words.size().y / 2.);
            painter.galley(at, words, LISTENING_INK);
        }
        return;
    }
    let ink = match view.phase {
        BarPhase::Done => colors.ok,
        BarPhase::Busy => colors.ink,
        _ => colors.wait,
    };
    let text = alert.unwrap_or_else(|| view.stage());
    let words = painter.layout_no_wrap(text, FontId::proportional(11.), ink);
    let done = view.phase == BarPhase::Done || view.on_clipboard();
    let sign = match view.phase {
        BarPhase::Busy => 11.,
        _ if done => 12.,
        _ => 5.,
    };
    let tail = if open { 0. } else { words.size().x + 7. };
    let left = middle.x - (sign + tail) / 2.;
    let mark = Rect::from_center_size(pos2(left + sign / 2., middle.y), Vec2::splat(sign));
    if view.phase == BarPhase::Busy {
        spinner(ui, &painter, mark, colors);
    } else if done {
        Icon::Check.paint(ui, mark, ink);
    } else {
        painter.circle_filled(mark.center(), 2.5, ink);
    }
    if !open {
        let at = pos2(left + sign + 7., middle.y - words.size().y / 2.);
        painter.galley(at, words, ink);
    }
}

fn spinner(ui: &Ui, painter: &egui::Painter, place: Rect, colors: &Palette) {
    let radius = place.width() / 2. - 0.75;
    let center = place.center();
    painter.circle_stroke(center, radius, Stroke::new(1.5_f32, colors.line));
    let still = ui.style().animation_time == 0.;
    let turn = if still {
        0.
    } else {
        // Sixteen times a second is smooth enough for a mark this small.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(60));
        (ui.input(|input| input.time) / 0.9).fract() as f32
    };
    let arc = (0..=12)
        .map(|step| {
            let part = turn + step as f32 / 24. - 0.125;
            center + Vec2::angled(part * std::f32::consts::TAU) * radius
        })
        .collect::<Vec<Pos2>>();
    painter.line(arc, Stroke::new(1.5_f32, colors.accent));
}

fn close(ui: &mut Ui, label: &str, colors: &Palette) -> bool {
    let (place, press) = ui.allocate_exact_size(Vec2::splat(26.), Sense::click());
    press.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if press.hovered() {
        ui.painter()
            .circle_filled(place.center(), 13., colors.raised);
    }
    let ink = if press.hovered() {
        colors.ink
    } else {
        colors.muted
    };
    let mark = Rect::from_center_size(place.center(), Vec2::splat(14.));
    Icon::Close.paint(ui, mark, ink);
    press.clicked()
}

fn link(ui: &mut Ui, text: &str, size: f32, colors: &Palette) -> Response {
    let mut words = RichText::new(text).size(size).color(colors.accent);
    let id = ui.next_auto_id();
    if ui.ctx().read_response(id).is_some_and(|old| old.hovered()) {
        words = words.underline();
    }
    let label = Label::new(words).selectable(false).sense(Sense::click());
    let press = ui.add(label);
    press.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), text));
    press.on_hover_cursor(CursorIcon::PointingHand)
}

/// One line that ends in an ellipsis when it is too long.
fn line(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    let words = RichText::new(text).size(size).color(color);
    ui.add(Label::new(words).truncate().selectable(false))
}

/// The open bar while nothing waits for the person.
fn details_of(ui: &mut Ui, view: &BarView, colors: &Palette) -> Option<BarAction> {
    let mut action = None;
    let place = ui.max_rect();
    let inner = Rect::from_min_max(
        place.min + vec2(12., 8.),
        pos2(place.right() - 12., place.bottom() - 16.),
    );
    let long = view.long();
    let row = Rect::from_min_size(inner.min, vec2(inner.width(), 28.));
    let trouble = view.silenced() || view.unheard();
    let mut top = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(Layout::right_to_left(Align::Center)),
    );
    top.spacing_mut().item_spacing.x = 9.;
    if view.phase == BarPhase::Idle {
        top.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if view.taken {
                let link_room = 76.;
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() - link_room).max(40.));
                    let text = format!("{} is taken.", view.keys_or_name());
                    line(ui, &text, 12., colors.ink);
                });
                if link(ui, "Change key", 12., colors).clicked() {
                    action = Some(BarAction::ChangeKey);
                }
            } else if view.keys.is_empty() {
                line(ui, "Click to speak", 12., colors.ink);
            } else {
                line(
                    ui,
                    if view.hold { "Hold" } else { "Press" },
                    12.,
                    colors.ink,
                );
                key_words(ui, &view.keys, 10., 130.);
                if view.keys.len() <= 12 {
                    line(ui, "to speak", 12., colors.ink);
                }
            }
        });
    } else {
        let (label, press) = match view.phase {
            BarPhase::Listening => ("Cancel dictation", BarAction::Dismiss),
            BarPhase::Busy => ("Collapse voice bar", BarAction::Fold),
            _ => ("Close result", BarAction::Dismiss),
        };
        if close(&mut top, label, colors) {
            action = Some(press);
        }
        if view.phase == BarPhase::Listening && !view.keys.is_empty() && !trouble {
            key_words(&mut top, &view.keys, 10., 130.);
            let verb = if view.hold { "Release" } else { "Press" };
            top.spacing_mut().item_spacing.x = 5.;
            line(&mut top, verb, 10., colors.muted);
        }
        let title = view.title();
        if long {
            let room = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 5.),
                pos2(inner.right() - 35., inner.bottom()),
            );
            let mut job = LayoutJob::simple(
                title.clone(),
                FontId::proportional(12.),
                colors.ink,
                room.width(),
            );
            job.wrap.max_rows = 3;
            let words = ui.painter().layout_job(job);
            let spoken = ui.interact(room, ui.id().with("title"), Sense::hover());
            spoken.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &title));
            ui.painter().galley(room.min, words, colors.ink);
        } else {
            top.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let title = line(ui, &title, 12., colors.ink);
                let microphone = view.microphone.as_deref().unwrap_or("Microphone");
                if view.phase == BarPhase::Listening {
                    title.on_hover_text(if view.destination.is_empty() {
                        microphone.to_owned()
                    } else {
                        format!("Into {} · {microphone}", view.destination)
                    });
                }
            });
        }
    }
    let below = Rect::from_min_max(pos2(inner.left(), row.bottom() + 6.), inner.max);
    let mut note = ui.new_child(UiBuilder::new().max_rect(below));
    note.spacing_mut().item_spacing = vec2(4., 0.);
    let words = |ui: &mut Ui, text: &str| {
        let words = RichText::new(text).size(10.).color(colors.wait);
        ui.add(Label::new(words).selectable(false).wrap());
    };
    if view.silenced() {
        words(
            &mut note,
            "Unmute it on your headset or in your computer’s sound settings.",
        );
    } else if view.unheard() {
        let microphone = view.microphone.as_deref().filter(|name| !name.is_empty());
        let text = format!("Listening to {}.", microphone.unwrap_or("your microphone"));
        words(&mut note, &text);
        if link(&mut note, "Change microphone", 10., colors).clicked() {
            action = Some(BarAction::ChangeMicrophone);
        }
    } else if view.phase == BarPhase::Listening && view.in_call {
        words(&mut note, "Your call can hear you too.");
    }
    action
}

/// The open bar with a result that no field took, or with what went wrong.
fn recovery(ui: &mut Ui, view: &BarView, colors: &Palette) -> Option<BarAction> {
    let mut action = None;
    let place = ui.max_rect();
    let inner = Rect::from_min_max(
        place.min + vec2(14., 11.),
        pos2(place.right() - 14., place.bottom() - 24.),
    );
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner));
    ui.spacing_mut().item_spacing = vec2(8., 8.);
    let row = vec2(inner.width(), 28.);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        if close(ui, "Close result", colors) {
            action = Some(BarAction::Dismiss);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            line(ui, &view.title(), 12., colors.ink);
        });
    });
    if !view.message.is_empty() {
        ScrollArea::vertical()
            .id_salt("note")
            .max_height(64.)
            .show(&mut ui, |ui| {
                let words = RichText::new(&view.message).size(11.).color(colors.muted);
                ui.add(Label::new(words).selectable(false).wrap());
            });
    }
    let actions = 29.;
    let failed = if view.copy_failed { 22. } else { 0. };
    let left = inner.bottom() - ui.cursor().top() - actions - failed - 8.;
    if (!view.text.is_empty() || view.picture.is_some()) && left > 28. {
        let (space, _) = ui.allocate_exact_size(vec2(inner.width(), left), Sense::hover());
        let bg = ui.visuals().text_edit_bg_color();
        let border = Stroke::new(1_f32, colors.line);
        ui.painter().rect(space, 8, bg, border, StrokeKind::Inside);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(space.shrink(10.)));
        if let Some((texture, size)) = view.picture {
            let most = if view.text.is_empty() {
                inside.max_rect().size()
            } else {
                vec2(space.width() * 0.4, 80.)
            };
            let scale = (most / size).min_elem().min(1.);
            let size = size * scale;
            let corner = if view.text.is_empty() {
                inside.max_rect().center() - size / 2.
            } else {
                inside.max_rect().min
            };
            let spot = Rect::from_min_size(corner, size);
            let full = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
            inside.painter().image(texture, spot, full, Color32::WHITE);
            let shown = inside.interact(spot, inside.id().with("picture"), Sense::hover());
            shown.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Image, true, "Captured screenshot")
            });
            let rest = inside.max_rect().with_min_x(spot.right() + 10.);
            inside = ui.new_child(UiBuilder::new().id_salt("beside").max_rect(rest));
        }
        if !view.text.is_empty() {
            ScrollArea::vertical()
                .id_salt("words")
                .auto_shrink([false, false])
                .show(&mut inside, |ui| {
                    let words = RichText::new(&view.text).size(12.).color(colors.ink);
                    ui.add(Label::new(words).selectable(false).wrap());
                });
        }
    }
    ui.allocate_ui_with_layout(
        vec2(inner.width(), actions),
        Layout::left_to_right(Align::Center),
        |ui| {
            let waiting = !view.text.is_empty() || view.picture.is_some();
            let label = match (view.on_clipboard(), view.held(), view.text.is_empty()) {
                _ if !waiting => "Try again",
                _ if view.copying => "Copying…",
                (true, ..) => "Copy again",
                (_, true, false) => "Copy both",
                (_, true, true) => "Copy screenshot",
                _ => "Copy text",
            };
            let density = Density::Desktop;
            if small_button(ui, density, label, SmallStyle::Main, !view.copying).clicked() {
                action = Some(if waiting {
                    BarAction::Copy
                } else {
                    BarAction::Toggle
                });
            }
            if small_button(ui, density, "Dismiss", SmallStyle::Plain, true).clicked() {
                action = Some(BarAction::Dismiss);
            }
        },
    );
    if view.copy_failed {
        let words = RichText::new("Could not copy. Your result is still here.")
            .size(10.)
            .color(colors.danger);
        ui.add(Label::new(words).selectable(false).wrap());
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, RawInput};

    fn view(phase: BarPhase) -> BarView {
        BarView {
            phase,
            keys: "F9".into(),
            hold: true,
            ..BarView::default()
        }
    }

    #[test]
    fn the_closed_bar_says_what_happens_and_what_is_wrong() {
        let idle = view(BarPhase::Idle);
        assert_eq!((idle.alert(), idle.size(false)), (None, vec2(64., 28.)));
        let taken = BarView {
            taken: true,
            ..idle.clone()
        };
        assert_eq!(taken.alert().as_deref(), Some("F9 is taken"));
        assert_eq!(taken.size(false), vec2(128., 44.));
        let long = BarView {
            keys: "Ctrl+Shift+F9".into(),
            ..taken
        };
        assert_eq!(long.alert().as_deref(), Some("Shortcut taken"));

        let opening = view(BarPhase::Listening);
        assert_eq!(opening.title(), "Opening microphone…");
        let muted = BarView {
            muted: true,
            microphone: Some("Headset".into()),
            ..opening.clone()
        };
        assert_eq!(muted.alert().as_deref(), Some("Mic muted"));
        assert_eq!(muted.size(true), vec2(280., 100.));
        let quiet = BarView {
            muted: false,
            quiet: true,
            ..muted
        };
        assert_eq!(quiet.title(), "No sound yet");
        let call = BarView {
            quiet: false,
            in_call: true,
            ..quiet
        };
        assert_eq!(call.size(false), vec2(176., 44.));

        for (phase, stage) in [
            (BarPhase::Busy, "Typing…"),
            (BarPhase::Done, "Inserted"),
            (BarPhase::Ready, "No speech"),
            (BarPhase::Failed, "Try again"),
        ] {
            assert_eq!(view(phase).stage(), stage);
        }
        let ready = BarView {
            text: "Two boxes of rice".into(),
            ..view(BarPhase::Ready)
        };
        assert_eq!(ready.stage(), "Copy text");
        assert_eq!(ready.press(false), BarAction::Copy);
        assert_eq!(ready.size(true), BAR_ROOM);
        let copied = BarView {
            copied: true,
            ..ready
        };
        assert_eq!(copied.stage(), format!("Copied · {PASTE}"));
        assert_eq!(copied.title(), "Text copied");
        assert_eq!(copied.press(false), BarAction::Open);
        let long = BarView {
            message: "The words are on the clipboard. Press Ctrl+V.".into(),
            ..view(BarPhase::Done)
        };
        assert_eq!(long.size(true).y, 100.);
    }

    #[test]
    fn the_wave_follows_a_voice_quickly_and_falls_slowly() {
        let mut wave = Wave::default();
        assert!(wave.push(0.05, 1.));
        assert!(!wave.heard);
        // Between two pictures the loudest moment counts.
        assert!(!wave.push(1., 1.02));
        assert!(!wave.push(0.2, 1.04));
        assert!(wave.push(0.1, 1.07));
        assert!(wave.heard);
        assert!(wave.levels[WAVE - 1] > 0.79, "{:?}", wave.levels);
        wave.push(0., 1.2);
        assert!(wave.levels[WAVE - 1] > 0.5, "{:?}", wave.levels);
    }

    struct Stage {
        ctx: Context,
        time: f64,
    }

    impl Stage {
        fn new() -> Self {
            let ctx = Context::default();
            crate::theme::apply_desktop_style(&ctx);
            ctx.enable_accesskit();
            ctx.style_mut(|style| style.animation_time = 0.);
            Self { ctx, time: 0. }
        }

        fn frame(
            &mut self,
            view: &BarView,
            open: bool,
            events: Vec<Event>,
        ) -> (Option<BarAction>, egui::FullOutput) {
            self.time += 1.;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, BAR_ROOM)),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let mut action = None;
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        action = voice_bar(ui, Id::new("bar"), view, open, &Wave::default());
                    });
            });
            (action, output)
        }

        fn press(&mut self, view: &BarView, open: bool, label: &str) -> Option<BarAction> {
            self.frame(view, open, Vec::new());
            let (_, output) = self.frame(view, open, Vec::new());
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            let labels: Vec<_> = nodes.iter().filter_map(|(_, node)| node.label()).collect();
            let (target, _) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("no {label} in {labels:?}"));
            let request = egui::accesskit::ActionRequest {
                target: *target,
                action: egui::accesskit::Action::Click,
                data: None,
            };
            let events = vec![Event::AccessKitActionRequest(request)];
            self.frame(view, open, events).0
        }
    }

    #[test]
    fn every_state_can_be_ended_from_the_bar() {
        let mut stage = Stage::new();
        let idle = view(BarPhase::Idle);
        let toggle = Some(BarAction::Toggle);
        assert_eq!(stage.press(&idle, false, "Start dictation"), toggle);
        let taken = BarView {
            taken: true,
            ..idle
        };
        let change = Some(BarAction::ChangeKey);
        assert_eq!(stage.press(&taken, true, "Change key"), change);
        let listening = BarView {
            microphone: Some("Desk microphone".into()),
            quiet: true,
            ..view(BarPhase::Listening)
        };
        let cancel = Some(BarAction::Dismiss);
        assert_eq!(stage.press(&listening, true, "Cancel dictation"), cancel);
        let other = Some(BarAction::ChangeMicrophone);
        assert_eq!(stage.press(&listening, true, "Change microphone"), other);
        let ready = BarView {
            text: "Two boxes of rice".into(),
            message: "Press Ctrl+V to paste.".into(),
            ..view(BarPhase::Ready)
        };
        let copy = Some(BarAction::Copy);
        assert_eq!(stage.press(&ready, true, "Copy text"), copy);
        assert_eq!(stage.press(&ready, true, "Dismiss"), cancel);
        let failed = BarView {
            message: "No microphone was found.".into(),
            ..view(BarPhase::Failed)
        };
        assert_eq!(stage.press(&failed, true, "Try again"), toggle);
        let done = BarView {
            message: "Text entered".into(),
            ..view(BarPhase::Done)
        };
        assert_eq!(stage.press(&done, true, "Close result"), cancel);
        assert_eq!(stage.press(&done, false, "Dismiss dictation"), cancel);
    }

    #[test]
    fn the_words_stay_inside_the_bar_and_the_rest_is_clear() {
        let mut stage = Stage::new();
        let ready = BarView {
            text: "word ".repeat(400),
            message: "The original text field is unavailable. ".repeat(12),
            copy_failed: true,
            ..view(BarPhase::Ready)
        };
        stage.frame(&ready, true, Vec::new());
        let (_, output) = stage.frame(&ready, true, Vec::new());
        let bar = Rect::from_min_size(Pos2::ZERO, BAR_ROOM).shrink(8.);
        for shape in &output.shapes {
            let egui::Shape::Text(text) = &shape.shape else {
                continue;
            };
            let seen = text.visual_bounding_rect().intersect(shape.clip_rect);
            assert!(
                !seen.is_positive() || bar.expand(1.).contains_rect(seen),
                "{:?}: {}",
                seen,
                text.galley.text()
            );
        }
        // At rest only a small part of the surface is painted.
        let (_, output) = stage.frame(&view(BarPhase::Idle), false, Vec::new());
        let painted = output
            .shapes
            .iter()
            .map(|shape| shape.shape.visual_bounding_rect())
            .filter(|rect| rect.is_positive())
            .fold(Rect::NOTHING, Rect::union);
        assert!(
            painted.width() < 80. && painted.height() < 40.,
            "{painted:?}"
        );
    }
}
