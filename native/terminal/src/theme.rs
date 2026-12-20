use egui::{Color32, Context, CornerRadius, Stroke, Theme};

struct Palette {
    surface: Color32,
    raised: Color32,
    line: Color32,
    ink: Color32,
    muted: Color32,
    accent: Color32,
    selection: Color32,
    warning: Color32,
    error: Color32,
}

pub fn apply(ctx: &Context) {
    let light = Palette {
        surface: Color32::WHITE,
        raised: Color32::from_rgb(232, 235, 242),
        line: Color32::from_rgb(211, 216, 226),
        ink: Color32::from_rgb(22, 26, 36),
        muted: Color32::from_rgb(88, 96, 118),
        accent: Color32::from_rgb(67, 80, 207),
        selection: Color32::from_rgb(228, 231, 255),
        warning: Color32::from_rgb(149, 92, 6),
        error: Color32::from_rgb(185, 45, 45),
    };
    let dark = Palette {
        surface: Color32::from_rgb(23, 27, 35),
        raised: Color32::from_rgb(30, 35, 48),
        line: Color32::from_rgb(43, 49, 66),
        ink: Color32::from_rgb(233, 236, 245),
        muted: Color32::from_rgb(160, 167, 188),
        accent: Color32::from_rgb(152, 165, 255),
        selection: Color32::from_rgb(32, 38, 77),
        warning: Color32::from_rgb(229, 184, 101),
        error: Color32::from_rgb(255, 122, 122),
    };
    for (theme, palette) in [(Theme::Light, light), (Theme::Dark, dark)] {
        ctx.style_mut_of(theme, |style| {
            let visual = &mut style.visuals;
            visual.panel_fill = palette.surface;
            visual.window_fill = palette.surface;
            visual.faint_bg_color = palette.raised;
            visual.extreme_bg_color = palette.surface;
            visual.hyperlink_color = palette.accent;
            visual.selection.bg_fill = palette.selection;
            visual.selection.stroke = Stroke::new(1.0_f32, palette.accent);
            visual.warn_fg_color = palette.warning;
            visual.error_fg_color = palette.error;
            for widget in [
                &mut visual.widgets.noninteractive,
                &mut visual.widgets.inactive,
                &mut visual.widgets.hovered,
                &mut visual.widgets.active,
                &mut visual.widgets.open,
            ] {
                widget.bg_fill = palette.raised;
                widget.weak_bg_fill = palette.surface;
                widget.bg_stroke = Stroke::new(1.0_f32, palette.line);
                widget.fg_stroke.color = palette.ink;
                widget.corner_radius = CornerRadius::same(6);
            }
            visual.widgets.hovered.weak_bg_fill = palette.raised;
            visual.widgets.hovered.bg_stroke.color = palette.muted;
            visual.widgets.active.weak_bg_fill = palette.selection;
            visual.widgets.active.bg_stroke.color = palette.accent;
            visual.widgets.open.weak_bg_fill = palette.selection;
        });
    }
}
