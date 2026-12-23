//! F8 Show: the screen as it was, to choose a part of it and to draw on it
//! while talking. Sizes and rules of `src/renderer/src/ShowSurface.tsx`.
use super::{glyph::Glyph, shadow::Shadow};
use crate::theme::{self, palette, semibold};
use egui::{
    Align2, Color32, CursorIcon, Event, FontId, Id, Key, Painter, PointerButton, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
    epaint::{EllipseShape, tessellator::path::rounded_rectangle},
    pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};

/// A drag shorter than this is a click. A click with Draw types words there.
const SMALLEST: f32 = 8.;
const INK: Color32 = Color32::from_rgb(0xe0, 0x31, 0x31);
const LINE: f32 = 2.5;
const WORDS: f32 = 15.;
const ROUND: u8 = 8;
/// The corners of the chosen part.
pub const PART_ROUND: f32 = 10.;
/// How dark everything outside the chosen part is, from 0 to 1.
pub const SHADE: f32 = 0.45;
/// A person writes a few words here, not a page.
const MOST_WORDS: usize = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Crop,
    Arrow,
    Circle,
    Box,
    Draw,
}

impl Tool {
    const ALL: [Self; 5] = [Self::Crop, Self::Arrow, Self::Circle, Self::Box, Self::Draw];

    fn label(self) -> &'static str {
        match self {
            Self::Crop => "Crop",
            Self::Arrow => "Arrow",
            Self::Circle => "Circle",
            Self::Box => "Rectangle",
            Self::Draw => "Draw",
        }
    }
}

/// What is drawn on the picture, in points from its corner.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Box(Rect),
    Circle(Rect),
    Arrow(Pos2, Pos2),
    Words(Pos2, String),
    Pen(Vec<Pos2>),
}

impl Mark {
    /// A closed stroke becomes the box or the ellipse it follows. One that
    /// runs nearly straight is an arrow, with the head where it ended.
    fn of(points: Vec<Pos2>) -> Self {
        let around = Rect::from_points(&points);
        let (first, last) = (points[0], points[points.len() - 1]);
        let (size, span) = (around.size(), first.distance(last));
        let diagonal = size.length();
        let length: f32 = points.windows(2).map(|two| two[0].distance(two[1])).sum();
        if size.x >= 12. && size.y >= 12. && span < diagonal * 0.35 && length > diagonal * 1.5 {
            let near = |corner: Pos2| {
                points.iter().any(|point| {
                    (point.x - corner.x).abs() < size.x * 0.12
                        && (point.y - corner.y).abs() < size.y * 0.12
                })
            };
            let corners = [
                around.left_top(),
                around.right_top(),
                around.left_bottom(),
                around.right_bottom(),
            ];
            let visited = corners.into_iter().filter(|corner| near(*corner)).count();
            return if visited >= 3 {
                Self::Box(around)
            } else {
                Self::Circle(around)
            };
        }
        // How far the stroke strays from the line between its ends.
        let way = last - first;
        let stray = points.iter().map(|point| {
            let to = first - *point;
            (way.x * to.y - to.x * way.y).abs() / span.max(1.)
        });
        if span >= 24. && stray.fold(0., f32::max) <= (span * 0.12).max(8.) {
            Self::Arrow(first, last)
        } else {
            Self::Pen(points)
        }
    }

    fn paint(&self, painter: &Painter, corner: Pos2) {
        let place = corner.to_vec2();
        if let Self::Words(at, text) = self {
            words(painter, *at + place, text);
            return;
        }
        // A thin dark edge keeps the red readable on red.
        let edge = Color32::from_black_alpha(90);
        for (width, color) in [(LINE + 1.6, edge), (LINE, INK)] {
            let stroke = Stroke::new(width, color);
            let line = |points: Vec<Pos2>| {
                // Round ends, as a pen makes them.
                for end in [points.first(), points.last()].into_iter().flatten() {
                    painter.circle_filled(*end, width / 2., color);
                }
                painter.add(Shape::line(points, stroke));
            };
            match self {
                Self::Box(rect) => {
                    let rect = rect.translate(place);
                    painter.rect_stroke(rect, ROUND, stroke, StrokeKind::Middle);
                }
                Self::Circle(rect) => {
                    painter.add(EllipseShape::stroke(
                        rect.center() + place,
                        rect.size() / 2.,
                        stroke,
                    ));
                }
                Self::Arrow(from, to) => {
                    let (from, to) = (*from + place, *to + place);
                    let angle = (to - from).angle();
                    let [left, right] =
                        [-0.45, 0.45].map(|turn| to - 13. * egui::Vec2::angled(angle + turn));
                    line(vec![from, to]);
                    line(vec![left, to, right]);
                    painter.circle_filled(to, width / 2., color);
                }
                Self::Pen(points) => line(points.iter().map(|point| *point + place).collect()),
                Self::Words(..) => {}
            }
        }
    }
}

fn words(painter: &Painter, at: Pos2, text: &str) -> Rect {
    let font = semibold(WORDS);
    let edge = Color32::from_black_alpha(90);
    for (x, y) in [(-0.7, 0.), (0.7, 0.), (0., -0.7), (0., 0.7)] {
        painter.text(at + vec2(x, y), Align2::LEFT_TOP, text, font.clone(), edge);
    }
    painter.text(at, Align2::LEFT_TOP, text, font, INK)
}

struct Drag {
    tool: Tool,
    from: Pos2,
    /// Every place the pointer was at.
    points: Vec<Pos2>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowAction {
    Finish,
    Cancel,
}

/// The drawing of one picture.
#[derive(Default)]
pub struct ShowSurface {
    tool: Tool,
    area: Option<Rect>,
    marks: Vec<Mark>,
    /// The words that are being typed.
    typing: Option<(Pos2, String)>,
    drag: Option<Drag>,
}

impl ShowSurface {
    /// A picture that something was drawn on before.
    pub fn of(part: Option<Rect>, marks: Vec<Mark>) -> Self {
        Self {
            tool: if part.is_some() {
                Tool::Arrow
            } else {
                Tool::Crop
            },
            area: part,
            marks,
            ..Self::default()
        }
    }

    /// The part that was chosen, in points from the corner of the picture.
    /// None is all of it.
    pub fn part(&self) -> Option<Rect> {
        self.area
            .filter(|area| area.width() >= SMALLEST && area.height() >= SMALLEST)
    }

    /// Esc leaves the words that are being typed first, then the picture.
    pub fn leave_words(&mut self) -> bool {
        self.typing.take().is_some()
    }

    /// The controls over a picture that fills the space of `ui`. `keys`
    /// finish it too.
    pub fn show(&mut self, ui: &mut Ui, keys: &str) -> Option<ShowAction> {
        let place = ui.max_rect();
        let id = ui.id().with("show-surface");
        let surface = ui.interact(place, id, Sense::drag());
        surface.widget_info(|| {
            let label = "Draw on the screenshot while you speak";
            WidgetInfo::labeled(WidgetType::Image, true, label)
        });
        self.draw(ui, &surface);
        let mut action = self.type_words(ui, keys);
        let painter = ui.painter_at(place);
        if let Some(part) = self.part() {
            part_edge(&painter, part.translate(place.min.to_vec2()));
        }
        self.paint(&painter, place.min);
        if let Some((at, text)) = &self.typing {
            let end = words(&painter, *at + place.min.to_vec2(), text);
            caret(ui, &painter, pos2(end.right() + 1., end.top()));
        }
        action = self.controls(ui, place, keys).or(action);
        action
    }

    /// What was drawn, without the controls. The saved picture has it too.
    pub fn paint(&self, painter: &Painter, corner: Pos2) {
        for mark in &self.marks {
            mark.paint(painter, corner);
        }
        if let Some(stroke) = self.stroke() {
            stroke.paint(painter, corner);
        }
    }

    /// Nothing more is drawn. What is under way counts.
    pub fn finish(&mut self) {
        let stroke = self.stroke();
        self.drag = None;
        self.marks.extend(stroke);
        self.keep_words();
    }

    /// The mark as it would be if the pointer stopped here.
    fn stroke(&self) -> Option<Mark> {
        let drag = self.drag.as_ref()?;
        let to = *drag.points.last()?;
        let around = Rect::from_two_pos(drag.from, to);
        Some(match drag.tool {
            Tool::Crop => return None,
            Tool::Arrow => Mark::Arrow(drag.from, to),
            Tool::Circle => Mark::Circle(around),
            Tool::Box => Mark::Box(around),
            Tool::Draw => Mark::Pen(drag.points.clone()),
        })
    }

    fn keep_words(&mut self) {
        if let Some((at, text)) = self.typing.take()
            && !text.trim().is_empty()
        {
            self.marks.push(Mark::Words(at, text));
        }
    }

    fn draw(&mut self, ui: &Ui, surface: &Response) {
        let corner = surface.rect.min.to_vec2();
        if surface.hovered() || surface.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if !surface.is_pointer_button_down_on() && self.drag.is_none() {
            return;
        }
        // A quick stroke moves several times in one frame. Each place counts.
        let events = ui.input(|input| input.events.clone());
        for event in &events {
            match *event {
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    ..
                } => {
                    if pressed {
                        self.press(pos - corner);
                    } else {
                        self.release(pos - corner);
                    }
                }
                Event::PointerMoved(at) => self.move_to(at - corner),
                _ => {}
            }
        }
    }

    fn press(&mut self, at: Pos2) {
        if self.drag.is_some() {
            return;
        }
        self.keep_words();
        self.drag = Some(Drag {
            tool: self.tool,
            from: at,
            points: vec![at],
        });
        if self.tool == Tool::Crop {
            self.area = None;
        }
    }

    fn move_to(&mut self, at: Pos2) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        if drag.points.last() != Some(&at) {
            drag.points.push(at);
        }
        if drag.tool == Tool::Crop {
            self.area = Some(Rect::from_two_pos(drag.from, at));
        }
    }

    fn release(&mut self, at: Pos2) {
        self.move_to(at);
        let stroke = self.stroke();
        let Some(drag) = self.drag.take() else {
            return;
        };
        let click = drag
            .points
            .iter()
            .all(|point| point.distance(drag.from) < SMALLEST);
        match (drag.tool, stroke) {
            (Tool::Crop, _) => {
                self.area = self.part();
                if self.area.is_some() {
                    // The part is chosen. What comes next is showing it.
                    self.tool = Tool::Arrow;
                }
            }
            (Tool::Draw, _) if click => {
                let start = drag.from - vec2(0., 9.);
                self.typing = Some((start, String::new()));
            }
            (_, _) if click => {}
            (_, Some(Mark::Pen(points))) => self.marks.push(Mark::of(points)),
            (_, Some(mark)) => self.marks.push(mark),
            (_, None) => {}
        }
    }

    fn type_words(&mut self, ui: &Ui, keys: &str) -> Option<ShowAction> {
        // Tab reaches the buttons. Enter presses the one that has the focus.
        let on_button = ui.memory(|memory| memory.focused().is_some());
        let events = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                } if !on_button => return Some(ShowAction::Finish),
                // The F key alone finishes it too. It never types a letter.
                Event::Key {
                    key, pressed: true, ..
                } if key.name().len() > 1
                    && key.name().starts_with('F')
                    && keys.ends_with(key.name()) =>
                {
                    return Some(ShowAction::Finish);
                }
                Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    ..
                } => {
                    if !self.leave_words() {
                        return Some(ShowAction::Cancel);
                    }
                }
                Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    ..
                } => {
                    if let Some((_, text)) = &mut self.typing {
                        text.pop();
                    }
                }
                Event::Text(typed) => {
                    if let Some((_, text)) = &mut self.typing
                        && text.chars().count() < MOST_WORDS
                    {
                        text.push_str(&typed);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn controls(&mut self, ui: &mut Ui, place: Rect, keys: &str) -> Option<ShowAction> {
        let colors = palette(ui.visuals());
        let (fill, ink) = theme::primary(ui.visuals(), true, false);
        let bright = theme::primary(ui.visuals(), true, true).0;
        let mut buttons: Vec<(Button, &str, &str)> = Vec::new();
        for tool in Tool::ALL {
            buttons.push((Button::Tool(tool), tool.label(), ""));
        }
        buttons.push((Button::Finish, "Finish", keys));
        buttons.push((Button::Cancel, "Cancel", ""));
        let words: Vec<_> = buttons
            .iter()
            .map(|(button, label, keys)| {
                let ink = if *button == Button::Finish {
                    ink
                } else {
                    colors.ink
                };
                let mut job = LayoutJob::default();
                job.append(label, 0., TextFormat::simple(semibold(12.), ink));
                if !keys.is_empty() {
                    let faint = ink.gamma_multiply(0.7);
                    job.append(keys, 4., TextFormat::simple(semibold(12.), faint));
                }
                let galley = ui.painter().layout_job(job);
                let width = (galley.size().x + 20.).round();
                (galley, width)
            })
            .collect();
        let hint = ui.painter().layout_no_wrap(
            "Speak while you draw.".into(),
            FontId::proportional(12.),
            colors.muted,
        );
        let (gap, between, high) = (3., 12., 30.);
        let hint_width = 5. + 14. + 5. + hint.size().x.round() + 5.;
        let room = place.width() - 24. - 12.;
        // Rows of buttons. The hint stands beside the last one, or below it.
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut used = 0.;
        for (at, (_, width)) in words.iter().enumerate() {
            let row = rows.last_mut().expect("there is a row");
            if !row.is_empty() && used + gap + width > room {
                rows.push(vec![at]);
                used = *width;
            } else {
                used += if row.is_empty() { *width } else { gap + width };
                row.push(at);
            }
        }
        let width_of = |row: &[usize]| {
            let buttons: f32 = row.iter().map(|at| words[*at].1).sum();
            buttons + gap * row.len().saturating_sub(1) as f32
        };
        let widest = rows.iter().map(|row| width_of(row)).fold(0., f32::max);
        let beside = rows.len() == 1 && widest + between + hint_width <= room;
        let inner = if beside {
            vec2(widest + between + hint_width, high)
        } else {
            let lines = rows.len() as f32;
            let tall = lines * high + (lines - 1.) * gap + 4. + 21.;
            vec2(widest.max(hint_width), tall)
        };
        let size = inner + egui::Vec2::splat(12.);
        let foot = place.center_bottom() - vec2(0., 18.);
        let bar = Rect::from_min_size(
            pos2((foot.x - size.x / 2.).round(), (foot.y - size.y).round()),
            size,
        );
        // Drawing never starts under the controls.
        let held = ui.interact(bar, ui.id().with("show-controls"), Sense::click_and_drag());
        if held.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }
        let shadow = Shadow {
            y: 3.,
            blur: 16.,
            spread: 0.,
        };
        let painter = ui.painter();
        painter.add(shadow.under(bar, 10., Color32::from_black_alpha(140)));
        let edge = Stroke::new(1_f32, colors.line);
        painter.rect(bar, 10, colors.surface, edge, StrokeKind::Inside);
        let start = bar.min + vec2(6., 6.);
        let mut action = None;
        for (line, row) in rows.iter().enumerate() {
            let across = if beside { widest } else { inner.x };
            let mut x = start.x + ((across - width_of(row)) / 2.).round();
            let y = start.y + line as f32 * (high + gap);
            for at in row {
                let (button, label, _) = buttons[*at];
                let (galley, width) = &words[*at];
                let rect = Rect::from_min_size(pos2(x, y), vec2(*width, high));
                x += width + gap;
                let on = button == Button::Tool(self.tool);
                let press = ui.interact(rect, Id::new(("show", label)), Sense::click());
                press.widget_info(|| match button {
                    Button::Tool(_) => WidgetInfo::selected(WidgetType::Button, true, on, label),
                    _ => WidgetInfo::labeled(WidgetType::Button, true, label),
                });
                let over = press.hovered();
                let (fill, edge) = match button {
                    Button::Tool(_) if on => (colors.surface.lerp_to_gamma(INK, 0.14), INK),
                    Button::Tool(_) => (colors.surface, Color32::TRANSPARENT),
                    Button::Finish if over => (bright, bright),
                    Button::Finish => (fill, fill),
                    Button::Cancel if over => (colors.surface, colors.muted),
                    Button::Cancel => (colors.surface, colors.line),
                };
                let painter = ui.painter();
                painter.rect(rect, 8, fill, Stroke::new(1_f32, edge), StrokeKind::Inside);
                if press.has_focus() {
                    let focus = Stroke::new(2_f32, colors.accent);
                    painter.rect_stroke(rect.expand(3.), 10, focus, StrokeKind::Middle);
                }
                let corner = rect.center() - galley.size() / 2.;
                painter.galley(corner, galley.clone(), colors.ink);
                if press.clicked() {
                    match button {
                        Button::Tool(tool) => {
                            self.keep_words();
                            self.tool = tool;
                            press.surrender_focus();
                        }
                        Button::Finish => action = Some(ShowAction::Finish),
                        Button::Cancel => action = Some(ShowAction::Cancel),
                    }
                }
            }
        }
        let corner = if beside {
            pos2(start.x + widest + between, start.y + (high - 21.) / 2.)
        } else {
            let below = start.y + rows.len() as f32 * (high + gap) - gap + 4.;
            pos2(start.x + (inner.x - hint_width) / 2., below)
        };
        let icon = Rect::from_min_size(corner + vec2(5., 3.5), vec2(14., 14.));
        let painter = ui.painter();
        Glyph::Mic.paint(painter, icon, colors.muted);
        let line = pos2(icon.right() + 5., corner.y + (21. - hint.size().y) / 2.);
        painter.galley(line, hint, colors.muted);
        action
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Tool(Tool),
    Finish,
    Cancel,
}

fn part_edge(painter: &Painter, part: Rect) {
    let mut around = Vec::new();
    let round = PART_ROUND.min(part.width() / 2.).min(part.height() / 2.);
    rounded_rectangle(
        &mut around,
        part,
        egui::CornerRadius::same(round as u8).into(),
    );
    if let Some(first) = around.first().copied() {
        around.push(first);
    }
    painter.extend(Shape::dashed_line(
        &around,
        Stroke::new(1.5_f32, INK),
        4.5,
        4.5,
    ));
}

/// Blinks once a second, in one step.
fn caret(ui: &Ui, painter: &Painter, at: Pos2) {
    let time = ui.input(|input| input.time);
    if time.fract() < 0.5 {
        let line = Rect::from_min_size(at, vec2(1.5, WORDS * 1.05));
        painter.rect_filled(line, 0, INK);
    }
    let rest = 0.5 - time.fract() % 0.5;
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(rest.max(0.01)));
}

/// Darkens what lies around the chosen part, where nothing else does it.
pub fn shade(painter: &Painter, place: Rect, part: Rect) {
    let dark = Color32::from_black_alpha((SHADE * 255.) as u8);
    // One band above, one below and one at each side. The corners of the
    // part stay light: the dashed line covers them.
    for band in [
        Rect::from_min_max(place.min, pos2(place.right(), part.top())),
        Rect::from_min_max(pos2(place.left(), part.bottom()), place.max),
        Rect::from_min_max(pos2(place.left(), part.top()), part.left_bottom()),
        Rect::from_min_max(part.right_top(), pos2(place.right(), part.bottom())),
    ] {
        if band.is_positive() {
            painter.rect_filled(band, 0, dark);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Modifiers, RawInput};

    struct Stage {
        ctx: Context,
        surface: ShowSurface,
        time: f64,
    }

    impl Stage {
        fn new() -> Self {
            let ctx = Context::default();
            theme::apply_desktop_style(&ctx);
            ctx.enable_accesskit();
            let mut stage = Self {
                ctx,
                surface: ShowSurface::default(),
                time: 0.,
            };
            stage.frame(Vec::new());
            stage
        }

        fn frame(&mut self, events: Vec<Event>) -> (Option<ShowAction>, egui::FullOutput) {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1_000., 700.))),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let mut action = None;
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| action = self.surface.show(ui, "F8"));
            });
            (action, output)
        }

        fn press(&mut self, label: &str) -> Option<ShowAction> {
            let nodes = self.frame(Vec::new()).1;
            let nodes = nodes.platform_output.accesskit_update.unwrap().nodes;
            let (target, _) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("no {label}"));
            let request = egui::accesskit::ActionRequest {
                target: *target,
                action: egui::accesskit::Action::Click,
                data: None,
            };
            self.frame(vec![Event::AccessKitActionRequest(request)]).0
        }

        /// One stroke, all of it in as many frames as it has places.
        fn stroke(&mut self, points: &[(f32, f32)]) {
            let button = |at: (f32, f32), pressed| Event::PointerButton {
                pos: at.into(),
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(points[0].into())]);
            self.frame(vec![button(points[0], true)]);
            for at in points {
                self.frame(vec![Event::PointerMoved((*at).into())]);
            }
            self.frame(vec![button(points[points.len() - 1], false)]);
        }

        fn key(&mut self, key: Key) -> Option<ShowAction> {
            let event = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![event]).0
        }
    }

    #[test]
    fn a_part_is_chosen_first_and_then_arrows_point_at_it() {
        let mut stage = Stage::new();
        assert_eq!(stage.surface.part(), None);
        stage.stroke(&[(100., 100.), (103., 102.)]);
        assert_eq!(
            (stage.surface.part(), stage.surface.tool),
            (None, Tool::Crop)
        );
        stage.stroke(&[(400., 300.), (250., 200.), (100., 100.)]);
        let part = Rect::from_min_max(pos2(100., 100.), pos2(400., 300.));
        assert_eq!(stage.surface.part(), Some(part));
        assert_eq!(stage.surface.tool, Tool::Arrow);
        stage.stroke(&[(150., 150.), (200., 250.)]);
        let arrow = Mark::Arrow(pos2(150., 150.), pos2(200., 250.));
        assert_eq!(stage.surface.marks, [arrow]);
        // A click with a shape draws nothing.
        stage.stroke(&[(150., 150.), (151., 150.)]);
        assert_eq!(stage.surface.marks.len(), 1);
        assert_eq!(stage.press("Circle"), None);
        stage.stroke(&[(150., 150.), (190., 200.)]);
        assert!(matches!(stage.surface.marks[1], Mark::Circle(_)));
        assert_eq!(stage.press("Finish"), Some(ShowAction::Finish));
        assert_eq!(stage.press("Cancel"), Some(ShowAction::Cancel));
    }

    #[test]
    fn a_free_stroke_becomes_what_it_looks_like() {
        let ring = |turns: usize| {
            (0..=turns).map(move |step| {
                let (sin, cos) = (step as f32 / turns as f32 * std::f32::consts::TAU).sin_cos();
                pos2(200. + 60. * cos, 200. + 40. * sin)
            })
        };
        assert!(matches!(Mark::of(ring(24).collect()), Mark::Circle(_)));
        let corners = [(0., 0.), (80., 1.), (79., 60.), (1., 59.), (2., 3.)];
        let square: Vec<Pos2> = corners.into_iter().map(Pos2::from).collect();
        assert!(matches!(Mark::of(square), Mark::Box(_)));
        let nearly = vec![pos2(0., 0.), pos2(50., 5.), pos2(100., 2.)];
        assert_eq!(Mark::of(nearly), Mark::Arrow(pos2(0., 0.), pos2(100., 2.)));
        let wild = vec![pos2(0., 0.), pos2(50., 60.), pos2(100., 0.)];
        assert!(matches!(Mark::of(wild), Mark::Pen(_)));
    }

    #[test]
    fn words_are_typed_where_the_pen_clicked() {
        let mut stage = Stage::new();
        stage.press("Draw");
        stage.stroke(&[(300., 200.), (301., 200.)]);
        let text = |text: &str| Event::Text(text.into());
        stage.frame(vec![text("H"), text("i"), text("!")]);
        stage.key(Key::Backspace);
        assert_eq!(stage.surface.typing, Some((pos2(300., 191.), "Hi".into())));
        // Another stroke keeps them.
        stage.stroke(&[(10., 10.), (200., 12.)]);
        let kept = Mark::Words(pos2(300., 191.), "Hi".into());
        assert_eq!(stage.surface.marks[0], kept);
        assert!(matches!(stage.surface.marks[1], Mark::Arrow(..)));
        // Esc leaves the words first, then the picture. Enter is done.
        stage.stroke(&[(300., 400.), (301., 400.)]);
        stage.frame(vec![text("x")]);
        assert_eq!(stage.key(Key::Escape), None);
        assert_eq!(stage.surface.typing, None);
        assert_eq!(stage.key(Key::Escape), Some(ShowAction::Cancel));
        assert_eq!(stage.key(Key::Enter), Some(ShowAction::Finish));
        stage.stroke(&[(300., 400.), (301., 400.)]);
        stage.frame(vec![text("last")]);
        stage.surface.finish();
        assert_eq!(stage.surface.marks.len(), 3);
    }

    #[test]
    fn the_controls_fit_a_narrow_screen_and_never_start_a_stroke() {
        let mut stage = Stage::new();
        // The middle of the bar at the bottom.
        stage.stroke(&[(500., 660.), (300., 500.)]);
        assert_eq!((stage.surface.part(), stage.surface.marks.len()), (None, 0));
        let ctx = Context::default();
        theme::apply_desktop_style(&ctx);
        let mut surface = ShowSurface::default();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300., 500.))),
            ..RawInput::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| surface.show(ui, "Ctrl+Shift+F8"));
        });
        let mut seen = 0;
        for shape in &output.shapes {
            if let Shape::Text(text) = &shape.shape {
                let place = text.visual_bounding_rect();
                assert!(place.left() >= 0. && place.right() <= 300., "{place}");
                seen += 1;
            }
        }
        assert_eq!(seen, 8);
    }
}
