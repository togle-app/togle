//! One width decision per pass. A wide message must never expand the
//! splitter or turn a window resize into a new desktop preference.
use eframe::egui::{
    Area, Context, CursorIcon, Frame, Id, Key, Modifiers, Order, Rect, Sense, SidePanel, Stroke,
    Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use std::path::PathBuf;
use togle_native_terminal::theme;

const WIDTH: f32 = 388.;
const MIN: f32 = 312.;
const MAX: f32 = 720.;

pub(super) struct Dock {
    width: f32,
    drag: Option<(f32, f32)>,
    file: Option<PathBuf>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            width: WIDTH,
            drag: None,
            file: None,
        }
    }
}

impl Dock {
    pub fn load(&mut self) {
        if let Ok(home) = togle_native_host::dev_home() {
            self.restore(home.join("desktop-geni-width"));
        }
    }

    fn restore(&mut self, file: PathBuf) {
        if let Some(width) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<f32>().ok())
            .filter(|width| (MIN..=MAX).contains(width))
        {
            self.width = width;
        }
        self.file = Some(file);
    }

    fn grip() -> Id {
        Id::new("native-geni-splitter")
    }

    fn measure(&mut self, ctx: &Context, overlay: bool) -> f32 {
        let full = ctx.content_rect().width();
        if full <= 520. {
            self.drag = None;
            return full;
        }
        let limit = if overlay {
            full - 52.
        } else {
            (ctx.available_rect().width() - 620.).min(full * 0.5)
        }
        .clamp(MIN, MAX);
        let current = self.width.min(limit);
        let Some(handle) = ctx.read_response(Self::grip()) else {
            self.drag = None;
            return current;
        };
        let mut save = false;
        let held = handle.is_pointer_button_down_on();
        let ended = handle.drag_stopped()
            || self.drag.is_some() && ctx.input(|i| i.pointer.primary_released());
        if self.drag.is_none() && (held || handle.drag_started()) {
            self.drag = ctx
                .input(|i| i.pointer.press_origin())
                .map(|start| (start.x, current));
        }
        if let Some((start, width)) = self.drag
            && (held || handle.dragged() || ended)
            && let Some(at) = ctx.input(|i| i.pointer.latest_pos())
        {
            self.width = (width + start - at.x).round().clamp(MIN, limit);
        }
        if ended {
            save = self
                .drag
                .take()
                .is_some_and(|(_, initial)| initial != self.width);
        } else if !held && !handle.dragged() {
            self.drag = None;
        }
        let action = if handle.double_clicked() {
            Some(Key::Enter)
        } else if handle.has_focus() {
            ctx.input_mut(|i| {
                [
                    Key::ArrowLeft,
                    Key::ArrowRight,
                    Key::Home,
                    Key::End,
                    Key::Enter,
                ]
                .into_iter()
                .find(|key| i.consume_key(Modifiers::NONE, *key))
            })
        } else {
            None
        };
        if let Some(key) = action {
            self.width = match key {
                Key::ArrowLeft => current + 16.,
                Key::ArrowRight => current - 16.,
                Key::Home => MIN,
                Key::End => limit,
                _ => WIDTH,
            }
            .clamp(MIN, limit);
            save = true;
        }
        if save && let Some(file) = &self.file {
            let _ = theme::save_desktop_setting(file, &self.width.to_string());
        }
        self.width.min(limit)
    }

    pub fn show<R>(
        &mut self,
        ctx: &Context,
        overlay: bool,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        let width = self.measure(ctx, overlay);
        let available = ctx.available_rect();
        let size = vec2(width, available.height().max(1.));
        let colors = theme::palette(&ctx.style().visuals);
        let frame = Frame::NONE.fill(colors.surface);
        let inner = |ui: &mut Ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let mut body = ui.new_child(UiBuilder::new().id_salt("contents").max_rect(rect));
            body.set_clip_rect(rect.intersect(ui.clip_rect()));
            let result = content(&mut body);
            let mut line = Stroke::new(1_f32, colors.line);
            if ctx.content_rect().width() > 520. {
                let grip = Rect::from_min_max(rect.min, pos2(rect.left() + 6., rect.bottom()));
                let handle = ui
                    .interact(grip, Self::grip(), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::ResizeHorizontal);
                handle.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Slider, true, "Resize Ask Geni")
                });
                if handle.clicked() {
                    handle.request_focus();
                }
                if handle.hovered() || handle.dragged() || handle.has_focus() {
                    line = Stroke::new(2_f32, colors.accent);
                }
                handle.on_hover_text("Drag to resize. Double-click to reset.");
            }
            ui.painter().vline(rect.left() + 0.5, rect.y_range(), line);
            result
        };
        if overlay {
            Area::new(Id::new("native-geni-overlay"))
                .order(Order::Foreground)
                .fixed_pos(pos2(ctx.content_rect().right() - width, available.top()))
                .default_size(size)
                .movable(false)
                .constrain(false)
                .show(ctx, |ui| frame.show(ui, inner).inner)
                .inner
        } else {
            // The grip already supplied this frame's final width. A second
            // (built-in) resize handle would compete for the same pointer.
            SidePanel::right("native-geni")
                .resizable(false)
                .exact_width(width)
                .show_separator_line(false)
                .frame(frame)
                .show(ctx, inner)
                .inner
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, PointerButton, Pos2, RawInput};

    fn frame(dock: &mut Dock, ctx: &Context, width: f32, events: Vec<Event>) -> f32 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 710.))),
            events,
            ..Default::default()
        };
        let overlay = width < 1160.;
        let mut measured = 0.;
        let output = ctx.run(input, |ctx| {
            dock.show(ctx, overlay, |ui| {
                measured = ui.available_width();
                // A wide code block, a long model and a picture must all
                // stay inside the right pane, even on the following pass.
                ui.set_min_width(2100.);
                ui.label("A wide message");
            });
            let left = ctx.available_rect().width();
            assert_eq!(left, if overlay { width } else { width - measured });
        });
        assert!(!output.shapes.is_empty());
        measured
    }

    fn click(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn drag_tracks_the_pointer_and_only_commits_the_final_width() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("desktop-geni-width");
        let ctx = Context::default();
        let mut dock = Dock::default();
        dock.restore(file.clone());
        let start = pos2(1600. - WIDTH + 3., 210.);
        assert_eq!(frame(&mut dock, &ctx, 1600., vec![]), WIDTH);
        frame(&mut dock, &ctx, 1600., click(start, true));
        for step in 1..=32 {
            let distance = 6. * step as f32;
            let next = start - vec2(distance, 0.);
            let actual = frame(&mut dock, &ctx, 1600., vec![Event::PointerMoved(next)]);
            assert_eq!(actual, WIDTH + distance);
            assert!(!file.exists());
        }
        let last = start - vec2(192., 0.);
        frame(&mut dock, &ctx, 1600., click(last, false));
        let mut again = Dock::default();
        again.restore(file);
        for width in [1600., 1599., 1610., 1600.] {
            assert_eq!(frame(&mut again, &ctx, width, vec![]), WIDTH + 192.);
        }
    }

    #[test]
    fn narrow_windows_keep_the_users_desktop_width() {
        let ctx = Context::default();
        let mut dock = Dock {
            width: MAX,
            ..Dock::default()
        };
        for (window, expected) in [
            (1900., MAX),
            (1160., 540.),
            (800., MAX),
            (480., 480.),
            (1900., MAX),
        ] {
            assert_eq!(frame(&mut dock, &ctx, window, vec![]), expected);
        }
    }
}
