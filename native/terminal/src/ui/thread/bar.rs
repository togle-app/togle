//! The bar over a session on the phone: who works where, and what a person
//! can do with it. Its conversation, its terminals and its task have the same
//! one. A tablet shows the parts that a phone keeps in the details.
use super::{reply::press, thread_side};
use crate::{
    theme::{Palette, display, palette, semibold},
    ui::{Density, Icon, arrow_back, edges::edges, lines::Passage, phone_page::tight},
};
use egui::{
    Context, FontId, Frame, Margin, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};
use togle_session::Provider;

const GAP: f32 = 8.;
/// How high a press can land on one of the two buttons.
const TOUCH: f32 = 42.;

pub struct AgentBar<'a> {
    /// Says where the arrow leads, such as "Back to Agents".
    pub back: &'a str,
    pub title: &'a str,
    /// The computer that the agent works on.
    pub host: &'a str,
    pub server: bool,
    /// The folder that the agent works in.
    pub folder: &'a str,
    pub agent: Option<AgentTag<'a>>,
    /// Names the task that this session belongs to.
    pub task: Option<&'a str>,
}

/// Which program works here, and with which account.
pub struct AgentTag<'a> {
    pub provider: Provider,
    /// The words beside its mark.
    pub name: &'a str,
    /// All of it, for a screen reader.
    pub full: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarAction {
    Back,
    Details,
    Task,
}

/// How much of the bar the screen has room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Room {
    /// One line with the name, and the computer below it.
    Phone,
    /// Wide and low, such as a phone on its side: all of it in one line.
    Low,
    /// Two lines: where the agent works, and what it does.
    Tablet,
}

impl Room {
    fn of(ctx: &Context) -> Self {
        let screen = ctx.content_rect().size();
        if screen.x < 600. {
            Self::Phone
        } else if screen.x > screen.y || screen.y < 620. || edges(ctx).typing {
            Self::Low
        } else {
            Self::Tablet
        }
    }
}

impl AgentBar<'_> {
    /// `tools` draws the row below the name. The three dots work only while
    /// the `details` can open.
    pub fn show(
        &self,
        ui: &mut Ui,
        details: bool,
        tools: impl FnOnce(&mut Ui),
    ) -> Option<BarAction> {
        let colors = palette(ui.visuals());
        let side = thread_side(ui.available_width()) as i8;
        let margin = Margin {
            left: side,
            right: side,
            top: 0,
            bottom: 10,
        };
        let room = Room::of(ui.ctx());
        let shown = Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(GAP, 0.);
            let mut action = self.first(ui, colors, room, details);
            if room == Room::Tablet {
                action = self.second(ui, colors).or(action);
                ui.add_space(8.);
            }
            ui.spacing_mut().interact_size.y = 32.;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                tools(ui);
            });
            action
        });
        let rect = shown.response.rect;
        let line = Stroke::new(1_f32, colors.line);
        let bottom = rect.bottom() - 0.5;
        ui.painter().hline(rect.x_range(), bottom, line);
        shown.inner
    }

    fn first(&self, ui: &mut Ui, colors: &Palette, room: Room, details: bool) -> Option<BarAction> {
        let width = ui.available_width();
        let height = if room == Room::Phone { 46. } else { TOUCH };
        let (row, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let middle = row.center().y;
        let id = response.id;
        let mut action = None;
        let button = |left: f32, width: f32| {
            Rect::from_center_size(pos2(left + width / 2., middle), vec2(width, TOUCH))
        };
        let word = (room == Room::Tablet).then(|| {
            let word = self.back.strip_prefix("Back to ").unwrap_or(self.back);
            Passage::new(ui, word, semibold(12.), colors.accent, 16., width / 3.)
        });
        let wide = word
            .as_ref()
            .map_or(32., |word| 17. + 4. + word.width() + 5.);
        let back = button(row.left(), wide.ceil());
        let arrow = press(ui, id.with("back"), back, self.back);
        if arrow_back(ui, Density::Touch, arrow).clicked() {
            action = Some(BarAction::Back);
        }
        let arrow = pos2(row.left() + 8.5, middle);
        Icon::Left.paint(ui, square(arrow, 17.), colors.accent);
        if let Some(word) = word {
            word.paint(ui, pos2(row.left() + 21., middle - 8.));
        }
        // The dots stand at the edge of the words above and below them.
        let more = button(row.right() + 8. - 36., 36.);
        let mut place = ui.new_child(UiBuilder::new().max_rect(more));
        if !details {
            place.disable();
        }
        if press(&mut place, id.with("more"), more, "Session details").clicked() {
            action = Some(BarAction::Details);
        }
        Icon::More.paint(&place, square(more.center(), 19.), colors.muted);
        let left = back.right() + GAP;
        let mut right = more.left() - GAP;
        if room == Room::Tablet {
            let chip = self.computer(ui, id, colors, pos2(left, middle), width * 0.45);
            let left = chip.right() + GAP;
            self.meta(
                ui,
                id.with("place"),
                self.folder,
                pos2(left, middle - 8.5),
                right,
            );
            return action;
        }
        if room == Room::Low {
            let most = width * 0.45;
            let wide = self.computer_width(ui, colors, most);
            let start = pos2(right - wide, middle);
            right = self.computer(ui, id, colors, start, most).left() - GAP;
        }
        if let Some(agent) = &self.agent {
            let tag = agent.show(ui, id.with("agent"), colors, right, middle, width * 0.36);
            right = tag.left() - GAP;
        }
        let title = |text| {
            let room = right - left;
            Passage::clamped(ui, text, semibold(14.), colors.ink, 19., room, 1)
        };
        let top = if room == Room::Phone {
            row.top() + 5.
        } else {
            middle - 9.5
        };
        title(self.title).show(ui, pos2(left, top), id.with("title"));
        if room == Room::Phone {
            let parts = [self.host, self.folder].map(str::trim);
            let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
            let start = pos2(left, row.top() + 24.);
            self.meta(ui, id.with("place"), &parts.join(" · "), start, right);
        }
        action
    }

    /// What the agent does, and for which task.
    fn second(&self, ui: &mut Ui, colors: &Palette) -> Option<BarAction> {
        let width = ui.available_width();
        let (row, response) = ui.allocate_exact_size(vec2(width, 26.), Sense::hover());
        let (id, middle) = (response.id, row.center().y);
        let mut right = row.right();
        let mut action = None;
        if let Some(agent) = &self.agent {
            let most = width * 0.4 - 21.;
            let name = Passage::clamped(ui, agent.full, semibold(12.), colors.muted, 16., most, 1);
            let left = (right - name.width()).floor();
            let mark = square(pos2(left - 5. - 8., middle), 16.);
            Icon::from(agent.provider).paint(ui, mark, colors.ink);
            name.show(ui, pos2(left, middle - 8.), id.with("agent"));
            right = mark.left() - GAP;
        }
        if let Some(task) = self.task {
            let words = Passage::clamped(ui, task, semibold(12.), colors.accent, 16., 160., 1);
            let left = (right - words.width()).floor();
            let place = Rect::from_min_max(pos2(left, middle - 8.), pos2(right, middle + 8.));
            if press(ui, id.with("task"), place.expand(6.), "View task").clicked() {
                action = Some(BarAction::Task);
            }
            words.paint(ui, place.min);
            right = left - GAP;
        }
        let title = tight(ui, self.title, display(20.), (24., -0.5), f32::INFINITY);
        let title = if title.width() > right - row.left() {
            // The end gives way, so the parts at the right keep their room.
            let room = right - row.left();
            Passage::clamped(ui, self.title, display(20.), colors.ink, 24., room, 1)
        } else {
            title
        };
        title.show(ui, pos2(row.left(), middle - 12.), id.with("title"));
        action
    }

    fn computer_words(&self, ui: &Ui, colors: &Palette, most: f32) -> Passage {
        let room = most - 2. * 6. - 13. - 4.;
        Passage::clamped(ui, self.host, semibold(12.), colors.accent, 16., room, 1)
    }

    fn computer_width(&self, ui: &Ui, colors: &Palette, most: f32) -> f32 {
        let words = self.computer_words(ui, colors, most);
        (2. * 6. + 13. + 4. + words.width()).ceil()
    }

    /// The computer in its own colored place, from `start` to the right.
    fn computer(&self, ui: &Ui, id: egui::Id, colors: &Palette, start: Pos2, most: f32) -> Rect {
        let words = self.computer_words(ui, colors, most);
        let size = vec2((2. * 6. + 13. + 4. + words.width()).ceil(), 22.);
        let rect = Rect::from_min_size(start - vec2(0., 11.), size);
        ui.painter().rect_filled(rect, 6, colors.accent_soft);
        let mark = pos2(rect.left() + 6. + 6.5, start.y);
        Icon::host(self.server).paint(ui, square(mark, 13.), colors.accent);
        let left = rect.left() + 6. + 13. + 4.;
        words.show(ui, pos2(left, start.y - 8.), id.with("computer"));
        rect
    }

    /// A quiet line up to `right`. It gives way in its middle.
    fn meta(&self, ui: &Ui, id: egui::Id, text: &str, start: Pos2, right: f32) {
        if text.is_empty() || right <= start.x {
            return;
        }
        let color = palette(ui.visuals()).muted;
        let font = FontId::proportional(12.);
        let room = right - start.x;
        let short = fitted(ui, text, &font, room);
        let words = Passage::clamped(ui, short, font, color, 17., room, 1);
        let place = Rect::from_min_size(start, vec2(words.width(), words.height()));
        let response = ui.interact(place, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
        words.paint(ui, start);
    }
}

impl AgentTag<'_> {
    /// Stands to the left of `right` and takes at most `most` points.
    fn show(
        &self,
        ui: &Ui,
        id: egui::Id,
        colors: &Palette,
        right: f32,
        middle: f32,
        most: f32,
    ) -> Rect {
        const SIDE: f32 = 6.;
        const MARK: f32 = 15.;
        let before = SIDE + MARK + 5.;
        let room = most - before - SIDE;
        let words = Passage::clamped(ui, self.name, semibold(12.), colors.ink, 16., room, 1);
        let size = vec2(before + words.width().ceil() + SIDE, 24.);
        let rect = Rect::from_min_size(pos2(right - size.x, middle - 12.), size);
        ui.painter().rect_filled(rect, 7, colors.accent_soft);
        let mark = square(pos2(rect.left() + SIDE + MARK / 2., middle), MARK);
        Icon::from(self.provider).paint(ui, mark, colors.ink);
        words.paint(ui, pos2(rect.left() + before, middle - 8.));
        let response = ui.interact(rect, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, self.full));
        rect
    }
}

fn square(center: egui::Pos2, side: f32) -> Rect {
    Rect::from_center_size(center, Vec2::splat(side))
}

/// Puts what comes next at the end of a wrapping row, when it is `width`
/// points wide. It goes to the next row when this one has no room for it.
pub fn at_row_end(ui: &mut Ui, width: f32) {
    let room = ui.available_size_before_wrap().x;
    if room < width {
        ui.end_row();
    }
    let room = ui.available_size_before_wrap().x;
    ui.add_space((room - width).max(0.));
}

/// The words with `…` in their middle when they are too long. The end of a
/// folder tells more than its middle.
fn fitted(ui: &Ui, text: &str, font: &FontId, width: f32) -> String {
    let fits = |text: &str| {
        let words = text.to_owned();
        let words = ui
            .painter()
            .layout_no_wrap(words, font.clone(), egui::Color32::PLACEHOLDER);
        words.size().x <= width
    };
    if fits(text) {
        return text.to_owned();
    }
    let letters: Vec<char> = text.chars().collect();
    let short = |kept: usize| {
        let (start, end) = (kept.div_ceil(2), kept / 2);
        let start = letters[..start].iter().copied();
        let end = letters[letters.len() - end..].iter();
        start.chain(['…']).chain(end.copied()).collect::<String>()
    };
    let (mut fit, mut over) = (0, letters.len());
    while fit + 1 < over {
        let middle = (fit + over) / 2;
        if fits(&short(middle)) {
            fit = middle;
        } else {
            over = middle;
        }
    }
    short(fit)
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::{BarTone, Density, SessionStatus, bar_button, bar_button_width};
    use egui::{CentralPanel, Context, RawInput, accesskit::Node};

    fn drawn(size: Vec2) -> (Vec<Node>, Rect) {
        let ctx = Context::default();
        ctx.enable_accesskit();
        crate::theme::register_fonts(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        };
        let mut place = Rect::NOTHING;
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let bar = AgentBar {
                    back: "Back to Agents",
                    title: "Review the design of the account page before the release",
                    host: "A computer with a long name",
                    server: true,
                    folder: "projects/日本語/Storefront",
                    task: Some("SHOP-12"),
                    agent: Some(AgentTag {
                        provider: Provider::Claude,
                        name: "Design · Open source · accessibility review",
                        full: "Claude Code · Design",
                    }),
                };
                bar.show(ui, true, |ui| {
                    SessionStatus::Waiting.pill(ui, Density::Touch);
                    let labels = ["YOLO off", "Open terminal"];
                    let widths = labels.map(|label| bar_button_width(ui, label));
                    ui.spacing_mut().item_spacing.x = 7.;
                    at_row_end(ui, widths[0] + 7. + widths[1]);
                    for label in labels {
                        bar_button(ui, label, BarTone::Plain, true);
                    }
                });
                place = ui.min_rect();
            });
        });
        let update = output.platform_output.accesskit_update.expect("a tree");
        (
            update.nodes.into_iter().map(|(_, node)| node).collect(),
            place,
        )
    }

    #[test]
    fn every_part_of_the_bar_fits_narrow_and_wide_phones() {
        for width in [250., 312., 360., 400., 599., 600., 900.] {
            let (nodes, place) = drawn(vec2(width, 400.));
            assert!(place.width() <= width + 0.5, "{width}: {place:?}");
            let find = |label: &str| {
                let node = nodes.iter().find(|node| {
                    node.label().is_some_and(|name| name == label)
                        || node.value().is_some_and(|name| name == label)
                });
                node.and_then(Node::bounds)
                    .unwrap_or_else(|| panic!("{label} at {width}"))
            };
            let back = find("Back to Agents");
            let title = find("Review the design of the account page before the release");
            let agent = find("Claude Code · Design");
            let more = find("Session details");
            assert!(back.x1 <= title.x0 && title.x1 <= agent.x0 && agent.x1 <= more.x0);
            assert!(title.x1 - title.x0 >= 40., "{width}: {title:?}");
            let open = find("Open terminal");
            let edge = f64::from(width - thread_side(width));
            assert!((open.x1 - edge).abs() <= 1., "{width}: {open:?}");
        }
    }

    #[test]
    fn a_tablet_shows_the_computer_the_folder_and_the_task() {
        let titled = "Review the design of the account page before the release";
        for size in [vec2(700., 1000.), vec2(1000., 1400.)] {
            let (nodes, place) = drawn(size);
            assert!(place.width() <= size.x + 0.5, "{place:?}");
            let find = |label: &str| {
                let is = |name: Option<&str>| name.is_some_and(|name| name == label);
                let mut nodes = nodes.iter();
                let node = nodes.find(|node| is(node.label()) || is(node.value()));
                node.and_then(Node::bounds)
                    .unwrap_or_else(|| panic!("{label} at {size:?}"))
            };
            let back = find("Back to Agents");
            let computer = find("A computer with a long name");
            let folder = find("projects/日本語/Storefront");
            let more = find("Session details");
            assert!(back.x1 <= computer.x0 && computer.x1 <= folder.x0 && folder.x1 <= more.x0);
            // The second line has the name, its task and the agent.
            let (title, task) = (find(titled), find("View task"));
            let agent = find("Claude Code · Design");
            assert!(title.y0 >= back.y1 - 1. && title.x1 <= task.x0 && task.x1 <= agent.x0);
            assert!(find("Open terminal").y0 >= title.y1);
        }
        // On its side a phone has no room for the second line.
        let (nodes, _) = drawn(vec2(900., 400.));
        let has = |label: &str| nodes.iter().any(|node| node.label() == Some(label));
        assert!(!has("View task") && !has("projects/日本語/Storefront"));
    }

    #[test]
    fn a_long_place_keeps_its_start_and_its_end() {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let font = FontId::proportional(12.);
                let short = |text, width| fitted(ui, text, &font, width);
                assert_eq!(short("PC · App", 160.), "PC · App");
                let text = "Рабочая машина · projects/日本語/Storefront";
                let place = short(text, 119.);
                assert!(place.starts_with('Р') && place.contains('…'), "{place}");
                assert!(place.ends_with("front"), "{place}");
                assert_eq!(short(text, 1.), "…");
            });
        });
    }
}
