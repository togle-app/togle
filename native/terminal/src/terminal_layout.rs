use crate::launcher::keys::taken;
use eframe::egui::{self, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use togle_native_terminal::{
    pages::terminal::{
        Connection,
        desk::{self, FootPress, StripPress},
    },
    terminal_look::{TerminalLook, over_screen},
    theme,
    ui::{AgentMark, PANE_MARGIN},
    view,
};

pub const MAX_PANES: usize = togle_session::MAX_TERMINAL_PANES;
const GUTTER: f32 = 4.0;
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
                let color = if busy { palette.accent } else { palette.line };
                ui.painter().rect_filled(divider, 0, color);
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

#[derive(Default)]
pub struct Controls {
    pub split: bool,
    pub zoom: Option<Command>,
    pub close: bool,
}

/// Local and paired terminals have the same frame. The whole pane has the
/// background of its screen, from edge to edge.
pub fn pane_ui(parent: &mut Ui, id: impl std::hash::Hash, bounds: Rect) -> Ui {
    let look = TerminalLook::of(parent.ctx());
    let ground = look.palette(parent.visuals()).background;
    parent.painter().rect_filled(bounds, 0, ground);
    over_screen(parent, id, bounds)
}

/// The place of the terminals. They reach the edges of their page, below what
/// stands over them.
pub fn place(ui: &Ui) -> Rect {
    let page = (ui.max_rect() + PANE_MARGIN).intersect(ui.clip_rect());
    let top = ui.available_rect_before_wrap().top();
    if top <= ui.max_rect().top() + 0.5 {
        return page;
    }
    page.with_min_y(top.min(page.bottom()))
}

/// The program in a pane, and whether someone works there.
pub struct Title<'a> {
    pub text: &'a str,
    pub mark: Option<AgentMark>,
    pub active: bool,
}

#[derive(Default)]
pub struct HeaderAction {
    pub focus: bool,
    pub command: Option<Command>,
    /// The search opens, or closes again.
    pub find: bool,
}

/// The strip over a pane. Only the pane that someone works in has `controls`.
pub fn pane_header(
    ui: &mut Ui,
    title: Title<'_>,
    zoom: Option<Command>,
    controls: Option<Controls>,
) -> HeaderAction {
    let mut action = HeaderAction::default();
    let room = ui.available_rect_before_wrap();
    let place = Rect::from_min_size(room.min, vec2(room.width(), desk::STRIP));
    let builder = egui::UiBuilder::new().id(ui.id().with("strip"));
    let mut top = ui.new_child(builder.max_rect(place));
    // The strip belongs to the page, whatever colors its terminal has.
    top.reset_style();
    let p = theme::palette(top.visuals());
    let some = controls.as_ref();
    let strip = desk::Strip {
        name: title.text,
        mark: title.mark,
        active: title.active,
        width: room.width(),
        splits: some.is_some_and(|controls| controls.split),
        whole: some
            .and_then(|controls| controls.zoom)
            .map(|zoom| matches!(zoom, Command::Restore)),
        closes: some.is_some_and(|controls| controls.close),
    };
    for press in view::show(&mut top, place, desk::strip(p, strip)).actions {
        match press {
            StripPress::Choose => {
                action.focus = true;
                let twice = |input: &egui::InputState| {
                    let pointer = &input.pointer;
                    pointer.button_double_clicked(PointerButton::Primary)
                };
                if top.input(twice) {
                    action.command = zoom;
                }
            }
            StripPress::Close => action.command = Some(Command::Close),
            StripPress::Whole => action.command = zoom,
            StripPress::Add => {
                let wide = room.width() >= room.height();
                let axis = if wide { Axis::Columns } else { Axis::Rows };
                action.command = Some(Command::Split(axis));
            }
            StripPress::Right => action.command = Some(Command::Split(Axis::Columns)),
            StripPress::Down => action.command = Some(Command::Split(Axis::Rows)),
            StripPress::Find => action.find = true,
        }
    }
    match some.and_then(|controls| controls.keys(ui)) {
        Some(Key::D) => action.command = Some(Command::Split(Axis::Columns)),
        Some(Key::E) => action.command = Some(Command::Split(Axis::Rows)),
        Some(_) => action.find = true,
        None => {}
    }
    // The screen begins right below it.
    let between = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
    ui.advance_cursor_after_rect(place);
    ui.spacing_mut().item_spacing.y = between;
    action
}

/// What the line below a terminal has left between its two ends, and whether
/// someone wants to add files.
pub struct Foot {
    pub rest: Rect,
    pub attaches: bool,
}

/// The line below a terminal. `attach` says whether files can go in, and
/// whether that works at the moment.
pub fn foot(
    parent: &mut Ui,
    id: impl std::hash::Hash,
    bar: Rect,
    connection: &Connection,
    attach: Option<bool>,
) -> Foot {
    let builder = egui::UiBuilder::new().id(parent.id().with(id));
    let mut ui = parent.new_child(builder.max_rect(bar));
    ui.set_clip_rect(bar.intersect(parent.clip_rect()));
    let p = theme::palette(ui.visuals());
    ui.painter().rect_filled(bar, 0, p.list);
    let line = Rect::from_min_size(bar.min, vec2(bar.width(), 1.));
    ui.painter().rect_filled(line, 0, p.line);
    let top = bar.top() + 1.;
    let state = view::lay(&ui, desk::state::<()>(p, connection), None, None);
    let start = bar.left() + 14.;
    let end = start + state.size().x;
    state.show(&mut ui, pos2(start, top));
    let tools = view::lay(&ui, desk::tools(p, attach), None, None);
    let right = bar.right() - desk::TOOLS;
    let mut attaches = false;
    for press in tools.show(&mut ui, pos2(right, top)).actions {
        match press {
            FootPress::Attach => attaches = true,
            FootPress::Shortcuts => {
                ui.data_mut(|data| data.insert_temp(shortcuts(), true));
                ui.ctx().request_repaint();
            }
        }
    }
    let rest = Rect::from_min_max(pos2(end + 9., top), pos2(right - 6., bar.bottom()));
    Foot { rest, attaches }
}

fn shortcuts() -> egui::Id {
    egui::Id::new("terminal-shortcuts")
}

/// Someone pressed the button for the shortcuts, since the last look.
pub fn wants_shortcuts(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| data.remove_temp::<bool>(shortcuts()))
        .is_some()
}

impl Controls {
    /// The keys for the pane that someone works in. A dialog keeps them.
    fn keys(&self, ui: &Ui) -> Option<Key> {
        if ui.memory(|memory| memory.top_modal_layer().is_some()) {
            return None;
        }
        let commands = Modifiers::COMMAND | Modifiers::SHIFT;
        let splits = [Key::D, Key::E].into_iter().filter(|_| self.split);
        ui.input_mut(|input| {
            let mut keys = std::iter::once(Key::F).chain(splits);
            keys.find(|key| taken(input, commands, *key))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Theme;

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
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let pane = pane_ui(ui, "pane", bounds);
                    assert_eq!(pane.visuals().dark_mode, look.dark(ui.visuals()));
                });
            });
            let visuals = &ctx.style().visuals;
            let ground = look.palette(visuals).background;
            let filled = output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(part)
                    if part.rect == bounds && part.fill == ground)
            });
            assert!(filled, "{look:?}");
        }
    }

    #[test]
    fn the_keys_of_the_terminal_split_the_pane_and_open_its_search() {
        let commands = Modifiers::CTRL | Modifiers::COMMAND | Modifiers::SHIFT;
        let pressed = |key, split| {
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: commands,
            };
            let input = egui::RawInput {
                events: vec![event],
                ..Default::default()
            };
            let mut action = HeaderAction::default();
            let ctx = egui::Context::default();
            theme::apply_desktop_style(&ctx);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let controls = Controls {
                        split,
                        ..Controls::default()
                    };
                    let title = Title {
                        text: "Codex",
                        mark: None,
                        active: true,
                    };
                    action = pane_header(ui, title, None, Some(controls));
                });
            });
            let axis = match action.command {
                Some(Command::Split(axis)) => Some(axis),
                _ => None,
            };
            (axis, action.find)
        };
        assert!(matches!(
            pressed(Key::D, true),
            (Some(Axis::Columns), false)
        ));
        assert!(matches!(pressed(Key::E, true), (Some(Axis::Rows), false)));
        assert!(matches!(pressed(Key::D, false), (None, false)));
        assert!(matches!(pressed(Key::F, false), (None, true)));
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
