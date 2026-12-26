//! The parts of the small box that opens over any app to give work to an
//! agent: buttons that open a list, tags that can be taken out, and one field
//! that grows with its words.
use super::{
    AgentMark, Symbol,
    banner::{next_key, place},
    conversation::keys::submitted,
    menu::list,
};
use crate::{
    pages::{
        route::warning,
        tree::form::{Choices, Fields},
    },
    theme::{Palette, palette},
    view::{self, *},
};
use egui::{
    Align, Frame, Layout, Margin, Popup, PopupCloseBehavior, PopupKind, Rect, ScrollArea, Stroke,
    StrokeKind, Ui, vec2,
};
use taffy::prelude::AlignItems;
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

/// How high a list and what stands beside it are.
const HIGH: f32 = 40.;
/// The list in the part of the page that shows it.
const LIST: &str = "list";

/// The fields of the dialogs for new work, as a narrow window has them. The
/// box is never wide, also where it lies over a wide window.
fn fields(ui: &Ui) -> Fields {
    let mut form = Fields::new(ui.ctx());
    form.narrow = true;
    form
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickMark {
    None,
    Computer,
    Folder,
    Agent(Provider),
}

impl PickMark {
    fn draw<'a>(self, p: &'static Palette) -> Option<El<'a, ()>> {
        Some(match self {
            Self::None => return None,
            Self::Computer => icon(Symbol::Monitor, 17.),
            Self::Folder => icon(Symbol::Folder, 17.),
            Self::Agent(provider) => tool_mark(p, AgentMark::from(provider), 18.),
        })
    }
}

/// A `select` with the choice in use, as wide as the room that is left. Its
/// list hangs below it.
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
    fn draw<'a>(self, form: Fields, enabled: bool) -> El<'a, ()> {
        let mark = self.mark.draw(form.p);
        if !self.arrow {
            // Nobody has to choose, so it only says what it is.
            return row()
                .min_h(HIGH)
                .gap(6.)
                .font(12.5, 480)
                .ink(form.p.muted)
                .nowrap()
                .maybe(mark)
                .kid(text(self.text).ellipsis())
                .label(format!("{}: {}", self.name, self.text));
        }
        let list = form
            .choose(LIST, self.name, &Choices::new([self.text], Some(0)))
            .when(mark.is_some(), |el| el.pad((10., 23., 10., 42.)))
            .when(!self.hint.is_empty(), |el| el.tip(self.hint))
            .disabled(!enabled);
        let mark = mark.map(|mark| {
            let mark = mark.at(Some(11.), None, None, Some(11.));
            mark.when(!enabled, |el| el.opacity(0.7))
        });
        block().kid(list).maybe(mark)
    }

    /// Shows the button and, while it is open, the rows of its list.
    pub fn show<R>(
        self,
        ui: &mut Ui,
        enabled: bool,
        reach: &mut Reach,
        rows: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let page = self.draw(fields(ui), enabled);
        let seen = view::show_flow(ui, page.id(("pick", self.name)));
        // Only what has a list has an answer.
        let button = seen.answer(LIST)?.clone();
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
        let widest = if self.paths { 530_f32 } else { 306. };
        let widest = widest.max(button.rect.width() - 14.);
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
    enabled: bool,
) -> Option<T> {
    let choices = choices.map(|(choice, words)| (choice, words, None));
    let choices = seg(view::colors(ui), &value, choices, |choice| choice);
    let page = row().min_h(HIGH).kid(choices.disabled(!enabled));
    let laid = lay(ui, page.id("switch"), None, None);
    let rect = Rect::from_min_size(ui.cursor().min, laid.size());
    let seen = laid.show(ui, rect.min);
    ui.advance_cursor_after_rect(rect);
    seen.actions.into_iter().find(|choice| *choice != value)
}

/// Something that goes with the task. Returns whether someone took it out.
pub fn tag(ui: &mut Ui, words: &str, remove: &'static str) -> bool {
    let p = view::colors(ui);
    let cross = press(p)
        .m((-3., -4., -3., 0.))
        .to_end()
        .pad(3.)
        .no_shrink()
        .ink(p.muted)
        .kid(icon(Symbol::SmallX, 14.))
        .label(remove)
        .tip(remove)
        .on(());
    let line = flex()
        .align(AlignItems::CENTER)
        .gap(8.)
        .pad((10., 12.))
        .radius(9.)
        .fill(p.raised)
        .px(13.)
        .kids([text(words).ellipsis().tip(words), cross]);
    place(ui, ("tag", remove), line).is_some()
}

/// A muted line of the box.
pub fn context(ui: &mut Ui, words: &str) {
    let line = small(view::colors(ui), words);
    let key = next_key(ui);
    place::<()>(ui, key, line);
}

/// What went wrong.
pub fn trouble(ui: &mut Ui, words: &str) {
    let line = warning(view::colors(ui), words).m(0.).alert();
    let key = next_key(ui);
    place::<()>(ui, key, line);
}

/// The words of the task, with Attach and the main button below them.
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

#[derive(Clone, Copy, PartialEq)]
enum Press {
    Attach,
    Send,
}

impl TaskField<'_> {
    pub fn show(self, ui: &mut Ui, text: &mut String) -> Written {
        let form = fields(ui);
        let p = form.p;
        let id = ui.make_persistent_id("task-words");
        // Enter sends before the field can take it as a new line.
        let enter = !self.busy && submitted(ui, id).is_some();
        let ready = self.ready && !self.busy;
        // A long paste stays whole. Its first part alone never goes out.
        let words = form.area(id, "Task", text, self.hint).disabled(self.busy);
        let attach = self.attaches.then(|| attach(p).disabled(self.busy));
        let send = btn(p, Look::Primary, self.button)
            .to_end()
            .disabled(!ready)
            .id("send")
            .on(Press::Send);
        let foot = row().gap(8.).maybe(attach).kid(send);
        let page = col()
            .align(AlignItems::STRETCH)
            .gap(10.)
            .kids([words, foot]);
        let pressed = place(ui, "task-field", page);
        if self.focus {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        Written {
            attach: pressed == Some(Press::Attach),
            send: ready && (enter || pressed == Some(Press::Send)),
        }
    }
}

/// The quiet control for files of the dialogs for new work.
fn attach<'a>(p: &'static Palette) -> El<'a, Press> {
    press(p)
        .gap(5.)
        .pad((7., 6.))
        .font(12., 510)
        .ink(p.muted)
        .kids([icon(Symbol::Paperclip, 14.), text("Attach files")])
        .id("attach")
        .on(Press::Attach)
}

/// The room around the parts of the box, and the gaps between them. The
/// window behind it has the color.
pub fn task_box<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> (R, f32) {
    let shown = Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8., 10.);
        ui.set_width(ui.available_width());
        content(ui)
    });
    (shown.inner, shown.response.rect.height())
}

/// The line around the window. It is drawn last, over every part.
pub fn outline(ui: &Ui, window: Rect) {
    let line = Stroke::new(1_f32, palette(ui.visuals()).border);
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
        let part = |enabled| move |ui: &mut Ui| switch(ui, choices, false, enabled);
        assert_eq!(stage.press("New task", part(true)), None);
        assert_eq!(stage.press("Existing task", part(true)), Some(true));
        assert_eq!(stage.press("Existing task", part(false)), None);
        let shown = stage.show(part(true));
        let [first, second] = ["Existing task", "New task"].map(|name| shown.at(name));
        assert!(first.right() <= second.left() && (first.top() - second.top()).abs() < 1.);
    }

    #[test]
    fn a_choice_without_a_list_only_says_what_it_is() {
        let stage = Stage::new(WIDTH);
        let part = |arrow, enabled| {
            move |ui: &mut Ui| {
                let pick = Pick {
                    name: "Folder",
                    text: "storefront",
                    hint: "",
                    mark: PickMark::Folder,
                    arrow,
                    paths: true,
                };
                let mut reach = Reach::default();
                let open = pick.show(ui, enabled, &mut reach, |ui| {
                    MenuItem::new("Choose…").show(ui, true);
                });
                open.is_some()
            }
        };
        assert!(stage.show(part(false, true)).has("Folder: storefront"));
        assert!(!stage.press("Folder: storefront", part(false, true)));
        assert!(!stage.press("Folder: storefront", part(true, false)));
        assert!(stage.press("Folder: storefront", part(true, true)));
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
