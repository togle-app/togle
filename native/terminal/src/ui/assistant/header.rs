//! The top of the assistant. It names the computer that answers, so a
//! question never goes somewhere unexpected.
use crate::{
    theme::{display, palette, semibold},
    ui::{Density, GeniMark, Icon, ToolbarIcon},
};
use egui::{
    Label, Rect, Response, RichText, Sense, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};

/// The top of the desktop panel.
pub struct Header<'a> {
    pub mark: GeniMark,
    pub name: &'a str,
    pub host: &'a str,
    /// Absent until an AI account is connected.
    pub model: Option<&'a str>,
}

impl Header<'_> {
    /// Returns true when the person closes the panel.
    pub fn show(self, ui: &mut Ui) -> bool {
        let muted = palette(ui.visuals()).muted;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.), Sense::hover());
        self.mark.paint(ui, row.left_center() + vec2(32., 0.), 28.);
        let close = Rect::from_center_size(row.right_center() - vec2(26., 0.), vec2(30., 30.));
        let words = Rect::from_min_max(
            pos2(row.left() + 55., row.top() + 14.),
            pos2(close.left() - 4., row.bottom()),
        );
        // Children keep their place. A scope would move the next row up.
        let mut left = ui.new_child(UiBuilder::new().max_rect(words));
        left.spacing_mut().item_spacing.y = 1.;
        let title = RichText::new(format!("Ask {}", self.name)).font(display(15.));
        left.add(Label::new(title).truncate());
        let place = match self.model {
            Some(model) => format!("Runs on {} · {model}", self.host),
            None => format!("Runs on {}", self.host),
        };
        let detail = RichText::new(&place).size(11.5).color(muted);
        left.add(Label::new(detail).truncate()).on_hover_text(place);
        let mut right = ui.new_child(UiBuilder::new().max_rect(close));
        let label = format!("Close {}", self.name);
        ToolbarIcon::Close
            .show(&mut right, Density::Desktop, false, &label)
            .clicked()
    }
}

/// The top of the phone's page.
pub struct PageHeader<'a> {
    pub name: &'a str,
    pub place: Place<'a>,
}

pub enum Place<'a> {
    /// The chosen computer. Its row opens the list of computers.
    Host {
        name: &'a str,
        server: bool,
        /// The computer confirmed on this visit that the phone may use it.
        verified: bool,
        model: Option<&'a str>,
        enabled: bool,
    },
    /// No computer is chosen yet.
    Status { text: &'a str, online: bool },
}

impl PageHeader<'_> {
    /// Returns true when the person wants to choose another computer.
    pub fn show(self, ui: &mut Ui) -> bool {
        let colors = palette(ui.visuals());
        ui.add_space(14.);
        let title = RichText::new(format!("Ask {}", self.name))
            .font(display(24.))
            .color(colors.ink);
        ui.allocate_ui(vec2(ui.available_width(), 29.), |ui| {
            ui.set_min_height(29.);
            ui.add(Label::new(title).truncate());
        });
        ui.add_space(3.);
        let changed = match self.place {
            Place::Host {
                name,
                server,
                verified,
                model,
                enabled,
            } => {
                let role = if server { "VPS" } else { "Computer" };
                let (words, spoken) = if verified {
                    let words = format!("Runs on {name}");
                    (words, format!("{} runs on {name}", self.name))
                } else {
                    (name.to_owned(), format!("Geni host · {name}"))
                };
                let model = model.filter(|_| verified);
                let detail = match (server, model) {
                    (true, Some(model)) => format!("VPS · {model}"),
                    (true, None) => "VPS".to_owned(),
                    (false, Some(model)) => model.to_owned(),
                    (false, None) => String::new(),
                };
                let label = match model {
                    Some(model) => format!("{spoken}, {role} · {model}, change Geni host"),
                    None => format!("{spoken}, {role}, change Geni host"),
                };
                ui.add_enabled_ui(enabled, |ui| {
                    place(ui, &words, &detail, verified, Some(&label))
                })
                .inner
                .clicked()
            }
            Place::Status { text, online } => {
                place(ui, text, "", online, None);
                false
            }
        };
        ui.add_space(6.);
        changed
    }
}

/// A dot, the computer and its model. A long name takes more lines, because
/// two computers can share the first words. `label` makes the row a button.
fn place(ui: &mut Ui, words: &str, detail: &str, online: bool, label: Option<&str>) -> Response {
    const DOT: f32 = 13.;
    const CHEVRON: f32 = 16.;
    const GAP: f32 = 7.;
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let name = {
        let end = if label.is_some() { CHEVRON } else { 0. };
        let room = (width - DOT - end).max(1.);
        ui.painter()
            .layout(words.to_owned(), semibold(12.), colors.muted, room)
    };
    let detail = {
        let mut job = egui::text::LayoutJob::simple_singleline(
            detail.to_owned(),
            semibold(12.),
            colors.muted,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let line = name.rows.first().map_or(15., |row| row.height());
    let after = DOT + name.size().x + if label.is_some() { CHEVRON } else { 0. } + GAP;
    let beside = name.rows.len() == 1 && after + detail.size().x <= width;
    let below = !beside && !detail.is_empty();
    let height = name.size().y + if below { 1. + detail.size().y } else { 0. };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    // The row is small. Its touch area is not.
    let target = rect.expand2(vec2(4., ((44. - height) / 2.).max(0.)));
    let sense = if label.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(target, ui.id().with("geni-host"), sense);
    response.widget_info(|| match label {
        Some(label) => WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label),
        None => WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), words),
    });
    if response.has_focus() || response.is_pointer_button_down_on() {
        let back = rect.expand2(vec2(4., 4.));
        ui.painter().rect_filled(back, 6, colors.raised);
    }
    let dot = pos2(rect.left() + 3.5, rect.top() + line / 2.);
    let fill = if online { colors.ok } else { colors.muted };
    ui.painter().circle_filled(dot, 3.5, fill);
    let end = rect.left() + DOT + name.size().x + 4.;
    let detail_at = if beside {
        pos2(rect.left() + after, rect.top())
    } else {
        pos2(rect.left(), rect.top() + name.size().y + 1.)
    };
    ui.painter()
        .galley(rect.min + vec2(DOT, 0.), name, colors.muted);
    ui.painter().galley(detail_at, detail, colors.muted);
    if label.is_some() {
        let mark = Rect::from_min_size(pos2(end, dot.y - 6.), vec2(12., 12.));
        Icon::Down.paint(ui, mark, colors.muted);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, RawInput, Shape};

    fn texts(width: f32, place: impl Fn() -> Place<'static>) -> Vec<egui::epaint::TextShape> {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 590.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let right = ui.max_rect().right();
                let header = PageHeader {
                    name: "Geni",
                    place: place(),
                };
                header.show(ui);
                assert!(ui.min_rect().right() <= right + 1.);
            });
        });
        let words = |shape: egui::epaint::ClippedShape| match shape.shape {
            Shape::Text(text) => Some(text),
            _ => None,
        };
        output.shapes.into_iter().filter_map(words).collect()
    }

    #[test]
    fn a_long_computer_name_stays_whole_above_its_model() {
        const NAME: &str =
            "Shared compute server for the build team in the London office · number 8";
        for verified in [true, false] {
            let texts = texts(258., || Place::Host {
                name: NAME,
                server: true,
                verified,
                model: Some("Codex"),
                enabled: true,
            });
            let find = |matches: &dyn Fn(&str) -> bool| {
                texts
                    .iter()
                    .find(|text| matches(text.galley.text()))
                    .unwrap()
            };
            let name = find(&|text| text.ends_with(NAME));
            assert!(!name.galley.elided && name.galley.rows.len() > 1);
            // The model is only known after the computer allowed this phone.
            let detail = find(&|text| text.starts_with("VPS"));
            assert_eq!(detail.galley.text().contains("Codex"), verified);
            let bottom = name.visual_bounding_rect().bottom();
            assert!(bottom <= detail.visual_bounding_rect().top());
        }
    }

    #[test]
    fn the_conversation_starts_below_the_whole_header() {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let mut next = 0.;
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let header = Header {
                        mark: GeniMark::Paused,
                        name: "Geni",
                        host: "Studio PC",
                        model: None,
                    };
                    header.show(ui);
                    next = ui.cursor().top();
                });
        });
        assert_eq!(next, 64.);
    }

    #[test]
    fn a_short_name_shares_its_line_with_the_model() {
        let texts = texts(390., || Place::Host {
            name: "Studio PC",
            server: false,
            verified: true,
            model: Some("GPT-5.6 Sol"),
            enabled: true,
        });
        let top = |value: &str| {
            let text = texts.iter().find(|text| text.galley.text() == value);
            text.unwrap().pos.y
        };
        assert_eq!(top("Runs on Studio PC"), top("GPT-5.6 Sol"));
    }
}
