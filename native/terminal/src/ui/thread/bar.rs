//! The bar of an agent on a phone. Its conversation and its terminal have the
//! same one, so a shell changes what is below the bar and never the bar.
use super::{super::Icon, reply::press, thread_side};
use crate::{
    theme::{Palette, palette, semibold},
    ui::{Density, arrow_back, lines::Passage},
};
use egui::{
    FontId, Frame, Margin, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2,
    vec2,
};
use togle_session::Provider;

const GAP: f32 = 8.;
/// The arrow back and the three dots reach this far up and down.
const TOUCH: f32 = 42.;

pub struct AgentBar<'a> {
    /// Says where the arrow leads.
    pub back: &'a str,
    pub title: &'a str,
    /// The computer, and the folder that the agent works in.
    pub place: &'a str,
    pub agent: Option<AgentTag<'a>>,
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
        let shown = Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(GAP, 0.);
            let action = self.name(ui, colors, details);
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

    fn name(&self, ui: &mut Ui, colors: &Palette, details: bool) -> Option<BarAction> {
        let width = ui.available_width();
        let (row, response) = ui.allocate_exact_size(vec2(width, 46.), Sense::hover());
        let middle = row.center().y;
        let id = response.id;
        let mut action = None;
        let button = |left: f32, width: f32| {
            Rect::from_center_size(pos2(left + width / 2., middle), vec2(width, TOUCH))
        };
        let back = button(row.left(), 32.);
        let arrow = press(ui, id.with("back"), back, self.back);
        if arrow_back(ui, Density::Touch, arrow).clicked() {
            action = Some(BarAction::Back);
        }
        let arrow = pos2(row.left() + 8.5, middle);
        Icon::Left.paint(ui, square(arrow, 17.), colors.accent);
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
        let mut right = more.left() - GAP;
        if let Some(agent) = &self.agent {
            let tag = agent.show(ui, id.with("agent"), colors, right, middle, width * 0.36);
            right = tag.left() - GAP;
        }
        let left = back.right() + GAP;
        let room = right - left;
        let line = |text: &str, font, color, height| {
            Passage::clamped(ui, text, font, color, height, room, 1)
        };
        let title = line(self.title, semibold(14.), colors.ink, 19.);
        title.show(ui, pos2(left, row.top() + 5.), id.with("title"));
        let font = FontId::proportional(12.);
        let place = fitted(ui, self.place, &font, room);
        let place = line(&place, font, colors.muted, 17.);
        let start = pos2(left, row.top() + 24.);
        let words = Rect::from_min_size(start, vec2(place.width(), place.height()));
        let response = ui.interact(words, id.with("place"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, self.place));
        place.paint(ui, start);
        action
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

    fn drawn(width: f32) -> (Vec<Node>, Rect) {
        let ctx = Context::default();
        ctx.enable_accesskit();
        crate::theme::register_fonts(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 400.))),
            ..Default::default()
        };
        let mut place = Rect::NOTHING;
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let bar = AgentBar {
                    back: "Back to Agents",
                    title: "Review the design of the account page before the release",
                    place: "A computer with a long name · projects/日本語/Storefront",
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
        for width in [250., 312., 360., 400., 600.] {
            let (nodes, place) = drawn(width);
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
