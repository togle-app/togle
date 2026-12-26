//! What the page of tasks knows about its surroundings: the width of its list,
//! which someone changes with the divider, and whether Manage Tasks is open
//! beside it.
use eframe::egui::{
    Context, CursorIcon, EventFilter, Id, Key, Modifiers, Rect, Sense, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use std::path::PathBuf;
use togle_native_terminal::{
    pages::tasks::{GRIP, ListLayout, STEP, divider, list_layout, list_preference},
    theme, view,
};

/// What the pages of the three tabs read while they are drawn.
#[derive(Clone, Copy, Default)]
struct Surroundings {
    chosen: Option<f32>,
    managing: bool,
}

fn shared() -> Id {
    Id::new("surroundings of the page of tasks")
}

fn surroundings(ctx: &Context) -> Surroundings {
    ctx.data(|data| data.get_temp(shared())).unwrap_or_default()
}

/// The width of the list that someone chose.
pub(crate) fn chosen_width(ctx: &Context) -> Option<f32> {
    surroundings(ctx).chosen
}

/// Whether Manage Tasks is open beside the page.
pub(crate) fn managing(ctx: &Context) -> bool {
    surroundings(ctx).managing
}

#[derive(Default)]
pub(crate) struct ListWidth {
    chosen: Option<f32>,
    /// Where the choice stays between two starts of the window.
    file: Option<PathBuf>,
    read: bool,
    /// Where a drag began, and how wide the list was then.
    drag: Option<(f32, f32)>,
}

impl ListWidth {
    /// Reads the choice of an earlier window, once.
    pub fn restore(&mut self) {
        if !std::mem::replace(&mut self.read, true)
            && let Ok(home) = togle_native_host::dev_home()
        {
            self.read_from(home.join("desktop-task-list-width"));
        }
    }

    fn read_from(&mut self, file: PathBuf) {
        let saved = std::fs::read_to_string(&file).ok();
        self.chosen = saved.and_then(|text| list_preference(&text));
        self.file = Some(file);
    }

    /// Tells the pages of this frame what surrounds them.
    pub fn tell(&self, ctx: &Context, managing: bool) {
        let here = Surroundings {
            chosen: self.chosen,
            managing,
        };
        ctx.data_mut(|data| data.insert_temp(shared(), here));
    }

    fn save(&self) {
        if let Some(file) = &self.file {
            let text = self
                .chosen
                .map_or_else(String::new, |width| width.to_string());
            let _ = theme::save_desktop_setting(file, &text);
        }
    }

    /// The divider over the line between the list and the open entry. `area`
    /// is the whole page. Call it after the page is drawn, so that it lies
    /// over it.
    pub fn divider(&mut self, ui: &mut Ui, area: Rect) {
        let ctx = ui.ctx().clone();
        let layout = list_layout(area.width(), self.chosen);
        if view::narrow(&ctx) || layout.max <= layout.min {
            self.drag = None;
            return;
        }
        let id = Id::new("divider of the list of tasks");
        let x = area.left() + layout.width;
        let place = Rect::from_center_size(pos2(x, area.center().y), vec2(GRIP, area.height()));
        let handle = ui.interact(place, id, Sense::click_and_drag());
        handle.widget_info(|| {
            let mut info = WidgetInfo::labeled(WidgetType::Slider, true, "Resize task list");
            info.value = Some(f64::from(layout.width));
            info
        });
        let handle = handle.on_hover_text("Drag to resize task list · Double-click to reset");
        if handle.hovered() || handle.dragged() {
            ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        self.follow(&ctx, &handle, layout);
        let lit = handle.hovered() || handle.dragged() || handle.has_focus();
        divider(ui.painter(), place, view::colors(ui), lit);
    }

    fn follow(&mut self, ctx: &Context, handle: &eframe::egui::Response, layout: ListLayout) {
        let before = self.chosen;
        if handle.drag_started() {
            let start = ctx.input(|input| input.pointer.press_origin());
            self.drag = start.map(|start| (start.x, layout.width));
        }
        if let Some((start, width)) = self.drag
            && (handle.dragged() || handle.drag_stopped())
            && let Some(at) = ctx.input(|input| input.pointer.latest_pos())
        {
            let wanted = (width + at.x - start).round();
            self.chosen = Some(wanted.clamp(layout.min, layout.max));
        }
        if handle.drag_stopped() {
            self.drag = None;
            self.save();
        }
        if handle.clicked() {
            handle.request_focus();
        }
        if handle.has_focus() {
            ctx.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    handle.id,
                    EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                );
            });
        }
        let reset = handle.double_clicked()
            || handle.has_focus()
                && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let wanted = if handle.has_focus() {
            let keys = [
                (Key::ArrowLeft, layout.width - STEP),
                (Key::ArrowRight, layout.width + STEP),
                (Key::Home, layout.min),
                (Key::End, layout.max),
            ];
            ctx.input_mut(|input| {
                let mut keys = keys.into_iter();
                keys.find(|(key, _)| input.consume_key(Modifiers::NONE, *key))
            })
            .map(|(_, width)| width)
        } else {
            None
        };
        if reset {
            self.chosen = None;
            self.save();
        } else if let Some(width) = wanted {
            self.chosen = Some(width.clamp(layout.min, layout.max));
            self.save();
        }
        if self.chosen != before {
            ctx.request_repaint();
        }
    }
}
