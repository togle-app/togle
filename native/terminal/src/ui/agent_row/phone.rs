//! The phone roster puts the provider mark beside the session and keeps
//! the account, device, folder and update time independent of the title.
use super::{Icon, SessionRow, palette, semibold, single_line};
use egui::{
    Align, FontId, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};

impl SessionRow<'_> {
    /// A separate Chat button is available when tapping the main row opens
    /// Terminal. It has its own touch target and accessible action.
    pub fn phone(&self, ui: &mut Ui, label: &str, chat: bool) -> (Response, bool) {
        let wide = ui.ctx().content_rect().width() > 390.;
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let account = self.profile.filter(|s| !s.is_empty());
        let time = super::super::activity::local_time(Some(self.updated))
            .map(|time| time.format("Updated %b %-d, %Y, %H:%M").to_string());
        let side = if wide { 31. } else { 27. };
        let icon = if chat {
            42.
        } else if wide {
            22.
        } else {
            0.
        };
        let gap = if wide { 10. } else { 8. };
        let stacked = ui.ctx().content_rect().width() < 360. || width - icon < 262.;
        let height = if time.is_some() { 76. } else { 65. } + if stacked { 28. } else { 0. };
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let mut main = area;
        if chat {
            main.max.x -= icon;
        }
        let response = ui.interact(main, ui.id().with("open-agent"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
        #[cfg(feature = "terminal-accessibility")]
        {
            let description = [account, Some(self.subtitle), time.as_deref()]
                .into_iter()
                .flatten()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(description.as_str())
            });
        }
        if !ui.is_rect_visible(area) {
            return (response, false);
        }
        let p = ui.painter_at(area);
        if response.is_pointer_button_down_on() || response.hovered() {
            p.rect_filled(main, 8, colors.raised);
        }
        if response.has_focus() {
            p.rect_stroke(
                main,
                8,
                Stroke::new(1_f32, colors.accent),
                StrokeKind::Inside,
            );
        }
        let badge = Rect::from_center_size(
            pos2(area.left() + side * 0.5, area.center().y),
            vec2(side, side),
        );
        p.rect_filled(badge, (side * 0.28).round() as u8, colors.raised);
        self.provider.map(Icon::from).unwrap_or(Icon::Agents).paint(
            ui,
            badge.shrink(side * 0.18),
            colors.ink,
        );
        let x = area.left() + side + gap;
        let right = area.right() - icon;
        let top = area.top() + 10.;
        let pill_width = self.status.pill_width(ui, super::Density::Touch);
        let pill = if stacked {
            pos2(x, area.bottom() - 31.)
        } else {
            pos2(right - pill_width, area.center().y - 11.)
        };
        let mut state = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(pill, vec2(pill_width, 24.)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        state.set_clip_rect(ui.clip_rect().intersect(area));
        self.status.pill(&mut state, super::Density::Touch);
        let available = (right - x - if stacked { 0. } else { pill_width + 6. }).max(1.);
        single_line(
            ui,
            pos2(x, top + 9.),
            available,
            self.title,
            semibold(if wide { 15. } else { 14. }),
            colors.ink,
        );
        let mut start = x;
        if let Some(name) = account {
            let text = format!("{name} · ");
            let font = semibold(12.);
            let measured = p
                .layout_no_wrap(text.clone(), font.clone(), colors.accent)
                .size()
                .x;
            let size = measured.min(available * 0.53);
            single_line(ui, pos2(x, top + 30.), size, &text, font, colors.accent);
            start += size;
        }
        single_line(
            ui,
            pos2(start, top + 30.),
            available - (start - x),
            self.subtitle,
            FontId::proportional(12.),
            colors.muted,
        );
        if let Some(time) = time {
            single_line(
                ui,
                pos2(x, top + 47.),
                available,
                &time,
                FontId::proportional(11.5),
                colors.muted,
            );
        }
        let chat = if chat {
            let box_rect =
                Rect::from_center_size(pos2(area.right() - 21., area.center().y), vec2(42., 42.));
            let button = ui.interact(box_rect, ui.id().with("agent-chat"), Sense::click());
            button.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "View conversation")
            });
            #[cfg(feature = "terminal-accessibility")]
            ui.ctx()
                .accesskit_node_builder(button.id, |node| node.set_description(label));
            if button.hovered() || button.has_focus() {
                p.rect_filled(box_rect.shrink(2.), 9, colors.accent_soft);
            }
            Icon::Chat.paint(ui, box_rect.shrink(12.), colors.accent);
            button.clicked()
        } else {
            if wide {
                Icon::Right.paint(
                    ui,
                    Rect::from_center_size(area.right_center() - vec2(8., 0.), vec2(15., 15.)),
                    colors.muted,
                );
            }
            false
        };
        (response, chat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::SessionStatus;
    use togle_session::Provider;
    #[test]
    fn long_account_labels_and_status_fit_narrow_devices() {
        let context = egui::Context::default();
        crate::theme::register_fonts(&context);
        for width in [232., 320., 360., 432., 560.] {
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 700.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        for status in [
                            SessionStatus::Working,
                            SessionStatus::Waiting,
                            SessionStatus::Failed,
                        ] {
                            for chat in [true, false] {
                                let row = SessionRow {
                                    title: "Release notes for an international version",
                                    subtitle: "Claude Code · Company · ~/work",
                                    provider: Some(Provider::Claude),
                                    profile: Some("International · Release · Team"),
                                    status,
                                    updated: 1_790_000_000_000,
                                    elsewhere: false,
                                };
                                let left = ui.available_rect_before_wrap().left();
                                let right = ui.available_rect_before_wrap().right();
                                let (button, read, next) = ui
                                    .push_id((status.heading(), chat), |ui| {
                                        let (button, read) = row.phone(ui, "Open release", chat);
                                        (button, read, ui.cursor().top())
                                    })
                                    .inner;
                                assert!(next >= button.rect.bottom());
                                assert!(
                                    !read
                                        && button.rect.left() >= left
                                        && button.rect.right() <= right + 1.
                                );
                                assert!(ui.min_rect().right() <= right + 1.);
                            }
                        }
                    });
                },
            );
        }
    }
}
