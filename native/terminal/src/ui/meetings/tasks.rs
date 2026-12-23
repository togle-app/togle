//! The way from a meeting or a follow-up to a task: open the linked one, link another one, or make one.
use super::parts::{press, ring, shade};
use crate::{
    theme::palette,
    ui::{
        Density,
        lines::Passage,
        page::{Compact, Face},
        search_field, show_menu,
    },
};
use egui::{FontId, Id, Popup, PopupCloseBehavior, ScrollArea, TextEdit, Ui, vec2};

/// A task that is not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTask {
    pub id: u64,
    pub title: String,
}

/// What one meeting or one follow-up can do with tasks.
#[derive(Clone, Copy)]
pub struct TaskLink<'a> {
    /// The task it belongs to, and the key that its text names.
    pub linked: Option<(u64, Option<&'a str>)>,
    /// The words of the button that makes a task. A meeting has none.
    pub create: Option<&'a str>,
    pub tasks: &'a [OpenTask],
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskEvent {
    Open(u64),
    Link(u64),
    Create,
}

/// The key of a tracker, such as `KEY-12`, in the words of a task.
pub fn task_key(text: &str) -> Option<&str> {
    text.split(|letter: char| !(letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_')))
        .find(|word| {
            word.rsplit_once('-').is_some_and(|(name, number)| {
                name.starts_with(|letter: char| letter.is_ascii_uppercase())
                    && name.chars().all(|letter| {
                        letter.is_ascii_uppercase() || letter.is_ascii_digit() || letter == '_'
                    })
                    && !number.is_empty()
                    && number.chars().all(|letter| letter.is_ascii_digit())
            })
        })
}

const MOST: usize = 30;
const LINK: &str = "Link to task";

impl TaskLink<'_> {
    fn view(key: Option<&str>) -> String {
        key.map_or_else(
            || "View task".to_owned(),
            |key| format!("View task · {key}"),
        )
    }

    /// The width of its buttons with a gap before each, and the height of the highest one.
    pub(super) fn size(self, ui: &Ui, gap: f32) -> (f32, f32) {
        let words = match self.linked {
            Some((_, key)) => vec![Self::view(key)],
            None => self
                .create
                .into_iter()
                .chain((!self.tasks.is_empty()).then_some(LINK))
                .map(str::to_owned)
                .collect(),
        };
        words
            .iter()
            .fold((0., 0.), |(width, high): (f32, f32), words| {
                let size = Face::compact(ui, words, Compact::Option).size;
                (width + gap + size.x, high.max(size.y))
            })
    }

    /// Draws its buttons into the row of `ui`. `subject` is what a screen reader says it belongs to.
    pub fn show(self, ui: &mut Ui, id: Id, subject: &str) -> Option<TaskEvent> {
        if let Some((task, key)) = self.linked {
            let words = Self::view(key);
            let button = Face::compact(ui, &words, Compact::Option);
            let pressed = button.show(ui, true).clicked();
            return pressed.then_some(TaskEvent::Open(task));
        }
        let mut event = None;
        if let Some(words) = self.create {
            let button =
                Face::compact(ui, words, Compact::Option).named(format!("{words}: {subject}"));
            if button.show(ui, self.enabled).clicked() {
                event = Some(TaskEvent::Create);
            }
        }
        if self.tasks.is_empty() {
            return event;
        }
        let words = LINK;
        let button = Face::compact(ui, words, Compact::Option).named(format!("{words}: {subject}"));
        let button = button.show(ui, self.enabled);
        let popup = Popup::menu(&button)
            .gap(4.)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let chosen = show_menu(popup, &button, |ui| self.choose(ui, id, button.clicked()));
        event.or(chosen.flatten().map(TaskEvent::Link))
    }

    fn choose(self, ui: &mut Ui, id: Id, opened: bool) -> Option<u64> {
        ui.set_width(280.);
        let colors = palette(ui.visuals());
        let state = id.with("task-search");
        let mut text = if opened {
            String::new()
        } else {
            ui.data(|data| data.get_temp::<String>(state))
                .unwrap_or_default()
        };
        let editor = TextEdit::singleline(&mut text).id(state.with("field"));
        let field = search_field(ui, Density::Desktop, editor, "Search tasks");
        if opened {
            field.request_focus();
        }
        let query = text.trim().to_lowercase();
        ui.data_mut(|data| data.insert_temp(state, text));
        ui.add_space(6.);
        let rows: Vec<&OpenTask> = self
            .tasks
            .iter()
            .filter(|task| query.is_empty() || task.title.to_lowercase().contains(&query))
            .take(MOST)
            .collect();
        let font = FontId::proportional(13.);
        if rows.is_empty() {
            let words = "No open tasks match.";
            let words = Passage::new(ui, words, font, colors.muted, 18.2, ui.available_width());
            let size = vec2(ui.available_width(), words.height() + 14.);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
            words.show(ui, rect.min + vec2(8., 7.), response.id.with("words"));
            return None;
        }
        let mut chosen = None;
        ScrollArea::vertical()
            .id_salt("task-rows")
            .max_height(196.)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for task in rows {
                    let room = ui.available_width() - 16.;
                    let title = task.title.as_str();
                    let words =
                        Passage::clamped(ui, title, font.clone(), colors.ink, 18.2, room, 2);
                    let size = vec2(ui.available_width(), words.height() + 14.);
                    let (id, rect) = ui.allocate_space(size);
                    let row = press(ui, rect, id, title);
                    if row.hovered() || row.has_focus() {
                        ui.painter().rect_filled(rect, 6, shade(colors, 0.06));
                    }
                    ring(ui, rect, 6, &row);
                    words.paint(ui, rect.min + vec2(8., 7.));
                    if row.clicked() {
                        chosen = Some(task.id);
                    }
                }
            });
        if chosen.is_some() {
            ui.close();
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_tracker_key_of_a_task_is_its_name_on_the_button() {
        assert_eq!(
            task_key("Fix the menu (TSO-12), then KDS-3"),
            Some("TSO-12")
        );
        assert_eq!(task_key("A_1-20 first"), Some("A_1-20"));
        for text in ["Call at 10-30", "covid-19", "ABC-", "-12", "Plan B"] {
            assert_eq!(task_key(text), None, "{text}");
        }
    }
}
