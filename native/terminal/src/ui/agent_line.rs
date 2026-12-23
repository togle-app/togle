//! The rows of Settings → Agents and of the list to pick another agent from.
use super::{
    AgentMark, Density,
    glyph::Glyph,
    lines::Passage,
    page::{Compact, Face, SmallStyle},
    single_line,
};
use crate::theme::{palette, semibold};
use egui::{
    FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};

/// The side of the tile with the mark.
const TILE: f32 = 22.;
/// The space between the parts of a row.
const GAP: f32 = 10.;

/// One agent or account: its mark, its name, how it stands, and what someone
/// can do with it.
pub struct AgentLine<'a> {
    pub mark: AgentMark,
    pub name: &'a str,
    /// What the pencil beside the name does.
    pub rename: Option<&'a str>,
    pub state: &'a str,
    /// The words of each action and what a screen reader says.
    pub actions: &'a [(&'a str, String)],
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineAction {
    Rename,
    /// The place of the pressed action.
    Press(usize),
}

impl AgentLine<'_> {
    pub fn show(&self, ui: &mut Ui) -> Option<LineAction> {
        let small = FontId::proportional(12.);
        let words = |ui: &Ui, text: &str| {
            let ink = egui::Color32::PLACEHOLDER;
            Passage::new(ui, text, small.clone(), ink, 17., f32::INFINITY)
        };
        let state = (!self.state.is_empty()).then(|| words(ui, self.state));
        let actions: Vec<_> = self
            .actions
            .iter()
            .map(|(text, label)| (words(ui, text), label))
            .collect();
        let taken = state.iter().chain(actions.iter().map(|(words, _)| words));
        let taken: f32 = taken.map(|words| words.width() + GAP).sum();
        let pencil = if self.rename.is_some() { TILE } else { 0. };

        let width = ui.available_width();
        let start = TILE + 8.;
        // The name keeps a readable width, and the rest goes below it.
        let below = width - start - pencil - taken < 96. && taken > 0.;
        let height = 32. + if below { 21. } else { 0. };
        let (row, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let id = response.id;
        if !ui.is_rect_visible(row) {
            return None;
        }
        let colors = palette(ui.visuals());
        let middle = row.top() + 16.;
        let tile = Rect::from_center_size(pos2(row.left() + TILE / 2., middle), Vec2::splat(TILE));
        self.mark.paint_tile(ui, tile);
        let font = FontId::proportional(13.);
        let left = row.left() + start;
        let room = width - start - pencil - if below { 0. } else { taken };
        let galley = ui
            .painter()
            .layout_no_wrap(self.name.to_owned(), font.clone(), colors.ink);
        let named = galley.size().x.min(room);
        single_line(ui, pos2(left, middle), room, self.name, font, colors.ink);
        let label = ui.interact(
            Rect::from_min_size(pos2(left, middle - 9.), vec2(named.max(1.), 18.)),
            id.with("name"),
            Sense::hover(),
        );
        label.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), self.name));
        if galley.size().x > room {
            label.on_hover_text(self.name);
        }

        let mut pressed = None;
        if let Some(rename) = self.rename {
            let place = Rect::from_center_size(
                pos2(left + named + 3. + TILE / 2., middle),
                Vec2::splat(TILE),
            );
            let face = Face::compact(ui, "", Compact::Quiet)
                .glyph(Glyph::Pencil)
                .named(rename.to_owned());
            if face
                .place(ui, id.with("rename"), place, self.enabled)
                .clicked()
            {
                pressed = Some(LineAction::Rename);
            }
        }
        let line = if below { middle + 21. } else { middle };
        let mut x = if below {
            left
        } else {
            row.right() - taken + GAP
        };
        if let Some(state) = state {
            let place = pos2(x, line - state.height() / 2.);
            x += state.width() + GAP;
            state.tinted(colors.muted).show(ui, place, id.with("state"));
        }
        for (index, (words, label)) in actions.into_iter().enumerate() {
            let size = vec2(words.width(), 22.);
            let place = Rect::from_min_size(pos2(x, line - 11.), size);
            x += size.x + GAP;
            if quiet_action(ui, id.with(index), place, words, label, self.enabled).clicked() {
                pressed = Some(LineAction::Press(index));
            }
        }
        ui.painter().hline(
            row.x_range(),
            row.bottom() - 0.5,
            Stroke::new(1_f32, colors.line),
        );
        pressed
    }
}

/// Words with a quiet line below them that stand out under the pointer.
fn quiet_action(
    ui: &mut Ui,
    id: Id,
    place: Rect,
    words: Passage,
    label: &str,
    enabled: bool,
) -> Response {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
    if !enabled {
        ui.disable();
    }
    let response = ui.interact(place, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let colors = palette(ui.visuals());
    let over = ui.is_enabled() && (response.hovered() || response.has_focus());
    let (ink, line) = if over {
        (colors.ink, colors.ink)
    } else {
        (colors.muted, colors.line)
    };
    let below = place.center().y + words.height() / 2. - 1.;
    ui.painter()
        .hline(place.x_range(), below, Stroke::new(1_f32, line));
    let start = pos2(place.left(), place.center().y - words.height() / 2.);
    words.tinted(ink).paint(&ui, start);
    response
}

/// One agent to add: what it is and a button.
pub struct AgentChoice<'a> {
    pub mark: AgentMark,
    pub name: &'a str,
    pub description: &'a str,
    pub action: &'a str,
    /// What a pointer that rests on the button shows.
    pub hint: &'a str,
    pub enabled: bool,
}

impl AgentChoice<'_> {
    pub fn show(&self, ui: &mut Ui) -> bool {
        let face = Face::small(ui, Density::Desktop, self.action, SmallStyle::Plain)
            .named(format!("{} {}", self.action, self.name));
        let width = ui.available_width();
        let (row, response) = ui.allocate_exact_size(vec2(width, 48.), Sense::hover());
        let colors = palette(ui.visuals());
        let line = Stroke::new(1_f32, colors.line);
        ui.painter()
            .rect(row, 10, colors.bg, line, StrokeKind::Inside);
        let middle = row.center().y;
        let tile =
            Rect::from_center_size(pos2(row.left() + 9. + TILE / 2., middle), Vec2::splat(TILE));
        self.mark.paint_tile(ui, tile);
        let left = tile.right() + GAP;
        let corner = pos2(row.right() - 9. - face.size.x, middle - face.size.y / 2.);
        let button = Rect::from_min_size(corner, face.size);
        let room = button.left() - GAP - left;
        let (name, about) = if self.description.is_empty() {
            (middle, None)
        } else {
            (middle - 9., Some(middle + 9.))
        };
        single_line(
            ui,
            pos2(left, name),
            room,
            self.name,
            semibold(13.),
            colors.ink,
        );
        if let Some(about) = about {
            let font = FontId::proportional(12.);
            let at = pos2(left, about);
            single_line(ui, at, room, self.description, font, colors.muted);
        }
        let words = Rect::from_min_max(pos2(left, row.top()), pos2(left + room, row.bottom()));
        let label = ui.interact(words, response.id.with("words"), Sense::hover());
        label.widget_info(|| {
            let text = if self.description.is_empty() {
                self.name.to_owned()
            } else {
                format!("{}. {}", self.name, self.description)
            };
            WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), text)
        });
        let button = face.place(ui, response.id.with("add"), button, self.enabled);
        if self.hint.is_empty() {
            button.clicked()
        } else {
            button.on_hover_text(self.hint).clicked()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput};

    fn shown(width: f32, line: &AgentLine) -> f32 {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let mut height = 0.;
        let _ = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let row = ui.scope(|ui| {
                    ui.set_width(width);
                    assert_eq!(line.show(ui), None);
                });
                height = row.response.rect.height();
                assert_eq!(row.response.rect.width(), width);
            });
        });
        height
    }

    #[test]
    fn a_narrow_row_puts_its_actions_below_the_name() {
        let actions = [
            ("Sign in", "Sign in to Work".to_owned()),
            ("Remove", "Remove Work".to_owned()),
        ];
        let line = AgentLine {
            mark: AgentMark::of("term-goose", "goose"),
            name: "Claude Code · A company with a long name",
            rename: Some("Rename account"),
            state: "Sign-in detected",
            actions: &actions,
            enabled: true,
        };
        assert_eq!(shown(560., &line), 32.);
        assert_eq!(shown(250., &line), 53.);
    }
}
