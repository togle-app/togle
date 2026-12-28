//! A field can offer choices while still accepting free text. Picking a row
//! and submitting the surrounding form are separate actions.
use crate::ui::{MenuItem, suggestion_menu};
use egui::{Context, Id, Key, Popup, Response, ScrollArea};

pub(super) struct Suggestions<K> {
    pub label: String,
    query: String,
    matches: Vec<(String, String, K)>,
    empty: Option<&'static str>,
    /// With completed or custom text only an explicit press opens the list.
    manual: bool,
}

impl<K> Suggestions<K> {
    /// Full-width fields have room for the message below the input. A popup
    /// with no action would cover the buttons directly under the field.
    pub(super) fn inline_message(&mut self) -> Option<&'static str> {
        if self.matches.is_empty() {
            self.empty.take()
        } else {
            None
        }
    }

    pub(super) fn has_menu(&self) -> bool {
        !self.matches.is_empty() || self.empty.is_some()
    }

    /// Search the name and the detail, so e.g. “phone” finds a named phone.
    pub fn new(
        label: &str,
        text: &str,
        mut choices: Vec<(String, String, K)>,
        empty: Option<&'static str>,
    ) -> Self {
        let query = text.trim().to_lowercase();
        let mut manual = query.is_empty();
        if !manual {
            if empty.is_some() {
                choices.retain(|(name, detail, _)| {
                    let words = format!("{name} {detail}").to_lowercase();
                    query.split_whitespace().all(|word| words.contains(word))
                });
            } else {
                let fits = |name: &str| {
                    let name = name.to_lowercase();
                    query.split_whitespace().all(|word| name.contains(word))
                };
                // The arrow still offers all nicknames when replacing a custom name.
                manual = !choices.iter().any(|(name, _, _)| fits(name))
                    || choices
                        .iter()
                        .any(|(name, _, _)| name.to_lowercase() == query);
                if !manual {
                    choices.retain(|(name, _, _)| fits(name));
                }
            }
        }
        Self {
            label: label.into(),
            query,
            matches: choices,
            empty,
            manual,
        }
    }
}

impl<K: Clone> Suggestions<K> {
    pub fn key(&self, ctx: &Context, id: Id) -> Option<K> {
        let popup = id.with("suggestions");
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) && !self.matches.is_empty() {
            // Let the menu handle the first arrow instead of the text cursor.
            ctx.memory_mut(|memory| memory.surrender_focus(id));
            Popup::open_id(ctx, popup);
        }
        if Popup::is_id_open(ctx, popup) && ctx.input(|i| i.key_pressed(Key::Enter)) {
            Popup::close_id(ctx, popup);
            return self.matches.first().map(|(_, _, press)| press.clone());
        }
        None
    }

    pub fn show(&self, id: Id, input: &Response, arrow: Option<&Response>) -> Option<K> {
        let ctx = &input.ctx;
        let popup = id.with("suggestions");
        let changed = ctx.data_mut(|data| {
            // A signed-in device can arrive after the user finished typing.
            let before = data.get_temp_mut_or_default::<(String, bool)>(id.with("query"));
            let available = !self.matches.is_empty();
            let changed = before.0 != self.query || (available && !before.1);
            before.0.clone_from(&self.query);
            before.1 = available;
            changed
        });
        if !self.has_menu() {
            Popup::close_id(ctx, popup);
            return None;
        }
        if arrow.is_some_and(Response::clicked) {
            Popup::toggle_id(ctx, popup);
            ctx.memory_mut(|memory| memory.request_focus(id));
        } else if changed && self.manual {
            // Leave the form buttons in sight for custom and completed names.
            Popup::close_id(ctx, popup);
        } else if input.clicked()
            || ctx.read_response(id).is_some_and(|r| r.clicked())
            || changed && ctx.memory(|memory| memory.has_focus(id))
        {
            Popup::open_id(ctx, popup);
        }
        let room = (ctx.content_rect().width() - 30.).max(1.);
        let width = (input.rect.width() - 14.).max(280.).min(room);
        let list = Popup::menu(input).id(popup).open_memory(None).gap(4.);
        suggestion_menu(list, input, width, |ui| {
            ui.set_min_width(width);
            if self.matches.is_empty()
                && let Some(message) = self.empty
            {
                ui.weak(message);
            }
            ScrollArea::vertical()
                .max_height(218.)
                .show(ui, |ui| {
                    for (name, detail, press) in &self.matches {
                        if MenuItem::new(name).detail(detail).show(ui, true) {
                            return Some(press.clone());
                        }
                    }
                    None
                })
                .inner
        })?
    }
}
