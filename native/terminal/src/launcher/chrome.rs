use super::Page;
use eframe::egui::{
    self, Align, Align2, Color32, Context, Frame, Layout, Margin, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_native_terminal::{theme, ui::GeniMark};

const RAIL_DEFAULT: f32 = 136.0;
const RAIL_COMPACT: f32 = 52.0;
const RAIL_LABEL_WIDTH: f32 = 132.0;
#[cfg(windows)]
const RESIZE_BORDER: f32 = 5.0;

#[derive(Clone, Copy)]
enum Icon {
    Tasks,
    Agents,
    Inbox,
    Meetings,
    Settings,
}

#[derive(Clone, Copy)]
enum Badge {
    None,
    Waiting(usize),
    Inbox(usize),
    Live,
}

pub(super) fn manage_devices(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Manage devices"));
    let palette = theme::palette(ui.visuals());
    let color = if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 7.0, palette.raised);
        palette.ink
    } else {
        palette.muted
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(16.0, 16.0)),
        Icon::Settings,
        color,
    );
    response.on_hover_text("Manage devices")
}

pub(super) fn titlebar(
    ctx: &Context,
    geni: Option<GeniMark>,
    unread: usize,
    #[cfg(windows)] tray_available: bool,
    recording: impl FnOnce(&mut Ui),
) -> bool {
    let palette = theme::palette(&ctx.style().visuals);
    let title = ctx.input(|input| input.viewport().title.clone());
    #[cfg(windows)]
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or_default());
    let title = match title.as_deref().map(str::trim) {
        None | Some("" | "Togle Native Dev") => "Togle Dev",
        Some(title) => title,
    };
    egui::TopBottomPanel::top("workspace-titlebar")
        .exact_height(36.0)
        .frame(Frame::NONE.fill(palette.surface).inner_margin(Margin {
            left: 12,
            right: 6,
            top: 0,
            bottom: 0,
        }))
        .show(ctx, |ui| {
            let bar = ui.available_rect_before_wrap();
            let center = bar.center().y;
            brand(ui.painter(), pos2(bar.left(), center - 8.0));
            ui.painter().text(
                pos2(bar.left() + 23.0, center),
                Align2::LEFT_CENTER,
                title,
                theme::semibold(12.0),
                palette.muted,
            );
            let tools = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                #[cfg(windows)]
                ui.scope(|ui| window_buttons(ui, maximized, tray_available));
                let show_geni = geni.is_some_and(|mark| geni_button(ui, mark, unread));
                recording(ui);
                show_geni
            });
            #[cfg(windows)]
            caption_drag(ui, bar, tools.response.rect.left(), maximized);
            tools.inner
        })
        .inner
}

#[cfg(windows)]
#[derive(Clone, Copy)]
enum WindowAction {
    Minimize,
    Maximize,
    Restore,
    Close,
}

#[cfg(windows)]
impl WindowAction {
    fn label(self, tray_available: bool) -> &'static str {
        match self {
            Self::Minimize => "Minimize",
            Self::Maximize => "Maximize",
            Self::Restore => "Restore",
            Self::Close if tray_available => "Close to tray",
            Self::Close => "Close",
        }
    }

    fn command(self) -> egui::ViewportCommand {
        match self {
            Self::Minimize => egui::ViewportCommand::Minimized(true),
            Self::Maximize => egui::ViewportCommand::Maximized(true),
            Self::Restore => egui::ViewportCommand::Maximized(false),
            Self::Close => egui::ViewportCommand::Close,
        }
    }

    fn paint(self, painter: &Painter, center: Pos2, ink: Color32) {
        let point = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * (16.0 / 24.0);
        let stroke = Stroke::new(1.25_f32, ink);
        let line = |start, end| painter.line_segment([start, end], stroke);
        let outline = |min, max| {
            painter.rect_stroke(Rect::from_min_max(min, max), 1, stroke, StrokeKind::Middle);
        };
        match self {
            Self::Minimize => {
                line(point(5.0, 12.0), point(19.0, 12.0));
            }
            Self::Maximize => outline(point(5.0, 5.0), point(19.0, 19.0)),
            Self::Restore => {
                outline(point(5.0, 9.0), point(15.0, 19.0));
                let back = [
                    (9.0, 9.0),
                    (9.0, 6.5),
                    (10.5, 5.0),
                    (17.5, 5.0),
                    (19.0, 6.5),
                    (19.0, 13.5),
                    (17.5, 15.0),
                    (15.0, 15.0),
                ];
                painter.add(Shape::line(back.map(|(x, y)| point(x, y)).to_vec(), stroke));
            }
            Self::Close => {
                line(point(6.0, 6.0), point(18.0, 18.0));
                line(point(18.0, 6.0), point(6.0, 18.0));
            }
        }
    }
}

#[cfg(windows)]
fn window_buttons(ui: &mut Ui, maximized: bool, tray_available: bool) {
    let palette = theme::palette(ui.visuals());
    let size = if maximized {
        WindowAction::Restore
    } else {
        WindowAction::Maximize
    };
    ui.spacing_mut().item_spacing.x = 2.0;
    for action in [WindowAction::Close, size, WindowAction::Minimize] {
        let label = action.label(tray_available);
        let (rect, response) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let mut ink = palette.muted;
        if response.hovered() {
            let close = matches!(action, WindowAction::Close);
            let fill = if close {
                Color32::from_rgb(92, 42, 51)
            } else {
                palette.raised
            };
            ink = if close { Color32::WHITE } else { palette.ink };
            ui.painter().rect_filled(rect, 6, fill);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                6,
                Stroke::new(1.0_f32, palette.accent),
                StrokeKind::Inside,
            );
        }
        action.paint(ui.painter(), rect.center(), ink);
        let tooltip = if matches!(action, WindowAction::Close) && tray_available {
            "Close to tray · Togle keeps running"
        } else {
            label
        };
        if response.on_hover_text(tooltip).clicked() {
            ui.ctx().send_viewport_cmd(action.command());
        }
    }
}

#[cfg(windows)]
fn caption_drag(ui: &mut Ui, bar: Rect, tools_left: f32, maximized: bool) {
    let edge = if maximized { 0.0 } else { RESIZE_BORDER };
    let start = pos2(ui.ctx().content_rect().left() + edge, bar.top() + edge);
    let end = pos2(tools_left, bar.bottom());
    if end.x <= start.x {
        return;
    }
    let drag = ui.interact(
        Rect::from_min_max(start, end),
        ui.id().with("window-drag"),
        Sense::click_and_drag().difference(Sense::focusable_noninteractive()),
    );
    if drag.double_clicked_by(egui::PointerButton::Primary) {
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

#[cfg(windows)]
pub(super) fn window_resize(ctx: &Context) {
    let (pointer, press) = ctx.input(|input| {
        if input.viewport().maximized.unwrap_or_default() {
            return (None, false);
        }
        (input.pointer.hover_pos(), input.pointer.primary_pressed())
    });
    if let Some(pointer) = pointer
        && let Some((direction, cursor)) = resize_edge(ctx.content_rect(), pointer)
    {
        ctx.set_cursor_icon(cursor);
        if press {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
        }
    }
}

#[cfg(windows)]
fn resize_edge(bounds: Rect, pointer: Pos2) -> Option<(egui::ResizeDirection, egui::CursorIcon)> {
    use egui::{CursorIcon, ResizeDirection};

    if !bounds.contains(pointer) {
        return None;
    }
    let left = pointer.x < bounds.left() + RESIZE_BORDER;
    let right = pointer.x > bounds.right() - RESIZE_BORDER;
    let top = pointer.y < bounds.top() + RESIZE_BORDER;
    let bottom = pointer.y > bounds.bottom() - RESIZE_BORDER;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    }
}

#[cfg(all(test, windows))]
mod window_tests {
    use super::*;
    use egui::{
        Event, Modifiers, PointerButton, RawInput, ResizeDirection, ViewportCommand, ViewportId,
    };

    fn render(
        ctx: &Context,
        maximized: bool,
        time: f64,
        events: Vec<Event>,
    ) -> Vec<ViewportCommand> {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500.0, 620.0))),
            time: Some(time),
            events,
            ..RawInput::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .maximized = Some(maximized);
        ctx.run(input, |ctx| {
            window_resize(ctx);
            titlebar(ctx, Some(GeniMark::Offline), 0, false, |_| {});
        })
        .viewport_output[&ViewportId::ROOT]
            .commands
            .clone()
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn test_context(maximized: bool) -> Context {
        let ctx = Context::default();
        theme::apply_desktop(&ctx);
        render(&ctx, maximized, 0.0, vec![]);
        ctx
    }

    #[test]
    fn caption_buttons_send_window_commands_in_product_order() {
        for (x, maximized, command) in [
            (415.0, false, ViewportCommand::Minimized(true)),
            (447.0, false, ViewportCommand::Maximized(true)),
            (447.0, true, ViewportCommand::Maximized(false)),
            (479.0, false, ViewportCommand::Close),
        ] {
            let ctx = test_context(maximized);
            let position = pos2(x, 18.0);
            render(
                &ctx,
                maximized,
                0.1,
                vec![Event::PointerMoved(position), button(position, true)],
            );
            let released = render(&ctx, maximized, 0.2, vec![button(position, false)]);
            assert!(
                released.contains(&command),
                "{released:?} did not contain {command:?}"
            );
        }
    }

    #[test]
    fn caption_drag_and_double_click_leave_the_buttons_interactive() {
        let start = pos2(125.0, 18.0);
        let ctx = test_context(false);
        render(
            &ctx,
            false,
            0.1,
            vec![Event::PointerMoved(start), button(start, true)],
        );
        assert!(
            render(
                &ctx,
                false,
                0.2,
                vec![Event::PointerMoved(start + vec2(25.0, 0.0))]
            )
            .contains(&ViewportCommand::StartDrag)
        );

        for maximized in [false, true] {
            let ctx = test_context(maximized);
            render(
                &ctx,
                maximized,
                0.1,
                vec![Event::PointerMoved(start), button(start, true)],
            );
            render(&ctx, maximized, 0.15, vec![button(start, false)]);
            render(&ctx, maximized, 0.2, vec![button(start, true)]);
            assert!(
                render(&ctx, maximized, 0.25, vec![button(start, false)])
                    .contains(&ViewportCommand::Maximized(!maximized))
            );
        }
    }

    #[test]
    fn resize_routes_edges_and_corners_only_when_restored() {
        let cases = [
            (pos2(250.0, 2.0), ResizeDirection::North),
            (pos2(250.0, 618.0), ResizeDirection::South),
            (pos2(498.0, 310.0), ResizeDirection::East),
            (pos2(2.0, 310.0), ResizeDirection::West),
            (pos2(498.0, 2.0), ResizeDirection::NorthEast),
            (pos2(498.0, 618.0), ResizeDirection::SouthEast),
            (pos2(2.0, 2.0), ResizeDirection::NorthWest),
            (pos2(2.0, 618.0), ResizeDirection::SouthWest),
        ];
        for maximized in [false, true] {
            for (position, direction) in cases {
                let ctx = test_context(maximized);
                let commands = render(
                    &ctx,
                    maximized,
                    0.1,
                    vec![Event::PointerMoved(position), button(position, true)],
                );
                assert_eq!(
                    commands.contains(&ViewportCommand::BeginResize(direction)),
                    !maximized
                );
            }
        }
    }
}

/// Returns whether someone pressed a tab, also the one in view.
pub(super) fn navigation(
    ctx: &Context,
    page: &mut Page,
    waiting_tasks: usize,
    waiting_agents: usize,
    inbox_updates: usize,
    recording: bool,
) -> bool {
    let narrow = ctx.content_rect().width() <= 560.0;
    let palette = theme::palette(&ctx.style().visuals);
    let frame = Frame::NONE.fill(palette.bg).inner_margin(Margin {
        left: 10,
        right: 9,
        top: 10,
        bottom: 10,
    });
    let rail = if narrow {
        egui::SidePanel::left("workspace-nav-compact")
            .resizable(false)
            .exact_width(RAIL_COMPACT)
    } else {
        egui::SidePanel::left("workspace-nav")
            .default_width(RAIL_DEFAULT)
            .width_range(RAIL_COMPACT..=240.0)
    };
    let shown = rail.frame(frame).show(ctx, |ui| {
        let compact = narrow || ui.available_width() + 19.0 < RAIL_LABEL_WIDTH;
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut chosen = false;
        // These are the four places in the Electron shell. Settings stays at the rail's foot.
        for (destination, label, icon, badge) in [
            (
                Page::Tasks,
                "Tasks",
                Icon::Tasks,
                Badge::Waiting(waiting_tasks),
            ),
            (
                Page::Agents,
                "Agents",
                Icon::Agents,
                Badge::Waiting(waiting_agents),
            ),
            (
                Page::Inbox,
                "Inbox",
                Icon::Inbox,
                Badge::Inbox(inbox_updates),
            ),
            (
                Page::Meetings,
                "Meetings",
                Icon::Meetings,
                if recording { Badge::Live } else { Badge::None },
            ),
        ] {
            if place(ui, label, icon, *page == destination, compact, badge).clicked() {
                *page = destination;
                chosen = true;
            }
        }
        ui.add_space((ui.available_height() - 32.0).max(0.0));
        if place(
            ui,
            "Settings",
            Icon::Settings,
            *page == Page::AiConnection,
            compact,
            Badge::None,
        )
        .clicked()
        {
            *page = Page::AiConnection;
            chosen = true;
        }
        chosen
    });
    if !narrow {
        let edge = pos2(shown.response.rect.right(), shown.response.rect.center().y);
        ctx.layer_painter(shown.response.layer_id).rect_filled(
            Rect::from_center_size(edge, vec2(4.0, 36.0)),
            2.0,
            palette.muted.gamma_multiply(0.55),
        );
    }
    shown.inner
}

fn place(
    ui: &mut Ui,
    label: &str,
    icon: Icon,
    selected: bool,
    compact: bool,
    badge: Badge,
) -> Response {
    let palette = theme::palette(ui.visuals());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    response.widget_info(|| {
        let label = match badge {
            Badge::Waiting(count) if count > 0 => format!("{label}, {count} waiting for you"),
            Badge::Inbox(count) if count > 0 => format!("{label}, {count} open updates"),
            Badge::Live => format!("{label}, recording"),
            _ => label.to_owned(),
        };
        WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, label)
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    let ink = if selected {
        painter.rect_filled(rect, 8.0, palette.accent_soft);
        palette.accent
    } else if response.hovered() {
        painter.rect_filled(rect, 8.0, palette.raised);
        palette.ink
    } else {
        palette.muted
    };
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            8.0,
            Stroke::new(1.0_f32, palette.accent),
            StrokeKind::Inside,
        );
    }
    let center = if compact {
        rect.center()
    } else {
        pos2(rect.left() + 16.0, rect.center().y)
    };
    paint_icon(
        painter,
        Rect::from_center_size(center, vec2(16.0, 16.0)),
        icon,
        ink,
    );
    let mut text_right = rect.right() - 8.0;
    let count_style = match badge {
        Badge::Waiting(count) => Some((count, palette.wait_soft, palette.wait)),
        Badge::Inbox(count) => Some((count, palette.accent, Color32::WHITE)),
        _ => None,
    };
    if let Some((count, fill, text)) = count_style
        && count > 0
    {
        let count = if count > 99 {
            "99+".into()
        } else {
            count.to_string()
        };
        let size = if compact { 10.0 } else { 11.0 };
        let label = painter.layout_no_wrap(count, theme::semibold(size), text);
        let width = label.size().x + if compact { 8.0 } else { 14.0 };
        let badge = if compact {
            Rect::from_min_size(
                pos2(rect.right() - width - 2.0, rect.top() + 1.0),
                vec2(width, 16.0),
            )
        } else {
            Rect::from_center_size(pos2(text_right - width / 2.0, center.y), vec2(width, 17.0))
        };
        painter.rect_filled(badge, 9.0, fill);
        painter.galley(badge.center() - label.size() / 2.0, label, text);
        text_right = badge.left() - 4.0;
    }
    if matches!(badge, Badge::Live) {
        let (dot, radius) = if compact {
            (pos2(rect.right() - 11.5, rect.top() + 9.5), 3.5)
        } else {
            (pos2(text_right - 4.0, center.y), 4.0)
        };
        painter.circle_filled(dot, radius, palette.accent);
        text_right -= 12.0;
    }
    if !compact {
        let text_left = rect.left() + 33.0;
        painter
            .with_clip_rect(Rect::from_min_max(
                pos2(text_left, rect.top()),
                pos2(text_right, rect.bottom()),
            ))
            .text(
                pos2(text_left, center.y),
                Align2::LEFT_CENTER,
                label,
                theme::semibold(13.0),
                ink,
            );
    }
    response.on_hover_text(label)
}

fn geni_button(ui: &mut Ui, mark: GeniMark, unread: usize) -> bool {
    let palette = theme::palette(ui.visuals());
    let painter = ui.painter();
    let text = painter.layout_no_wrap("Ask Geni".into(), theme::semibold(12.0), palette.accent);
    let count = (unread > 0).then(|| {
        painter.layout_no_wrap(
            togle_native_terminal::ui::compact_count(unread),
            theme::semibold(10.0),
            palette.wait,
        )
    });
    let compact = ui.available_width() < 305.0;
    let width = if compact {
        32.0
    } else {
        text.size().x
            + 41.0
            + count
                .as_ref()
                .map_or(0.0, |label| label.size().x.max(8.0) + 15.0)
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    let description = if unread > 0 {
        format!("Ask Geni, {unread} to review")
    } else {
        "Ask Geni".into()
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &description));
    let painter = ui.painter();
    let fill = if response.hovered() {
        palette.raised
    } else {
        palette.surface.lerp_to_gamma(palette.accent_soft, 0.48)
    };
    let outline = if response.has_focus() {
        palette.accent
    } else if response.hovered() {
        palette.line
    } else {
        palette.accent.gamma_multiply(0.18)
    };
    painter.rect(
        rect,
        14.0,
        fill,
        Stroke::new(1.0_f32, outline),
        StrokeKind::Inside,
    );
    let center = pos2(rect.left() + 16.0, rect.center().y);
    mark.paint(ui, center, 18.0);
    if !compact {
        painter.galley(
            pos2(rect.left() + 31.0, center.y - text.size().y / 2.0),
            text,
            palette.accent,
        );
        if let Some(count) = count {
            let width = count.size().x.max(8.0) + 8.0;
            let badge = Rect::from_center_size(
                pos2(rect.right() - 10.0 - width / 2.0, center.y),
                vec2(width, 16.0),
            );
            painter.rect_filled(badge, 8.0, palette.wait_soft);
            painter.galley(badge.center() - count.size() / 2.0, count, palette.wait);
        }
    }
    response.on_hover_text(description).clicked()
}

fn brand(painter: &Painter, origin: Pos2) {
    // WindowBar.tsx's Togle mark at its 16 px titlebar size.
    let point = |x: f32, y: f32| origin + vec2(x / 64.0, y / 64.0);
    painter.rect_filled(
        Rect::from_min_max(point(48.0, 48.0), point(976.0, 976.0)),
        3.4,
        Color32::from_rgb(83, 98, 231),
    );
    let white = Color32::from_rgb(248, 250, 255);
    for (left, top, right, bottom) in [(434.0, 352.0, 590.0, 766.0), (232.0, 250.0, 792.0, 406.0)] {
        painter.rect_filled(
            Rect::from_min_max(point(left, top), point(right, bottom)),
            1.2,
            white,
        );
    }
    painter.circle_filled(point(724.0, 328.0), 1.47, Color32::from_rgb(145, 238, 208));
}

fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    // The shell uses the product's 24-unit navigation glyphs from Icon.tsx.
    let scale = rect.width() / 24.0;
    let point = |x: f32, y: f32| rect.min + vec2(x, y) * scale;
    let stroke = Stroke::new(1.25_f32, color);
    let line = |points: &[(f32, f32)]| {
        painter.add(Shape::line(
            points.iter().map(|&(x, y)| point(x, y)).collect(),
            stroke,
        ));
    };
    let box_outline = |x1, y1, x2, y2| {
        painter.rect_stroke(
            Rect::from_min_max(point(x1, y1), point(x2, y2)),
            2.0,
            stroke,
            StrokeKind::Middle,
        );
    };
    match icon {
        Icon::Tasks => {
            line(&[(3.0, 6.4), (5.1, 8.5), (9.0, 4.5)]);
            line(&[(13.0, 6.5), (21.0, 6.5)]);
            line(&[(13.0, 17.0), (19.0, 17.0)]);
            painter.circle_stroke(point(6.0, 17.0), 3.0 * scale, stroke);
        }
        Icon::Agents => {
            box_outline(4.0, 7.0, 20.0, 20.0);
            line(&[(9.0, 3.0), (12.0, 3.0), (12.0, 7.0)]);
            for x in [2.0, 9.0, 15.0, 22.0] {
                line(&[(x, 12.0), (x, 15.0)]);
            }
        }
        Icon::Inbox => {
            line(&[
                (3.0, 13.0),
                (6.0, 4.0),
                (18.0, 4.0),
                (21.0, 13.0),
                (21.0, 19.0),
                (20.0, 20.0),
                (4.0, 20.0),
                (3.0, 19.0),
                (3.0, 13.0),
            ]);
            line(&[
                (3.0, 13.0),
                (8.0, 13.0),
                (10.0, 16.0),
                (14.0, 16.0),
                (16.0, 13.0),
                (21.0, 13.0),
            ]);
        }
        Icon::Meetings => {
            box_outline(3.0, 5.0, 21.0, 21.0);
            line(&[(3.0, 10.0), (21.0, 10.0)]);
            for x in [8.0, 16.0] {
                line(&[(x, 3.0), (x, 7.0)]);
            }
            for (x, y, width) in [
                (7.0, 14.0, 2.0),
                (12.0, 14.0, 1.0),
                (16.0, 14.0, 1.0),
                (7.0, 17.0, 2.0),
                (12.0, 17.0, 1.0),
            ] {
                line(&[(x, y), (x + width, y)]);
            }
        }
        Icon::Settings => togle_native_terminal::ui::settings_icon(painter, rect, color),
    }
}
