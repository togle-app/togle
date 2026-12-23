use eframe::egui::{
    self, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Theme, Ui, pos2, vec2,
};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use togle_native_terminal::{terminal_look::TerminalLook, theme};

pub const MAX_PANES: usize = togle_session::MAX_TERMINAL_PANES;
const GUTTER: f32 = 6.0;
const RATIO: std::ops::RangeInclusive<f32> = 0.15..=0.85;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum PaneId {
    #[default]
    Primary,
    Shell(u64),
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub enum Axis {
    Columns,
    Rows,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Tree {
    Pane(PaneId),
    Split {
        axis: Axis,
        ratio: f32,
        first: Box<Tree>,
        second: Box<Tree>,
    },
}

impl Default for Tree {
    fn default() -> Self {
        Self::Pane(PaneId::Primary)
    }
}

impl Tree {
    fn first(&self) -> PaneId {
        match self {
            Self::Pane(id) => *id,
            Self::Split { first, .. } => first.first(),
        }
    }

    fn shallowest(&self, depth: usize) -> (PaneId, usize) {
        match self {
            Self::Pane(id) => (*id, depth),
            Self::Split { first, second, .. } => {
                let left = first.shallowest(depth + 1);
                let right = second.shallowest(depth + 1);
                if left.1 <= right.1 { left } else { right }
            }
        }
    }

    pub fn split(&mut self, target: PaneId, shell: u64, axis: Axis) -> bool {
        match self {
            Self::Pane(id) if *id == target => {
                *self = Self::Split {
                    axis,
                    ratio: 0.5,
                    first: Box::new(Self::Pane(target)),
                    second: Box::new(Self::Pane(PaneId::Shell(shell))),
                };
                true
            }
            Self::Pane(_) => false,
            Self::Split { first, second, .. } => {
                first.split(target, shell, axis) || second.split(target, shell, axis)
            }
        }
    }

    fn prune(self, keep: &mut impl FnMut(PaneId) -> bool) -> Option<Self> {
        match self {
            Self::Pane(id) => keep(id).then_some(Self::Pane(id)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => match (first.prune(keep), second.prune(keep)) {
                (Some(first), Some(second)) => Some(Self::Split {
                    axis,
                    ratio: ratio.clamp(*RATIO.start(), *RATIO.end()),
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (first, second) => first.or(second),
            },
        }
    }

    pub fn remove_shell(&mut self, shell: u64) {
        *self = std::mem::take(self)
            .prune(&mut |id| id != PaneId::Shell(shell))
            .unwrap_or_default();
    }

    pub(crate) fn reconcile(self, shells: &[u64]) -> Self {
        let mut seen = Vec::with_capacity(shells.len() + 1);
        let mut tree = self
            .prune(&mut |id| {
                let exists = match id {
                    PaneId::Primary => true,
                    PaneId::Shell(shell) => shells.contains(&shell),
                };
                if exists && !seen.contains(&id) {
                    seen.push(id);
                    true
                } else {
                    false
                }
            })
            .unwrap_or_default();
        if !seen.contains(&PaneId::Primary) {
            tree = Self::default();
            seen.clear();
        }
        for &shell in shells {
            if !seen.contains(&PaneId::Shell(shell)) {
                seen.push(PaneId::Shell(shell));
                let (target, depth) = tree.shallowest(0);
                let axis = if depth % 2 == 0 {
                    Axis::Columns
                } else {
                    Axis::Rows
                };
                tree.split(target, shell, axis);
            }
        }
        tree
    }

    pub fn load(path: Option<&Path>, shells: &[u64]) -> Self {
        let saved = path.and_then(|path| {
            let mut data = Vec::new();
            std::fs::File::open(path)
                .ok()?
                .take(16_384)
                .read_to_end(&mut data)
                .ok()?;
            serde_json::from_slice::<Self>(&data).ok()
        });
        saved.unwrap_or_default().reconcile(shells)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if matches!(self, Self::Pane(_)) {
            return match std::fs::remove_file(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        std::fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(&mut file, self)?;
        file.flush()?;
        file.persist(path)?;
        Ok(())
    }

    pub fn geometry(&mut self, ui: &mut Ui, bounds: Rect, scope: u64) -> Geometry {
        let mut geometry = Geometry {
            panes: Vec::with_capacity(MAX_PANES),
            saved_change: false,
        };
        self.visit(ui, bounds, scope, &mut geometry);
        geometry
    }

    fn visit(&mut self, ui: &mut Ui, bounds: Rect, scope: u64, geometry: &mut Geometry) {
        match self {
            Self::Pane(id) => geometry.panes.push((*id, bounds)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let id = ui.make_persistent_id(("terminal-divider", scope, second.first()));
                let divider = axis.partition(bounds, *ratio).1;
                let response = ui
                    .interact(divider, id, Sense::click_and_drag())
                    .on_hover_cursor(axis.cursor());
                if response.clicked() || response.drag_started() {
                    response.request_focus();
                }
                let original = *ratio;
                if response.double_clicked() {
                    *ratio = 0.5;
                } else if response.dragged() {
                    ui.ctx().set_cursor_icon(axis.cursor());
                    if let Some(pointer) = response.interact_pointer_pos() {
                        *ratio = axis.ratio(bounds, pointer);
                    }
                } else if response.has_focus() {
                    ui.input_mut(|input| {
                        let (less, more) = axis.keys();
                        if input.consume_key(Modifiers::NONE, less) {
                            *ratio -= 0.05;
                        }
                        if input.consume_key(Modifiers::NONE, more) {
                            *ratio += 0.05;
                        }
                    });
                }
                *ratio = ratio.clamp(*RATIO.start(), *RATIO.end());
                if *ratio != original {
                    ui.ctx().request_repaint();
                }
                geometry.saved_change |=
                    response.drag_stopped() || (*ratio != original && !response.dragged());
                let (before, divider, after) = axis.partition(bounds, *ratio);
                let palette = theme::palette(ui.visuals());
                let busy = response.hovered() || response.dragged() || response.has_focus();
                let stroke = if busy { palette.accent } else { palette.line };
                ui.painter().rect_filled(
                    axis.line(divider, if busy { 2.0 } else { 1.0 }),
                    1,
                    stroke,
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Other, true, axis.label())
                });
                ui.ctx().accesskit_node_builder(id, |node| {
                    node.set_role(egui::accesskit::Role::Splitter);
                    node.set_numeric_value(f64::from((*ratio * 100.0).round()));
                    node.set_min_numeric_value(15.0);
                    node.set_max_numeric_value(85.0);
                });
                first.visit(ui, before, scope, geometry);
                second.visit(ui, after, scope, geometry);
            }
        }
    }
}

pub fn preference_path(endpoint: &Path, session: u64) -> Option<PathBuf> {
    let mut name = endpoint.file_name()?.to_os_string();
    name.push(format!(".terminal-layout-{session}.json"));
    if endpoint.is_absolute() {
        Some(endpoint.with_file_name(name))
    } else {
        Some(
            togle_native_host::dev_home()
                .ok()?
                .join("terminal-layouts")
                .join(name),
        )
    }
}

pub struct Geometry {
    pub panes: Vec<(PaneId, Rect)>,
    pub saved_change: bool,
}

impl Axis {
    fn partition(self, bounds: Rect, ratio: f32) -> (Rect, Rect, Rect) {
        let (start, end) = match self {
            Self::Columns => (bounds.left(), bounds.right()),
            Self::Rows => (bounds.top(), bounds.bottom()),
        };
        let extent = (end - start).max(0.0);
        let gutter = GUTTER.min(extent);
        let first_end = start + (extent - gutter) * ratio;
        let second_start = first_end + gutter;
        match self {
            Self::Columns => (
                Rect::from_min_max(bounds.min, pos2(first_end, bounds.bottom())),
                Rect::from_min_max(
                    pos2(first_end, bounds.top()),
                    pos2(second_start, bounds.bottom()),
                ),
                Rect::from_min_max(pos2(second_start, bounds.top()), bounds.max),
            ),
            Self::Rows => (
                Rect::from_min_max(bounds.min, pos2(bounds.right(), first_end)),
                Rect::from_min_max(
                    pos2(bounds.left(), first_end),
                    pos2(bounds.right(), second_start),
                ),
                Rect::from_min_max(pos2(bounds.left(), second_start), bounds.max),
            ),
        }
    }

    fn ratio(self, bounds: Rect, pointer: Pos2) -> f32 {
        let (offset, extent) = match self {
            Self::Columns => (pointer.x - bounds.left(), bounds.width()),
            Self::Rows => (pointer.y - bounds.top(), bounds.height()),
        };
        (offset - GUTTER / 2.0) / (extent - GUTTER).max(1.0)
    }

    fn keys(self) -> (Key, Key) {
        match self {
            Self::Columns => (Key::ArrowLeft, Key::ArrowRight),
            Self::Rows => (Key::ArrowUp, Key::ArrowDown),
        }
    }

    fn cursor(self) -> egui::CursorIcon {
        match self {
            Self::Columns => egui::CursorIcon::ResizeHorizontal,
            Self::Rows => egui::CursorIcon::ResizeVertical,
        }
    }

    fn line(self, divider: Rect, thickness: f32) -> Rect {
        let size = match self {
            Self::Columns => vec2(thickness, divider.height()),
            Self::Rows => vec2(divider.width(), thickness),
        };
        Rect::from_center_size(divider.center(), size)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Columns => "Resize columns",
            Self::Rows => "Resize rows",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Command {
    Split(Axis),
    Maximize,
    Restore,
    Close,
}

pub struct Controls {
    pub split: bool,
    pub zoom: Option<Command>,
    pub close: bool,
}

/// Use the same pane chrome and controls for local and paired terminals. The
/// whole pane has the background of its screen, from edge to edge.
pub fn pane_ui(
    parent: &mut Ui,
    id: impl std::hash::Hash,
    bounds: Rect,
    active: Option<bool>,
) -> Ui {
    let palette = theme::palette(parent.visuals());
    let look = TerminalLook::of(parent.ctx());
    let ground = look.palette(parent.visuals()).background;
    let content = if let Some(active) = active {
        let outline = if active { palette.accent } else { palette.line };
        parent.painter().rect(
            bounds,
            8,
            ground,
            Stroke::new(1.0_f32, outline),
            StrokeKind::Inside,
        );
        bounds.shrink2(vec2(6.0, 4.0).min(bounds.size() / 2.0))
    } else {
        parent.painter().rect_filled(bounds, 0, ground);
        bounds
    };
    let mut child = parent.new_child(egui::UiBuilder::new().id(id).max_rect(content));
    child.set_clip_rect(content.intersect(parent.clip_rect()));
    let dark = look.dark(parent.visuals());
    if dark != parent.visuals().dark_mode {
        // The title and the notes have to stand out from this background.
        let theme = if dark { Theme::Dark } else { Theme::Light };
        child.set_style(parent.ctx().style_of(theme));
    }
    child
}

#[derive(Default)]
pub struct HeaderAction {
    pub focus: bool,
    pub command: Option<Command>,
    pub toggle_input: bool,
}

pub fn pane_header(
    ui: &mut Ui,
    title: &str,
    zoom: Option<Command>,
    controls: Option<Controls>,
    input: Option<bool>,
) -> HeaderAction {
    let muted = theme::palette(ui.visuals()).muted;
    let mut action = HeaderAction::default();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        action.toggle_input = mark(ui, input);
        let reserve = controls.as_ref().map_or(0., |c| {
            (2 * u8::from(c.split) + u8::from(c.close) + u8::from(c.zoom.is_some())) as f32 * 23.
                + 9.
        });
        let width = (ui.available_width() - reserve).max(12.);
        let label = ui
            .scope(|ui| {
                ui.set_max_width(width);
                ui.add(
                    egui::Label::new(egui::RichText::new(title).color(muted).size(11.0))
                        .truncate()
                        .sense(Sense::click()),
                )
            })
            .inner;
        if label.double_clicked() {
            action.command = zoom;
        }
        action.focus = label.clicked();
        if let Some(controls) = controls {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                action.command = controls.show(ui).or(action.command);
            });
        }
    });
    action
}

impl Controls {
    pub fn show(self, ui: &mut Ui) -> Option<Command> {
        let mut command = None;
        ui.spacing_mut().item_spacing.x = 2.0;
        if self.close && tool(ui, Command::Close, "Close pane") {
            command = Some(Command::Close);
        }
        if let Some(zoom) = self.zoom {
            let label = if matches!(zoom, Command::Restore) {
                "Restore panes"
            } else {
                "Maximize pane"
            };
            if tool(ui, zoom, label) {
                command = Some(zoom);
            }
        }
        if self.split {
            // right_to_left layout presents the split controls in the product's order.
            if tool(ui, Command::Split(Axis::Rows), "Split horizontally") {
                command = Some(Command::Split(Axis::Rows));
            }
            if tool(ui, Command::Split(Axis::Columns), "Split vertically") {
                command = Some(Command::Split(Axis::Columns));
            }
        }
        command
    }
}

fn tool(ui: &mut Ui, command: Command, label: &str) -> bool {
    let (bounds, response) = ui.allocate_exact_size(vec2(21.0, 21.0), Sense::click());
    let palette = theme::palette(ui.visuals());
    if response.hovered() {
        ui.painter().rect_filled(bounds, 4, palette.raised);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            bounds,
            4,
            Stroke::new(1.0_f32, palette.accent),
            StrokeKind::Inside,
        );
    }
    let center = bounds.center();
    let point = |(x, y): (f32, f32)| center + vec2(x, y);
    let ink = Stroke::new(
        1.25_f32,
        if response.hovered() {
            palette.ink
        } else {
            palette.muted
        },
    );
    let line = |start, end| ui.painter().line_segment([point(start), point(end)], ink);
    match command {
        Command::Split(axis) => {
            ui.painter().rect_stroke(
                Rect::from_center_size(center, vec2(12.0, 10.0)),
                2,
                ink,
                StrokeKind::Middle,
            );
            match axis {
                Axis::Columns => line((0.0, -5.0), (0.0, 5.0)),
                Axis::Rows => line((-6.0, 0.0), (6.0, 0.0)),
            };
        }
        Command::Maximize | Command::Restore => {
            let offset = if matches!(command, Command::Restore) {
                1.0
            } else {
                5.0
            };
            let arm = if matches!(command, Command::Restore) {
                -3.5
            } else {
                3.5
            };
            for sign in [-1.0_f32, 1.0] {
                let tip = offset * sign;
                let base = (offset - arm) * sign;
                line((base, tip), (tip, tip));
                line((tip, tip), (tip, base));
                line(
                    (tip, tip),
                    ((offset - arm * 1.5) * sign, (offset - arm * 1.5) * sign),
                );
            }
        }
        Command::Close => {
            line((-4.0, -4.0), (4.0, 4.0));
            line((-4.0, 4.0), (4.0, -4.0));
        }
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response.on_hover_text(label).clicked()
}

// A local pane's terminal glyph doubles as the keyboard ownership control.
// A paired or stopped pane never offers a local writer.
fn mark(ui: &mut Ui, input: Option<bool>) -> bool {
    let palette = theme::palette(ui.visuals());
    let sense = if input.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (bounds, response) = ui.allocate_exact_size(vec2(21., 21.), sense);
    let selected = input == Some(true);
    let color = if selected || response.has_focus() {
        palette.accent
    } else {
        palette.muted
    };
    if input.is_some() && (response.hovered() || response.has_focus() || selected) {
        ui.painter().rect_filled(
            bounds,
            4,
            if selected {
                palette.accent_soft
            } else {
                palette.raised
            },
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            bounds,
            4,
            Stroke::new(1.0_f32, palette.accent),
            StrokeKind::Inside,
        );
    }
    let rect = Rect::from_center_size(bounds.center(), vec2(12., 12.));
    let point = |x: f32, y: f32| rect.min + vec2(x, y);
    let stroke = Stroke::new(1.15_f32, color);
    ui.painter()
        .line_segment([point(1.0, 3.0), point(4.0, 6.0)], stroke);
    ui.painter()
        .line_segment([point(4.0, 6.0), point(1.0, 9.0)], stroke);
    ui.painter()
        .line_segment([point(6.0, 9.0), point(11.0, 9.0)], stroke);
    let Some(owned) = input else { return false };
    let label = if owned { "Release input" } else { "Take input" };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response.on_hover_text(label).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_has_the_background_of_its_screen_and_words_that_show_on_it() {
        for (app, look) in [
            (Theme::Light, "togle dark"),
            (Theme::Dark, "gruvbox light"),
            (Theme::Dark, "togle app"),
        ] {
            let ctx = egui::Context::default();
            ctx.set_theme(app);
            let look = TerminalLook::read(look);
            look.set(&ctx);
            let bounds = Rect::from_min_size(pos2(10., 10.), vec2(300., 200.));
            for active in [None, Some(false), Some(true)] {
                let output = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let pane = pane_ui(ui, "pane", bounds, active);
                        assert_eq!(pane.visuals().dark_mode, look.dark(ui.visuals()));
                    });
                });
                let visuals = &ctx.style().visuals;
                let ground = look.palette(visuals).background;
                let filled = output.shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::Rect(part)
                        if part.rect == bounds && part.fill == ground)
                });
                assert!(filled, "{look:?} {active:?}");
            }
        }
    }

    #[test]
    fn restores_live_shell_geometry_and_collapses_closed_branches() {
        let mut tree = Tree::default();
        assert!(tree.split(PaneId::Primary, 17, Axis::Columns));
        assert!(tree.split(PaneId::Shell(17), 31, Axis::Rows));
        let Tree::Split { ratio, .. } = &mut tree else {
            unreachable!()
        };
        *ratio = 0.65;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("layout.json");
        tree.save(&path).unwrap();
        assert_eq!(Tree::load(Some(&path), &[17, 31]), tree);

        tree.remove_shell(17);
        assert_eq!(Tree::load(Some(&path), &[31]), tree);
        let Tree::Split { axis, ratio, .. } = tree else {
            unreachable!()
        };
        assert_eq!((axis, ratio), (Axis::Columns, 0.65));

        tree.remove_shell(31);
        tree.save(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn drag_coordinates_reserve_the_same_gutter_in_both_directions() {
        let parent = Rect::from_min_size(pos2(20.0, 40.0), vec2(410.0, 310.0));
        for axis in [Axis::Columns, Axis::Rows] {
            let (first, gutter, second) = axis.partition(parent, 0.35);
            assert_eq!(first.union(gutter).union(second), parent);
            assert!((axis.ratio(parent, gutter.center()) - 0.35).abs() < 0.0001);
            assert_eq!(first.intersect(second).area().max(0.0), 0.0);
        }
    }
}
