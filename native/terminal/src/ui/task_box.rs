//! The parts of the small box that opens over any app to give work to an
//! agent: buttons that open a list, tags that can be taken out, and one field
//! that grows with its words. The sizes are those of `.taskbox` in
//! `src/renderer/src/design.css`.
use super::{
    Density, Icon,
    conversation::{editor::Editor, keys::submitted},
    glyph::Glyph,
    lines::Passage,
    menu::list,
    page::{ButtonStyle, Compact, Face},
};
use crate::theme::{palette, primary, semibold};
use egui::{
    Align, FontId, Frame, Layout, Margin, Popup, PopupCloseBehavior, PopupKind, Rect, Response,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::Provider;

/// The box and its window at their widest and tallest.
pub const WIDTH: f32 = 600.;
pub const TALLEST: f32 = 460.;
pub const LOWEST: f32 = 84.;
/// The room a list keeps from the edge of the window.
const EDGE: f32 = 8.;

/// How far down an open list reaches. The window is as tall while it is open.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Reach {
    pub bottom: f32,
}

impl Reach {
    /// The height of the window for a box of this height.
    pub fn height(self, content: f32) -> f32 {
        content.max(self.bottom).ceil().clamp(LOWEST, TALLEST)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickMark {
    None,
    Computer,
    Agent(Provider),
}

/// A small button with the choice in use. Its list hangs below it.
#[derive(Clone, Copy, Debug)]
pub struct Pick<'a> {
    /// What it chooses, for a screen reader.
    pub name: &'a str,
    pub text: &'a str,
    /// All of it, for a pointer that rests on it.
    pub hint: &'a str,
    pub mark: PickMark,
    /// There is a list to choose from.
    pub arrow: bool,
    /// The list shows paths and can be wider.
    pub paths: bool,
}

impl Pick<'_> {
    fn button(self, ui: &mut Ui, enabled: bool) -> Response {
        let colors = palette(ui.visuals());
        let (pad, gap) = (8., 5.);
        let mark = if self.mark == PickMark::None {
            0.
        } else {
            14. + gap
        };
        let arrow = if self.arrow { 10. + gap } else { 0. };
        let room = ui.available_width() - 2. * pad - mark - arrow;
        let words = Passage::clamped(
            ui,
            self.text,
            semibold(12.),
            colors.ink,
            17.,
            room.max(24.),
            1,
        );
        let size = vec2(words.width() + 2. * pad + mark + arrow, 23.);
        let (id, rect) = ui.allocate_space(size.round());
        let mut chip = ui.new_child(UiBuilder::new().max_rect(rect));
        if !enabled {
            chip.disable();
        }
        let response = chip.interact(rect, id, Sense::click());
        let said = if self.text.is_empty() {
            self.name.to_owned()
        } else {
            format!("{}: {}", self.name, self.text)
        };
        response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, enabled, &said));
        if !chip.is_rect_visible(rect) {
            return response;
        }
        let edge = if response.has_focus() {
            colors.accent
        } else if enabled && response.hovered() {
            colors.muted
        } else {
            colors.line
        };
        let line = Stroke::new(1_f32, edge);
        chip.painter()
            .rect(rect, 8, colors.surface, line, StrokeKind::Inside);
        let middle = rect.center().y;
        let place = pos2(rect.left() + pad + 7., middle);
        let place = Rect::from_center_size(place, Vec2::splat(14.));
        match self.mark {
            PickMark::None => {}
            PickMark::Computer => Glyph::Monitor.paint(chip.painter(), place, colors.ink),
            PickMark::Agent(provider) => Icon::from(provider).paint(&chip, place, colors.ink),
        }
        if self.arrow {
            let place = pos2(rect.right() - pad - 5., middle);
            let place = Rect::from_center_size(place, Vec2::splat(10.));
            Icon::Down.paint(&chip, place, colors.ink);
        }
        let start = pos2(rect.left() + pad + mark, middle - words.height() / 2.);
        words.paint(&chip, start);
        if self.hint.is_empty() {
            response
        } else {
            response.on_hover_text(self.hint)
        }
    }

    /// Shows the button and, while it is open, the rows of its list.
    pub fn show<R>(
        self,
        ui: &mut Ui,
        enabled: bool,
        reach: &mut Reach,
        rows: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let button = self.button(ui, enabled);
        if !self.arrow {
            return None;
        }
        // Every opening is a new area, so that the first frame of it measures
        // the rows and stays invisible while the window grows.
        let key = button.id.with("opening");
        let mut opening: Opening = ui.data(|data| data.get_temp(key)).unwrap_or_default();
        if button.clicked() {
            opening.open = !opening.open;
            opening.count += u64::from(opening.open);
        }
        opening.open &= enabled;
        if !opening.open {
            ui.data_mut(|data| data.insert_temp(key, opening));
            return None;
        }
        let top = button.rect.bottom() + 4.;
        let most = (TALLEST - top - EDGE - 14.).clamp(80., 360.);
        let popup = Popup::from_response(&button)
            .id(button.id.with(("list", opening.count)))
            .kind(PopupKind::Menu)
            .layout(Layout::top_down_justified(Align::Min))
            .align_alternatives(&[])
            .gap(4.)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .open_bool(&mut opening.open);
        let widest = if self.paths { 530. } else { 306. };
        let mut tall = 0.;
        let answer = list(popup, &button, widest, |ui| {
            // It takes the height of its rows, also while the window is lower.
            let shown = ScrollArea::vertical()
                .max_height(most)
                .min_scrolled_height(most)
                .auto_shrink([false, true])
                .show(ui, rows);
            tall = shown.content_size.y.min(shown.inner_rect.height()).max(1.);
            shown.inner
        });
        reach.bottom = reach.bottom.max(top + tall + 14. + EDGE);
        ui.data_mut(|data| data.insert_temp(key, opening));
        answer
    }
}

/// Whether the list of one button is open, and how often it was.
#[derive(Clone, Copy, Default)]
struct Opening {
    count: u64,
    open: bool,
}

/// Closes every list, for example when the box is put away.
pub fn close_lists(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove_by_type::<Opening>());
}

/// Two choices side by side, as wide as their words. Returns the one that was
/// pressed.
pub fn switch<T: Copy + PartialEq>(
    ui: &mut Ui,
    choices: [(T, &str); 2],
    value: T,
    enabled: [bool; 2],
) -> Option<T> {
    let colors = palette(ui.visuals());
    let words = choices.map(|(choice, label)| {
        let ink = if choice == value {
            primary(ui.visuals(), true, false).1
        } else {
            colors.muted
        };
        Passage::new(ui, label, semibold(12.), ink, 17., f32::INFINITY)
    });
    let half = words
        .iter()
        .map(|w| w.width())
        .fold(0., f32::max)
        .ceil()
        .max(60.);
    let size = vec2(2. * (half + 18.) + 2., 33.);
    let (id, rect) = ui.allocate_space(size);
    let line = Stroke::new(1_f32, colors.line);
    let inner = rect.shrink(1.);
    let mut pressed = None;
    for (index, (words, (choice, label))) in words.into_iter().zip(choices).enumerate() {
        let left = inner.left() + index as f32 * inner.width() / 2.;
        let place = Rect::from_min_size(pos2(left, inner.top()), inner.size() * vec2(0.5, 1.));
        let mut part = ui.new_child(UiBuilder::new().max_rect(place));
        if !enabled[index] {
            part.disable();
        }
        let response = part.interact(place, id.with(index), Sense::click());
        let on = choice == value;
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, enabled[index], on, label)
        });
        if on {
            let (fill, _) = primary(part.visuals(), true, false);
            let mut round = egui::CornerRadius::same(7);
            if index == 0 {
                (round.ne, round.se) = (0, 0);
            } else {
                (round.nw, round.sw) = (0, 0);
            }
            part.painter().rect_filled(place, round, fill);
        }
        if response.has_focus() {
            let ring = Stroke::new(1_f32, colors.accent);
            part.painter()
                .rect_stroke(place, 7, ring, StrokeKind::Inside);
        }
        let start = place.center() - vec2(words.width(), words.height()) / 2.;
        words.paint(&part, start);
        if response.clicked() && !on {
            pressed = Some(choice);
        }
    }
    ui.painter().rect_stroke(rect, 8, line, StrokeKind::Inside);
    pressed
}

/// Something that goes with the task. Returns whether someone took it out.
pub fn tag(ui: &mut Ui, words: &str, remove: &'static str) -> bool {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let font = FontId::proportional(12.);
    let shown = Passage::clamped(ui, words, font, colors.muted, 17., width - 44., 1);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.), Sense::hover());
    let line = Stroke::new(1_f32, colors.line);
    ui.painter()
        .rect(rect, 8, colors.bg, line, StrokeKind::Inside);
    let start = pos2(rect.left() + 11., rect.center().y - shown.height() / 2.);
    shown.show(ui, start, response.id.with("words"));
    let place = pos2(rect.right() - 16., rect.center().y);
    let place = Rect::from_center_size(place, Vec2::splat(18.));
    let cross = ui.interact(place, response.id.with("remove"), Sense::click());
    cross.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), remove));
    let ink = if cross.hovered() || cross.has_focus() {
        colors.ink
    } else {
        colors.muted
    };
    let mark = Rect::from_center_size(place.center(), Vec2::splat(10.));
    Glyph::Close.paint(ui.painter(), mark, ink);
    cross.on_hover_text(remove).clicked()
}

/// A muted line of the box.
pub fn context(ui: &mut Ui, text: &str) -> Response {
    let ink = palette(ui.visuals()).muted;
    super::paragraph(ui, text, FontId::proportional(12.), ink, 17.)
}

/// What went wrong.
pub fn trouble(ui: &mut Ui, text: &str) -> Response {
    let ink = palette(ui.visuals()).danger;
    super::paragraph(ui, text, FontId::proportional(12.), ink, 17.)
}

/// The words of the task, with Attach before and the main button after them.
#[derive(Clone, Copy, Debug)]
pub struct TaskField<'a> {
    pub hint: &'a str,
    /// Files can go with it.
    pub attaches: bool,
    pub button: &'a str,
    /// The button works, and so does Enter.
    pub ready: bool,
    pub busy: bool,
    /// Take the keyboard now.
    pub focus: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub attach: bool,
    pub send: bool,
}

impl TaskField<'_> {
    pub fn show(self, ui: &mut Ui, text: &mut String) -> Written {
        let colors = palette(ui.visuals());
        let id = ui.make_persistent_id("task-words");
        let mut written = Written::default();
        let width = ui.available_width();
        let main = Face::action(ui, Density::Desktop, self.button, ButtonStyle::Primary);
        let button = main.size;
        let attach = if self.attaches { 36. + 8. } else { 0. };
        let left = if self.attaches { 7. } else { 11. };
        let room = width - left - attach - 8. - button.x - 7.;
        let editor = Editor {
            id,
            hint: self.hint,
            label: "Task",
            size: 13.,
            lowest: button.y,
            tallest: 140.,
            // A long paste stays whole. Its first part alone never goes out.
            limit: usize::MAX,
        };
        // Enter sends before the field can take it as a new line.
        let enter = !self.busy && submitted(ui, id).is_some();
        let tall = editor.height(ui, text, room);
        let (rect, _) = ui.allocate_exact_size(vec2(width, tall + 14.), Sense::hover());
        let focused = ui.memory(|memory| memory.has_focus(id));
        let edge = if focused { colors.accent } else { colors.line };
        let line = Stroke::new(1_f32, edge);
        ui.painter()
            .rect(rect, 10, colors.bg, line, StrokeKind::Inside);
        let foot = rect.bottom() - 7.;
        if self.attaches {
            let face = Face::compact(ui, "", Compact::Ghost)
                .named("Attach files".to_owned())
                .hint("Attach files");
            let size = vec2(36., 28.);
            let at = pos2(rect.left() + left, foot - (button.y + size.y) / 2.);
            let place = Rect::from_min_size(at, size);
            let pressed = face.place(ui, id.with("attach"), place, !self.busy);
            let mark = Rect::from_center_size(place.center(), Vec2::splat(18.));
            let ink = if self.busy { colors.muted } else { colors.ink };
            Glyph::Plus.paint(ui.painter(), mark, ink);
            written.attach = pressed.clicked();
        }
        let start = rect.min + vec2(left + attach, 7.);
        let place = Rect::from_min_size(start, vec2(room, tall));
        let mut words = ui.new_child(UiBuilder::new().max_rect(place));
        if self.busy {
            words.disable();
        }
        editor.show(&mut words, place, text);
        if self.focus {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let at = pos2(rect.right() - 7. - button.x, foot - button.y);
        let place = Rect::from_min_size(at, button);
        let ready = self.ready && !self.busy;
        let pressed = main.place(ui, id.with("send"), place, ready);
        written.send = ready && (pressed.clicked() || enter);
        written
    }
}

/// The box itself: its border, its room, and the gaps between its parts.
pub fn task_box<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> (R, f32) {
    let colors = palette(ui.visuals());
    let shown = Frame::new()
        .fill(colors.surface)
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 12,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 8.);
            ui.set_width(ui.available_width());
            content(ui)
        });
    (shown.inner, shown.response.rect.height())
}

/// The line around the window. It is drawn last, over every part.
pub fn outline(ui: &Ui, window: Rect) {
    let line = Stroke::new(1_f32, palette(ui.visuals()).line);
    ui.painter()
        .rect_stroke(window, 0, line, StrokeKind::Inside);
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::{MenuItem, stage::Stage};
    use std::cell::RefCell;

    fn agent(ui: &mut Ui, rows: usize) -> (Reach, Option<usize>) {
        let mut reach = Reach::default();
        let pick = Pick {
            name: "Agent",
            text: "Claude Code",
            hint: "",
            mark: PickMark::Agent(Provider::Claude),
            arrow: true,
            paths: false,
        };
        let chosen = pick.show(ui, true, &mut reach, |ui| {
            let mut chosen = None;
            for index in 0..rows {
                let label = format!("Account {index}");
                let row = MenuItem::new(&label).checked(index == 0).note("Ready");
                if row.show(ui, true) {
                    chosen = Some(index);
                }
            }
            chosen
        });
        (reach, chosen.flatten())
    }

    #[test]
    fn a_list_hangs_below_its_button_and_the_window_grows_with_it() {
        let stage = Stage::new(WIDTH);
        let closed = stage.show(|ui| agent(ui, 2));
        assert_eq!(closed.answer, (Reach::default(), None));
        assert_eq!(closed.answer.0.height(60.2), LOWEST);
        assert_eq!(closed.answer.0.height(150.2), 151.);
        assert!(!closed.has("Account 1"));

        stage.press("Agent: Claude Code", |ui| agent(ui, 2));
        let open = stage.show(|ui| agent(ui, 2));
        let button = open.at("Agent: Claude Code");
        let last = open.at("Account 1");
        assert!(open.at("Account 0").top() > button.bottom());
        let needed = open.answer.0.height(60.);
        let room = last.bottom() + EDGE..last.bottom() + 40.;
        assert!(room.contains(&needed), "{needed} in {room:?}, {button:?}");

        assert_eq!(stage.press("Account 1", |ui| agent(ui, 2)).1, Some(1));
        assert!(!stage.show(|ui| agent(ui, 2)).has("Account 1"));
    }

    #[test]
    fn a_long_list_never_makes_the_window_taller_than_the_box_can_be() {
        let stage = Stage::new(WIDTH);
        stage.press("Agent: Claude Code", |ui| agent(ui, 40));
        let open = stage.show(|ui| agent(ui, 40));
        assert!(open.answer.0.bottom <= TALLEST, "{:?}", open.answer.0);
        assert!(open.answer.0.bottom > TALLEST - 80.);
    }

    #[test]
    fn the_switch_answers_only_when_the_other_choice_is_pressed() {
        let stage = Stage::new(WIDTH);
        let choices = [(true, "Existing task"), (false, "New task")];
        let part = |enabled| move |ui: &mut Ui| switch(ui, choices, false, [enabled, true]);
        assert_eq!(stage.press("New task", part(true)), None);
        assert_eq!(stage.press("Existing task", part(true)), Some(true));
        assert_eq!(stage.press("Existing task", part(false)), None);
        let shown = stage.show(part(true));
        let [first, second] = ["Existing task", "New task"].map(|name| shown.at(name));
        assert!((first.width() - second.width()).abs() < 1. && first.right() <= second.left());
    }

    #[test]
    fn a_tag_goes_out_with_its_cross() {
        let stage = Stage::new(WIDTH);
        let words =
            "Task · Compare the two reports of the week and write down what changed in them";
        let part = |ui: &mut Ui| tag(ui, words, "Unlink task");
        assert!(!stage.show(part).answer);
        assert!(stage.press("Unlink task", part));
    }

    #[test]
    fn the_field_sends_only_when_there_is_something_to_send() {
        let text = RefCell::new(String::from("Fix the test"));
        let stage = Stage::new(WIDTH);
        let part = |ready, busy| {
            let text = &text;
            move |ui: &mut Ui| {
                let field = TaskField {
                    hint: "Say what to do",
                    attaches: true,
                    button: "Start",
                    ready,
                    busy,
                    focus: false,
                };
                field.show(ui, &mut text.borrow_mut())
            }
        };
        assert!(stage.press("Start", part(true, false)).send);
        assert!(!stage.press("Start", part(false, false)).send);
        assert!(!stage.press("Start", part(true, true)).send);
        assert!(stage.press("Attach files", part(false, false)).attach);
        assert!(!stage.press("Attach files", part(true, true)).attach);

        let low = stage.show(part(true, false)).at("Start");
        *text.borrow_mut() = "line\n".repeat(30);
        let high = stage.show(part(true, false)).at("Start");
        assert!(high.bottom() > low.bottom() + 90. && high.bottom() < low.bottom() + 130.);
    }
}
