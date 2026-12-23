//! Desktop navigation width belongs to this computer. A temporarily narrow
//! window shows just the icons without replacing the person's preference.
use eframe::egui::{self, CursorIcon, Key, Modifiers, Sense, Ui, WidgetInfo, WidgetType};
use std::path::PathBuf;
use togle_native_terminal::theme;

pub(super) const COMPACT: f32 = 52.;
pub(super) const MARGIN: i8 = 10;
const COLLAPSE_BELOW: f32 = 92.;
const MIN: f32 = 132.;
const EXPANDED: f32 = 136.;
const MAX: f32 = 240.;

fn snap(width: f32) -> f32 {
    if !width.is_finite() || width < COLLAPSE_BELOW {
        COMPACT
    } else {
        width.round().clamp(MIN, MAX)
    }
}

pub(in crate::launcher) struct Navigation {
    file: Option<PathBuf>,
    preferred: f32,
    drag: Option<(f32, f32)>,
}

impl Navigation {
    pub(in crate::launcher) fn load() -> Self {
        Self::read(
            togle_native_host::dev_home()
                .ok()
                .map(|path| path.join("desktop-navigation")),
        )
    }

    fn read(file: Option<PathBuf>) -> Self {
        let preferred = file
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| text.trim().parse().ok())
            .map(snap)
            .unwrap_or(COMPACT);
        Self {
            file,
            preferred,
            drag: None,
        }
    }

    pub(super) fn width(&self, narrow: bool) -> f32 {
        if narrow { COMPACT } else { self.preferred }
    }

    fn key(&self, key: Key, shift: bool) -> f32 {
        let step = (MIN - COMPACT) * if shift { 4. } else { 1. };
        match key {
            Key::Space | Key::Enter if self.preferred == COMPACT => EXPANDED,
            Key::Space | Key::Enter => COMPACT,
            Key::ArrowLeft if self.preferred <= MIN => COMPACT,
            Key::ArrowLeft => (self.preferred - step).max(MIN),
            Key::ArrowRight if self.preferred == COMPACT => EXPANDED,
            Key::ArrowRight => (self.preferred + step).min(MAX),
            Key::Home => MIN,
            Key::End => MAX,
            _ => self.preferred,
        }
    }

    pub(super) fn handle(&mut self, ui: &mut Ui) {
        let mut handle = ui.max_rect();
        handle.min.x = handle.right() + 1.;
        handle.max.x += f32::from(MARGIN);
        let response = ui
            .interact(
                handle,
                ui.id().with("resize-navigation"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let label = if self.preferred == COMPACT {
            "Expand navigation"
        } else {
            "Collapse navigation"
        };
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        if response.has_focus() || response.dragged() || response.hovered() {
            ui.painter().vline(
                handle.right() - 1.5,
                handle.y_range(),
                egui::Stroke::new(2.0_f32, theme::palette(ui.visuals()).accent),
            );
        }
        if response.clicked() {
            response.request_focus();
        }
        let before = self.preferred;
        let mut save = false;
        if response.drag_started() {
            self.drag = ui
                .input(|input| input.pointer.press_origin())
                .map(|start| (start.x, before));
        }
        if (response.dragged() || response.drag_stopped())
            && let Some((origin, width)) = self.drag
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.preferred = snap(width + pos.x - origin);
        }
        if response.drag_stopped() {
            save = self
                .drag
                .take()
                .is_some_and(|(_, start)| start != self.preferred);
        }
        let key = if response.double_clicked() {
            Some((Key::Enter, false))
        } else if response.has_focus() {
            ui.input_mut(|input| {
                let shift = input.modifiers.shift;
                let modifiers = if shift {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                };
                [
                    Key::ArrowLeft,
                    Key::ArrowRight,
                    Key::Home,
                    Key::End,
                    Key::Space,
                    Key::Enter,
                ]
                .into_iter()
                .find(|&key| input.consume_key(modifiers, key))
                .map(|key| (key, shift))
            })
        } else {
            None
        };
        if let Some((key, shift)) = key {
            self.preferred = self.key(key, shift);
            save = self.preferred != before;
        }
        if self.preferred != before {
            ui.ctx().request_repaint();
        }
        if save && let Some(path) = &self.file {
            let _ = theme::save_desktop_setting(path, &self.preferred.to_string());
        }
        response.on_hover_text(format!("{label} with a double-click. Drag to resize."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::{Page, chrome};
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, pos2, vec2};

    #[test]
    fn drag_threshold_and_keys_leave_enough_room_for_the_labels() {
        assert_eq!(snap(91.), COMPACT);
        assert_eq!(snap(92.), MIN);
        assert_eq!(snap(165.), 165.);
        assert_eq!(snap(300.), MAX);
        let mut rail = Navigation::read(None);
        rail.preferred = rail.key(Key::Enter, false);
        assert_eq!(rail.preferred, EXPANDED);
        rail.preferred = rail.key(Key::ArrowLeft, false);
        assert_eq!(rail.preferred, MIN);
        assert_eq!(rail.key(Key::ArrowLeft, false), COMPACT);
        assert_eq!(rail.key(Key::ArrowRight, true), MAX);
    }

    #[test]
    fn double_click_persists_labels_and_a_narrow_window_does_not_reset_them() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("desktop-navigation");
        let mut nav = Navigation::read(Some(file.clone()));
        let ctx = egui::Context::default();
        theme::apply_desktop_style(&ctx);
        let mut page = Page::Tasks;
        let mut draw = |width, time, events| {
            let mut size = 0.;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 500.))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                chrome::navigation(ctx, &mut nav, &mut page, 11, 5, 2, true);
                size = ctx.available_rect().left();
            });
            size
        };
        let pos = pos2(COMPACT - 3., 250.);
        let click = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert_eq!(draw(960., 0., vec![]), COMPACT);
        draw(960., 0.1, click(true));
        draw(960., 0.15, click(false));
        draw(960., 0.2, click(true));
        draw(960., 0.25, click(false));
        assert_eq!(draw(960., 0.3, vec![]), EXPANDED);
        assert_eq!(draw(460., 0.4, vec![]), COMPACT);
        assert_eq!(draw(960., 0.5, vec![]), EXPANDED);
        assert_eq!(Navigation::read(Some(file)).preferred, EXPANDED);
        assert!(matches!(page, Page::Tasks));
    }
}
