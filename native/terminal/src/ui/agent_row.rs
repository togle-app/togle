//! A session has one primary action (its CLI when available) and one focus target.
//! The full title and status stay available even when the visual label is shortened.
use super::{AgentMark, Density, Icon, SessionStatus};
use crate::theme::{palette, semibold};
use egui::{
    Color32, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};
use togle_session::Provider;

pub struct SessionRow<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub mark: Option<AgentMark>,
    pub profile: Option<&'a str>,
    pub status: SessionStatus,
    pub updated: u64,
    /// Someone runs it in a program of their own, so the line only says that.
    pub elsewhere: bool,
    /// Its end stays free for a button.
    pub button: bool,
}

/// Older hosts may omit the provider on a saved conversation. A project
/// shell is never an agent, even when the host permits terminal access.
pub fn is_agent_report(program: &str, can_read: bool) -> bool {
    let program = program.trim();
    !program.eq_ignore_ascii_case("terminal") && (!program.is_empty() || can_read)
}

pub fn provider_for(program: &str) -> Option<Provider> {
    match program.to_ascii_lowercase().as_str() {
        "claude" | "claude-code" | "claude code" => Some(Provider::Claude),
        "codex" => Some(Provider::Codex),
        "hermes" => Some(Provider::Hermes),
        _ => None,
    }
}

/// Use only where the provider is already visible alongside the title.
/// Leave the stored title and the accessible name of the agent intact.
pub fn title_without_provider(title: &str, provider: Option<Provider>) -> &str {
    match (title.rsplit_once(" · "), provider) {
        (Some((name, suffix)), Some(p)) if !name.trim().is_empty() && suffix == p.label() => name,
        _ => title,
    }
}

/// An explicit account label can contain separator characters. Keep it
/// intact and avoid repeating a label that already serves as the title.
pub fn account_badge<'a>(
    name: Option<&'a str>,
    title: &str,
    provider: Option<Provider>,
) -> Option<&'a str> {
    let provider = provider?;
    name.filter(|value| {
        !value.trim().is_empty()
            && *value != provider.label()
            && *value != title_without_provider(title, Some(provider))
    })
}

pub fn agent_caption(provider: Provider, name: Option<&str>) -> String {
    if let Some(name) = name.filter(|name| !name.trim().is_empty() && *name != provider.label()) {
        format!("{} · {name}", provider.label())
    } else {
        provider.label().to_owned()
    }
}

pub fn age(updated: u64, now: u64) -> String {
    if updated == 0 || updated > now.saturating_add(60_000) {
        return String::new();
    }
    match now.saturating_sub(updated) / 60_000 {
        0 => "now".into(),
        m @ 1..60 => format!("{m}m ago"),
        m @ 60..1440 => format!("{}h ago", m / 60),
        m => format!("{}d ago", m / 1440),
    }
}

pub fn single_line(ui: &Ui, start: Pos2, width: f32, value: &str, font: FontId, color: Color32) {
    if width <= 1. {
        return;
    }
    let mut job =
        egui::text::LayoutJob::simple_singleline(value.replace(['\n', '\r'], " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(start - vec2(0., galley.size().y * 0.5), galley, color);
}

/// `own` stays the same for one agent.
pub(super) fn status_icon(ui: &Ui, own: Id, center: Pos2, state: SessionStatus) -> Color32 {
    let p = ui.painter();
    let (ink, background) = state.colors(ui);
    p.circle_filled(center, 7., background);
    let stroke = Stroke::new(1.5_f32, ink);
    match state {
        SessionStatus::Idle => {
            p.add(Shape::line(
                vec![
                    center + vec2(-3., 0.),
                    center + vec2(-1., 2.),
                    center + vec2(3., -2.),
                ],
                stroke,
            ));
        }
        SessionStatus::Working => super::activity::working_ring(ui, own, center, 5.5, ink),
        SessionStatus::Watching => {
            for i in 0..9 {
                let a = i as f32 * std::f32::consts::TAU / 9.;
                p.circle_filled(
                    center + vec2(a.sin(), a.cos()) * 5.,
                    0.95,
                    ink.gamma_multiply(0.35 + i as f32 / 13.),
                );
            }
        }
        SessionStatus::Waiting | SessionStatus::Failed => {
            p.line_segment([center + vec2(0., -3.), center + vec2(0., 0.5)], stroke);
            p.circle_filled(center + vec2(0., 3.), 0.9, ink);
        }
        _ => {
            p.rect_filled(Rect::from_center_size(center, vec2(5., 5.)), 1, ink);
        }
    }
    ink
}

impl SessionRow<'_> {
    pub fn show(
        &self,
        ui: &mut Ui,
        density: Density,
        selected: bool,
        now: u64,
        label: &str,
    ) -> Response {
        self.show_with_actions(ui, density, selected, now, label, false)
    }

    pub fn show_with_actions(
        &self,
        ui: &mut Ui,
        density: Density,
        selected: bool,
        now: u64,
        label: &str,
        actions: bool,
    ) -> Response {
        let touch = density == Density::Touch;
        let width = ui.available_width();
        let height = if touch { 62. } else { 48. };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, label)
        });
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let colors = palette(ui.visuals());
        let p = ui.painter_at(rect);
        if !touch && selected {
            p.rect_stroke(
                rect,
                10,
                Stroke::new(2.0_f32, colors.ink.linear_multiply(0.82)),
                StrokeKind::Inside,
            );
        } else if selected || response.is_pointer_button_down_on() || response.hovered() {
            p.rect_filled(
                rect,
                if touch { 8 } else { 10 },
                if selected {
                    colors.accent_soft
                } else if touch {
                    colors.raised
                } else {
                    colors.ink.linear_multiply(0.06)
                },
            );
        }
        if response.has_focus() {
            p.rect_stroke(
                rect,
                8,
                Stroke::new(1.0_f32, colors.accent),
                StrokeKind::Inside,
            );
        }
        let y = rect.center().y;
        let mid = if touch { 11. } else { 9. };
        let inset = if touch { 0. } else { 1. };
        let own = ui.id().with(self.title);
        let ink = status_icon(ui, own, pos2(rect.left() + 11. + inset, y), self.status);
        let left = rect.left() + if touch { 24. } else { 26. };
        let right = rect.right()
            - match (self.button, touch) {
                (true, _) => 96.,
                (_, true) => 5.,
                _ => 9.,
            };
        let trailing = if width >= 185. && (touch || !self.button || width >= 265.) {
            // Leave the title readable while allowing a whole account name
            // in the compact desktop column. Touch rows keep the wider text.
            let share = if touch { 0.30 } else { 0.40 };
            ((width - 24.) * share).clamp(46., 86.)
        } else {
            0.
        };
        let mut top = right;
        if let Some(profile) = self.profile.filter(|s| !s.is_empty() && trailing > 0.) {
            let size = if touch { 12. } else { 11. };
            let chip = (p
                .layout_no_wrap(profile.into(), semibold(size), colors.ink)
                .size()
                .x
                .ceil()
                + 10.)
                .min(trailing);
            let badge = Rect::from_min_size(pos2(right - chip, y - mid - 9.), vec2(chip, 18.));
            p.rect_filled(badge, 4, colors.stage);
            single_line(
                ui,
                pos2(badge.left() + 5., y - mid),
                chip - 10.,
                profile,
                semibold(size),
                colors.ink,
            );
            top = badge.left() - 5.;
        }
        single_line(
            ui,
            pos2(left, y - mid),
            top - left,
            self.title,
            semibold(if touch { 15. } else { 13. }),
            colors.ink,
        );
        let small = FontId::proportional(12.);
        // The time says how long an agent rests.
        let hide_age = if touch {
            self.elsewhere
        } else {
            matches!(self.status, SessionStatus::Waiting | SessionStatus::Working)
        };
        let age = if hide_age {
            String::new()
        } else {
            age(self.updated, now)
        };
        let mut end = right;
        if trailing > 0. && !age.is_empty() {
            let time = p.layout_no_wrap(age, small.clone(), colors.muted);
            if time.size().x <= trailing {
                end = right - time.size().x - 6.;
                p.galley(
                    pos2(end + 6., y + mid - time.size().y * 0.5),
                    time,
                    colors.muted,
                );
            }
        }
        let mut x = left;
        if let Some(mark) = self.mark {
            mark.paint(
                ui,
                Rect::from_center_size(pos2(x + 7., y + mid), vec2(14., 14.)),
                colors.muted,
            );
            x += 18.;
        }
        let state = if self.status == SessionStatus::Waiting {
            "Waiting"
        } else {
            self.status.heading()
        };
        let mut text = if self.elsewhere && touch {
            "terminal".to_owned()
        } else if touch {
            state.to_owned()
        } else {
            state.to_ascii_lowercase()
        };
        if !(self.subtitle.is_empty() || self.elsewhere && touch) {
            text.push_str(" · ");
            text.push_str(self.subtitle);
        }
        single_line(
            ui,
            pos2(x, y + mid),
            end - x,
            &text,
            small,
            if matches!(self.status, SessionStatus::Waiting | SessionStatus::Failed) {
                ink
            } else {
                colors.muted
            },
        );
        response.on_hover_ui(|ui| {
            ui.label(label);
            if !self.subtitle.is_empty() {
                ui.weak(self.subtitle);
            }
            if actions && !touch {
                ui.weak("Right-click or press Shift+F10 for session actions.");
            }
        })
    }
}

pub fn provider_button(
    ui: &mut Ui,
    density: Density,
    provider: Provider,
    selected: bool,
    label: &str,
) -> Response {
    agent_button(ui, density, provider.into(), selected, label)
}

pub fn choice_button(
    ui: &mut Ui,
    density: Density,
    icon: Icon,
    selected: bool,
    label: &str,
) -> Response {
    agent_button(ui, density, icon.into(), selected, label)
}

/// Compact device and CLI selectors share the same hit area, contrast,
/// selected state and accessible name at each density.
pub fn agent_button(
    ui: &mut Ui,
    density: Density,
    mark: AgentMark,
    selected: bool,
    label: &str,
) -> Response {
    let colors = palette(ui.visuals());
    let (ink, fill) = if selected {
        (colors.accent, colors.accent_soft)
    } else {
        (colors.ink, colors.surface)
    };
    let (image, tint) = mark.image(ui.ctx(), ink);
    let touch = density == Density::Touch;
    let icon_size = if touch { 18. } else { 15. };
    let icon = egui::Image::new((image.id(), vec2(icon_size, icon_size))).tint(tint);
    let button = egui::Button::image_and_text(
        icon,
        egui::RichText::new(label)
            .font(semibold(if touch { 13. } else { 12.5 }))
            .color(ink),
    )
    .selected(selected)
    .fill(fill)
    .min_size(vec2(0., if touch { 44. } else { 32. }))
    .stroke(Stroke::new(
        1.0_f32,
        if selected { colors.accent } else { colors.line },
    ))
    .corner_radius(8)
    .truncate();
    let response = ui.add(button);
    if tint == Color32::TRANSPARENT {
        // A letter stands where the button left room for a picture.
        let left = response.rect.left() + ui.spacing().button_padding.x + icon_size / 2.;
        let place = pos2(left, response.rect.center().y);
        mark.paint(
            ui,
            Rect::from_center_size(place, vec2(icon_size, icon_size)),
            ink,
        );
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, label));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_profile_label_is_whole_and_is_never_inferred_from_a_title() {
        let provider = Some(Provider::Claude);
        let name = Some("Design · Team");
        assert_eq!(account_badge(name, "Release", provider), name);
        assert_eq!(
            account_badge(name, "Design · Team · Claude Code", provider),
            None
        );
        assert_eq!(account_badge(None, "Design · Team", provider), None);
        assert_eq!(
            agent_caption(Provider::Claude, name),
            "Claude Code · Design · Team"
        );
    }

    #[test]
    fn provider_badge_only_replaces_its_exact_suffix() {
        let provider = Some(Provider::Claude);
        let title = "My project · Work · Claude Code";
        assert_eq!(title_without_provider(title, provider), "My project · Work");
        for keep in [
            "Claude Code",
            " · Claude Code",
            "My project · Codex",
            "Claude Code notes",
        ] {
            assert_eq!(title_without_provider(keep, provider), keep);
        }
        assert_eq!(title_without_provider(title, None), title);
    }

    #[test]
    fn providers_and_age_match_the_same_session_across_hosts() {
        assert_eq!(provider_for("Claude Code"), provider_for("claude"));
        assert_eq!(provider_for("HERMES"), Some(Provider::Hermes));
        assert!(provider_for("terminal").is_none());
        assert_eq!(age(0, 30_000), "");
        assert_eq!(age(1_000, 60_000), "now");
        assert_eq!(age(10, 120_010), "2m ago");
        assert_eq!(age(10, 86_400_010), "1d ago");
    }

    #[test]
    fn row_keeps_its_bounds_even_with_long_labels_on_narrow_screens() {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for (density, width) in [(Density::Desktop, 106.), (Density::Touch, 260.)] {
                    ui.scope(|ui| {
                        ui.set_width(width);
                        let response = SessionRow {
                            title: &"Agent work ".repeat(60),
                            subtitle: "Claude Code · /a/long/path/to/this/project",
                            mark: Some(Provider::Claude.into()),
                            profile: Some("A profile with a very long name"),
                            status: SessionStatus::Working,
                            updated: 10,
                            elsewhere: false,
                            button: false,
                        }
                        .show(ui, density, true, 1_000, "Open agent");
                        assert_eq!(response.rect.width(), width);
                        assert!(response.sense.senses_click());
                        if density == Density::Touch {
                            assert!(response.rect.height() >= 44.);
                        }
                    });
                }
            });
        });
    }
}
