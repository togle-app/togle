//! Terminal labels are for display only. The parent selects panes by host id.
use super::{Icon, single_line};
use crate::theme::{palette, semibold};
use egui::{
    Align2, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, vec2,
};
use togle_session::Provider;

fn shell_number(label: &str) -> Option<&str> {
    label
        .strip_prefix("Terminal ")
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

/// Show a provider or prompt mark, keeping the complete name for screen readers.
pub fn terminal_tab(
    ui: &mut Ui,
    label: &str,
    provider: Option<Provider>,
    selected: bool,
) -> Response {
    let text = if provider.is_none() {
        shell_number(label).unwrap_or(label)
    } else {
        label
    };
    let colors = palette(ui.visuals());
    let ink = if selected {
        colors.accent
    } else {
        colors.muted
    };
    let font = semibold(12.);
    let width = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), ink)
        .size()
        .x;
    let (rect, response) =
        ui.allocate_exact_size(vec2((width + 35.).clamp(44., 145.), 42.), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let tile = rect.shrink2(vec2(0., 5.));
    if selected || response.is_pointer_button_down_on() || response.hovered() {
        ui.painter().rect_filled(
            tile,
            7,
            if selected {
                colors.accent_soft
            } else {
                colors.raised
            },
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            tile,
            7,
            Stroke::new(1.0_f32, colors.accent),
            StrokeKind::Inside,
        );
    }
    let center = rect.left_center() + vec2(15., 0.);
    if let Some(provider) = provider {
        Icon::from(provider).paint(ui, Rect::from_center_size(center, vec2(14., 14.)), ink);
    } else {
        ui.painter().text(
            center,
            Align2::CENTER_CENTER,
            ">_",
            FontId::monospace(12.),
            ink,
        );
    }
    single_line(
        ui,
        rect.left_center() + vec2(27., 0.),
        rect.width() - 33.,
        text,
        font,
        ink,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_only_plain_numbered_shells() {
        assert_eq!(shell_number("Terminal 3"), Some("3"));
        for name in [
            "Terminal ",
            "Terminal",
            "Terminal 3 prod",
            "build",
            "My Terminal 2",
        ] {
            assert_eq!(shell_number(name), None);
        }
    }

    #[test]
    fn master_and_two_shells_fit_beside_touch_actions() {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                let strip = ui.horizontal(|ui| {
                    let master = terminal_tab(ui, "Claude Code", Some(Provider::Claude), false);
                    let shell = terminal_tab(ui, "Terminal 2", None, false);
                    let next = terminal_tab(ui, "Terminal 3", None, true);
                    assert!(master.rect.width() > shell.rect.width());
                    assert_ne!(next.id, shell.id);
                    assert_eq!(next.rect.height(), 42.);
                });
                assert!(strip.response.rect.width() < 240.);
            });
        });
    }
}
