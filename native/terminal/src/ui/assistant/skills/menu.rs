//! The shortcuts above the composer. Choosing one opens its page or asks its
//! question at once. Words that were already typed are never replaced.
use super::*;
use crate::{
    theme::{palette, semibold},
    ui::{
        assistant::{AvailableCommands, sides},
        lines::Passage,
        single_line,
    },
};
use egui::{
    Area, Color32, FontId, Frame, Id, Key, LayerId, Margin, Modifiers, Order, Rect, ScrollArea,
    Sense, Shadow, Stroke, TopBottomPanel, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::geni_workspace::{
    Target,
    commands::{Page, service_setup},
};

/// What happens after a choice. The menu closes in every case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Opens a page. The words are the typed form of the same request.
    Open(Target, String),
    /// The draft holds the whole question.
    Ask,
    /// The draft may wait for more words.
    Close,
}

type Entry = (&'static str, &'static str, &'static str);

const DESKTOP_ROW: f32 = 48.;

const DESKTOP: &[Entry] = &[(
    "connect-profile",
    "Connect an isolated agent profile",
    "Keep a separate CLI sign-in for work",
)];

const SETUP: &[Entry] = &[
    (
        "setup-vps",
        "Set up a VPS",
        "Run agents and scheduled jobs while this computer is off",
    ),
    (
        "email-agent",
        "Email agent",
        "Find mail that needs a decision and draft private replies",
    ),
    (
        "slack-agent",
        "Slack agent",
        "Catch unanswered mentions and draft responses for review",
    ),
    (
        "jira-agent",
        "Jira agent",
        "Spot blocked tickets, approaching deadlines and missing owners",
    ),
    (
        "github-agent",
        "GitHub agent",
        "Prioritize review requests and flag failing checks",
    ),
    (
        "calendar",
        "Calendar agent",
        "Read upcoming meetings from a connected calendar",
    ),
];

const UPDATES: &[Entry] = &[(
    "updates",
    "Get updates",
    "Read progress without messaging agents",
)];

const GENERAL: &[Entry] = &[
    (
        "checks",
        "To-do checks",
        "Check hourly or daily and work through selected items",
    ),
    (
        "models",
        "Chat model",
        "Choose the model Geni uses for chat and planning",
    ),
    (
        "goal",
        "Set a goal",
        "Coordinate selected sessions around one outcome",
    ),
    ("inbox", "Inbox", "Read messages that need you"),
    (
        "activity",
        "Activity",
        "Check working agents and scheduled jobs",
    ),
    (
        "settings",
        "Assistant settings",
        "Change the name, preferences and saved chat",
    ),
    ("meetings", "Meetings", "Open your calendar"),
    (
        "model",
        "Current model",
        "Check the connected account and model",
    ),
    ("agents", "Agents", "Open your agent sessions"),
    ("tasks", "Tasks", "Open your tasks"),
    (
        "scheduled",
        "Scheduled jobs",
        "Review scheduled work and results",
    ),
    (
        "schedule-agent",
        "Schedule a job",
        "Run once or every weekday",
    ),
    ("help", "Help", "See what you can ask"),
];

const MANAGE: &[Entry] = &[
    (
        "memory",
        "What Geni remembers",
        "Review habits and personal preferences",
    ),
    (
        "remember",
        "Teach Geni",
        "Save a preference for future answers",
    ),
    ("skills", "My skills", "Review and edit saved skills"),
    ("create", "Create skill", "Save reusable instructions"),
];

/// A page that a shortcut opens without a question to the model.
fn page(command: &str) -> Option<Target> {
    Some(match command {
        "/goal" => Target::Goal(String::new()),
        "/updates" => Target::Updates(String::new()),
        "/checks" => Target::Checks(None),
        "/models" => Target::Models,
        "/settings" => Target::Settings,
        "/memory" | "/remember" => Target::Preferences,
        "/connect-profile" => Target::Profiles,
        "/setup-vps" => Target::ServerSetup,
        _ => {
            return Page::requested(command)
                .map(Target::Page)
                .or_else(|| service_setup(command).map(Target::Service));
        }
    })
}

/// A phone row shows at most 65 characters of a description.
fn short(text: &str) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(65) {
        None => text.into(),
        Some(_) => text.chars().take(64).chain(['…']).collect(),
    }
}

struct Row<'a> {
    key: &'a str,
    name: String,
    detail: &'a str,
    skill: Option<&'a SkillSummary>,
}

impl Row<'_> {
    fn label(&self) -> String {
        format!("/{}, {}", self.key, self.name)
    }
}

/// What the person picked, free of the list it came from.
struct Choice {
    key: String,
    skill: Option<(SkillRevision, bool)>,
}

impl From<&Row<'_>> for Choice {
    fn from(row: &Row<'_>) -> Self {
        Self {
            key: row.key.to_owned(),
            skill: row.skill.map(|s| (s.at.clone(), s.needs_input)),
        }
    }
}

/// The words before the first space, while they can still name a shortcut.
fn query(draft: &str) -> Option<String> {
    let text = draft.trim();
    let typed = text.starts_with('/') && !text.contains(char::is_whitespace);
    (typed || text.is_empty()).then(|| text.trim_start_matches('/').to_lowercase())
}

impl Skills {
    /// The draft is a shortcut that isn't complete yet.
    pub fn completes(draft: &str) -> bool {
        draft.trim_start().starts_with('/') && !draft.trim_start().contains(char::is_whitespace)
    }

    fn rows(
        &self,
        touch: bool,
        name: &str,
        commands: AvailableCommands,
        filter: &str,
    ) -> Vec<Row<'_>> {
        let mine = if self.available {
            self.catalog.as_slice()
        } else {
            &[]
        };
        let mut top: Vec<_> = mine
            .iter()
            .filter(|skill| matches!(skill.favorite_rank, Some(1..=3)))
            .collect();
        top.sort_by_key(|skill| skill.favorite_rank);
        top.truncate(3);
        let others = mine
            .iter()
            .filter(|skill| !top.iter().any(|first| first.at == skill.at));
        fn saved(skill: &SkillSummary) -> Row<'_> {
            Row {
                key: &skill.key,
                name: skill.name.clone(),
                detail: match (skill.summary.as_str(), skill.needs_input) {
                    ("", true) => "Saved skill. Add a detail after its name",
                    ("", false) => "Saved skill",
                    (summary, _) => summary,
                },
                skill: Some(skill),
            }
        }
        let fixed = |entries: &'static [Entry]| {
            entries.iter().map(|&(key, title, detail)| Row {
                key,
                name: title.replace(togle_session::assistant::DEFAULT_NAME, name),
                detail,
                skill: None,
            })
        };
        let mut rows: Vec<Row<'_>> = top.iter().map(|skill| saved(skill)).collect();
        rows.extend(fixed(UPDATES));
        if !touch {
            rows.extend(fixed(DESKTOP));
        }
        rows.extend(fixed(GENERAL));
        rows.extend(fixed(SETUP));
        rows.extend(others.map(saved));
        rows.extend(fixed(MANAGE));
        rows.retain(|row| {
            let available = row.skill.is_some()
                || match row.key {
                    "goal" | "updates" => commands.goals,
                    "models" => commands.models,
                    "checks" => commands.checks,
                    "memory" | "remember" => commands.memory,
                    "settings" => commands.settings,
                    "skills" | "create" => self.available,
                    _ => true,
                };
            available
                && (filter.is_empty()
                    || row.key.contains(filter)
                    || row.name.to_lowercase().contains(filter))
        });
        rows
    }

    fn choose(
        &mut self,
        ctx: &egui::Context,
        editor: Id,
        choice: Choice,
        draft: &mut String,
    ) -> Shortcut {
        let command = format!("/{}", choice.key);
        let typed = query(draft).is_none();
        if choice.skill.is_none() {
            let library = matches!(command.as_str(), "/skills" | "/create");
            let target = page(&command);
            if library || target.is_some() {
                if !typed {
                    draft.clear();
                }
                ctx.memory_mut(|memory| memory.surrender_focus(editor));
                match command.as_str() {
                    "/skills" => self.open(),
                    "/create" => self.create(),
                    _ => {}
                }
                return target.map_or(Shortcut::Close, |target| Shortcut::Open(target, command));
            }
        }
        let needs_words = matches!(choice.skill, Some((_, true)));
        self.selected = choice.skill.map(|(at, _)| (choice.key, at));
        if !typed && !needs_words {
            *draft = command;
            return Shortcut::Ask;
        }
        *draft = if typed {
            format!("{command} {}", draft.trim_start())
        } else {
            format!("{command} ")
        };
        ctx.memory_mut(|memory| memory.request_focus(editor));
        if let Some(mut state) = egui::TextEdit::load_state(ctx, editor) {
            let end = egui::text::CCursor::new(draft.chars().count());
            let range = egui::text::CCursorRange::one(end);
            state.cursor.set_char_range(Some(range));
            state.store(ctx, editor);
        }
        Shortcut::Close
    }

    /// Opens the editor with the name that matched nothing.
    fn create_named(&mut self, name: &str, draft: &mut String) -> Shortcut {
        self.create();
        if !name.is_empty() {
            self.page = Screen::Form(Box::new(Editor::review(SkillDraft {
                key: skill_key(name),
                name: name.to_owned(),
                ..Default::default()
            })));
        }
        draft.clear();
        Shortcut::Close
    }
}

pub struct Menu<'a> {
    pub density: Density,
    /// The editor that the menu completes.
    pub editor: Id,
    /// The assistant's own name.
    pub name: &'a str,
    pub commands: AvailableCommands,
}

impl Menu<'_> {
    fn touch(&self) -> bool {
        self.density == Density::Touch
    }

    /// Arrow keys move, Enter chooses and Escape closes. Runs before the
    /// composer, which would otherwise send the half-typed shortcut.
    pub fn keys(&self, ui: &Ui, skills: &mut Skills, draft: &mut String) -> Option<Shortcut> {
        if self.touch() || !ui.memory(|memory| memory.has_focus(self.editor)) {
            return None;
        }
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            return Some(Shortcut::Close);
        }
        let filter = query(draft).unwrap_or_default();
        let rows = skills.rows(false, self.name, self.commands, &filter);
        let last = rows.len().checked_sub(1)?;
        let mut active = skills.active.min(last);
        let mut moved = false;
        for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, last)] {
            if pressed(key) {
                active = (active + step) % (last + 1);
                moved = true;
            }
        }
        let choice = pressed(Key::Enter).then(|| Choice::from(&rows[active]));
        skills.active = active;
        skills.moved |= moved;
        choice.map(|choice| skills.choose(ui.ctx(), self.editor, choice, draft))
    }

    /// On desktop the list covers the conversation above `composer`. On a
    /// phone it takes its own space, so the keyboard cannot hide it.
    pub fn show(
        &self,
        ui: &mut Ui,
        skills: &mut Skills,
        draft: &mut String,
        composer: Rect,
    ) -> Option<Shortcut> {
        let touch = self.touch();
        let filter = query(draft);
        let rows = skills.rows(
            touch,
            self.name,
            self.commands,
            filter.as_deref().unwrap_or(""),
        );
        if touch {
            const TALLEST: f32 = 220.;
            let side = sides(ui, self.density)[1];
            let room = ui.available_width() - side * 2.;
            let mut height = 0.;
            for row in &rows {
                height += Self::touch_row(ui, row, room).0;
                if height > TALLEST {
                    break;
                }
            }
            let lowest = 54.;
            let limit = (ui.available_height() - 90.).clamp(lowest, TALLEST);
            let margin = Margin {
                left: side as i8,
                right: side as i8,
                top: 8,
                bottom: 6,
            };
            return TopBottomPanel::bottom(self.editor.with("menu"))
                .frame(Frame::NONE.inner_margin(margin))
                .show_separator_line(false)
                .exact_height(height.clamp(lowest, limit))
                .show_inside(ui, |ui| self.list(ui, skills, draft, filter.as_deref()))
                .inner;
        }
        let height = rows.len().max(1) as f32 * DESKTOP_ROW;
        let empty = rows.is_empty();
        let limit = (ui.ctx().content_rect().height() * 0.41).min(355.);
        let room = composer.top() - 7. - ui.clip_rect().top().max(ui.max_rect().top()) - 4.;
        let height = (height + 12.).min(limit).min(room).max(60.);
        let place = Rect::from_min_max(
            pos2(composer.left() - 1., composer.top() - 7. - height),
            pos2(composer.right() + 1., composer.top() - 7.),
        );
        // A press elsewhere closes the list, as leaving the composer does.
        let away = ui.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|at| !place.contains(at) && !composer.contains(at))
        });
        if away {
            return Some(Shortcut::Close);
        }
        let layer = LayerId::new(Order::Foreground, self.editor.with(("menu", empty)));
        if ui.layer_id().order == Order::Foreground {
            // The panel itself floats above the page in a narrow window.
            ui.ctx().set_sublayer(ui.layer_id(), layer);
        }
        let colors = palette(ui.visuals());
        Area::new(layer.id)
            .order(Order::Foreground)
            .fixed_pos(place.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(place.size());
                ui.painter().add(
                    Shadow {
                        offset: [0, 10],
                        blur: 26,
                        spread: 0,
                        color: Color32::from_black_alpha(40),
                    }
                    .as_shape(place, 12),
                );
                let line = Stroke::new(1_f32, colors.line);
                ui.painter()
                    .rect(place, 12, colors.surface, line, egui::StrokeKind::Inside);
                let inner = UiBuilder::new().max_rect(place.shrink(6.));
                ui.scope_builder(inner, |ui| self.list(ui, skills, draft, filter.as_deref()))
                    .inner
            })
            .inner
    }

    /// The height of a phone row and the words below its name. A long
    /// description takes another line.
    fn touch_row(ui: &Ui, row: &Row<'_>, width: f32) -> (f32, Passage) {
        let text = format!("/{}  ·  {}", row.key, short(row.detail));
        let muted = palette(ui.visuals()).muted;
        let small = FontId::proportional(12.);
        let detail = Passage::new(ui, text, small, muted, 17., width - 27.);
        ((9. + 20. + 3. + detail.height() + 9.).max(54.), detail)
    }

    fn list(
        &self,
        ui: &mut Ui,
        skills: &mut Skills,
        draft: &mut String,
        filter: Option<&str>,
    ) -> Option<Shortcut> {
        let touch = self.touch();
        let moved = std::mem::take(&mut skills.moved);
        let rows = skills.rows(touch, self.name, self.commands, filter.unwrap_or(""));
        let active = (!touch).then_some(skills.active.min(rows.len().saturating_sub(1)));
        let mut chosen = None;
        let mut create = false;
        ScrollArea::vertical()
            .id_salt(self.editor.with("shortcuts"))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for (index, row) in rows.iter().enumerate() {
                    let current = active == Some(index);
                    let response = ui.push_id(row.key, |ui| self.row(ui, row, current)).inner;
                    if current && moved {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        chosen = Some(Choice::from(row));
                    }
                }
                if rows.is_empty() {
                    create = self.nothing(ui, skills, draft);
                }
            });
        if create {
            let name = draft.trim().trim_start_matches('/').to_owned();
            return Some(skills.create_named(&name, draft));
        }
        let choice = chosen?;
        ui.ctx().request_repaint();
        Some(skills.choose(ui.ctx(), self.editor, choice, draft))
    }

    fn nothing(&self, ui: &mut Ui, skills: &Skills, draft: &str) -> bool {
        if skills.busy() {
            ui.weak("Checking skills…");
            return false;
        }
        if let Some(problem) = &skills.problem {
            ui.weak(problem);
            return false;
        }
        if !skills.available {
            ui.weak("No matching shortcut.");
            return false;
        }
        let row = Row {
            key: draft.trim().trim_start_matches('/'),
            name: "Create skill".into(),
            detail: "Save reusable instructions under this name",
            skill: None,
        };
        ui.push_id("create-skill", |ui| self.row(ui, &row, true))
            .inner
            .clicked()
    }

    fn row(&self, ui: &mut Ui, row: &Row<'_>, current: bool) -> egui::Response {
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let label = |response: &egui::Response, ui: &Ui| {
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), row.label())
            });
        };
        if self.touch() {
            let (height, detail) = Self::touch_row(ui, row, width);
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            label(&response, ui);
            if response.has_focus() || response.is_pointer_button_down_on() {
                ui.painter().rect_filled(rect, 7, colors.accent_soft);
            }
            let name = rect.min + vec2(0., 19.);
            single_line(ui, name, width - 27., &row.name, semibold(15.), colors.ink);
            detail.paint(ui, rect.min + vec2(0., 32.));
            let arrow = Rect::from_center_size(rect.right_center() - vec2(7.5, 0.), vec2(15., 15.));
            Icon::Right.paint(ui, arrow, colors.muted);
            return response;
        }
        let (rect, response) = ui.allocate_exact_size(vec2(width, DESKTOP_ROW), Sense::click());
        label(&response, ui);
        if current {
            ui.painter().rect_filled(rect, 7, colors.accent_soft);
        } else if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, 7, colors.raised);
        }
        let left = rect.left() + 8.;
        let room = width - 16.;
        let small = FontId::proportional(12.);
        let (first, second) = (
            rect.top() + DESKTOP_ROW * 0.32,
            rect.top() + DESKTOP_ROW * 0.69,
        );
        let key =
            ui.painter()
                .layout_no_wrap(format!("/{}", row.key), semibold(12.), colors.accent);
        let width = key.size().x.min(room);
        ui.painter()
            .galley(pos2(left, first - key.size().y / 2.), key, colors.accent);
        single_line(
            ui,
            pos2(left + width + 8., first),
            room - width - 8.,
            &row.name,
            FontId::proportional(12.),
            colors.ink,
        );
        single_line(
            ui,
            pos2(left, second),
            room,
            row.detail,
            small,
            colors.muted,
        );
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands() -> AvailableCommands {
        AvailableCommands {
            goals: true,
            models: true,
            settings: true,
            memory: true,
            checks: true,
        }
    }

    fn skill(index: usize, rank: Option<u8>, needs_input: bool) -> SkillSummary {
        SkillSummary {
            at: SkillRevision {
                id: format!("{index:032x}"),
                version: 4,
            },
            name: format!("Résumé {index}"),
            key: format!("launch-{index}"),
            needs_input,
            favorite_rank: rank,
            summary: String::new(),
        }
    }

    fn library() -> Skills {
        let mut skills = Skills::default();
        skills.configure(true);
        skills.catalog = [Some(3), None, Some(2), Some(1), Some(4)]
            .into_iter()
            .enumerate()
            .map(|(index, rank)| skill(index, rank, index == 1))
            .collect();
        skills
    }

    #[test]
    fn favorites_come_first_and_search_matches_names_and_parts_of_keys() {
        let skills = library();
        for touch in [true, false] {
            let rows = skills.rows(touch, "Nora", commands(), "");
            let keys: Vec<_> = rows.iter().map(|row| row.key).collect();
            assert_eq!(&keys[..4], &["launch-3", "launch-2", "launch-0", "updates"]);
            assert_eq!(keys.contains(&"connect-profile"), !touch);
            assert_eq!(rows.iter().filter(|row| row.skill.is_some()).count(), 5);
            assert_eq!(
                &keys[keys.len() - 6..],
                &[
                    "launch-1", "launch-4", "memory", "remember", "skills", "create"
                ]
            );
            assert!(
                rows.iter()
                    .any(|row| row.label() == "/remember, Teach Nora")
            );
            let first = |filter: &str| {
                let rows = skills.rows(touch, "Geni", commands(), filter);
                rows.first().map(|row| row.key)
            };
            assert_eq!(first("umé 3"), Some("launch-3"));
            assert_eq!(first("unch-1"), Some("launch-1"));
            let limited = AvailableCommands {
                goals: false,
                ..commands()
            };
            assert!(skills.rows(touch, "Geni", limited, "goal").is_empty());
        }
    }

    #[test]
    fn a_choice_opens_a_page_or_asks_and_never_replaces_typed_words() {
        let ctx = egui::Context::default();
        let editor = Id::new("editor");
        let mut skills = library();
        let mut choose = |key: &str, text: &str| {
            let rows = skills.rows(false, "Geni", commands(), "");
            let choice = Choice::from(rows.iter().find(|row| row.key == key).unwrap());
            let mut draft = text.to_owned();
            let next = skills.choose(&ctx, editor, choice, &mut draft);
            (next, draft)
        };
        let goal = Target::Goal(String::new());
        assert_eq!(
            choose("goal", "/go"),
            (Shortcut::Open(goal.clone(), "/goal".into()), String::new())
        );
        assert_eq!(
            choose("goal", "Half a thought"),
            (
                Shortcut::Open(goal, "/goal".into()),
                "Half a thought".into()
            )
        );
        assert_eq!(choose("activity", ""), (Shortcut::Ask, "/activity".into()));
        assert_eq!(
            choose("activity", "for the API"),
            (Shortcut::Close, "/activity for the API".into())
        );
        assert_eq!(choose("launch-3", "/"), (Shortcut::Ask, "/launch-3".into()));
        assert_eq!(
            choose("launch-1", "/lau"),
            (Shortcut::Close, "/launch-1 ".into())
        );
        for (key, target) in [
            ("inbox", Target::Page(Page::Inbox)),
            (
                "schedule-agent",
                Target::Page(Page::ScheduleTask(String::new())),
            ),
            (
                "email-agent",
                Target::Service(togle_session::Service::Email),
            ),
            ("setup-vps", Target::ServerSetup),
        ] {
            assert_eq!(choose(key, "").0, Shortcut::Open(target, format!("/{key}")));
        }
    }

    #[test]
    fn an_unknown_name_starts_a_new_skill() {
        let mut skills = library();
        let mut draft = "/Weekly-notes".to_owned();
        assert!(
            skills
                .rows(false, "Geni", commands(), "weekly-notes")
                .is_empty()
        );
        assert_eq!(
            skills.create_named("Weekly-notes", &mut draft),
            Shortcut::Close
        );
        assert!(draft.is_empty() && skills.shown());
    }

    #[cfg(feature = "window")]
    #[test]
    fn the_keyboard_moves_through_the_desktop_menu_before_the_composer() {
        let ctx = egui::Context::default();
        let editor = Id::new("editor");
        let mut skills = library();
        let mut draft = "/launch".to_owned();
        let mut press = |key: Key, draft: &mut String| {
            let event = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let mut result = None;
            let input = egui::RawInput {
                events: vec![event(true), event(false)],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.memory_mut(|memory| memory.request_focus(editor));
                    let menu = Menu {
                        density: Density::Desktop,
                        editor,
                        name: "Geni",
                        commands: commands(),
                    };
                    result = menu.keys(ui, &mut skills, draft);
                });
            });
            result
        };
        assert_eq!(press(Key::ArrowDown, &mut draft), None);
        assert_eq!(press(Key::ArrowDown, &mut draft), None);
        assert_eq!(press(Key::ArrowUp, &mut draft), None);
        assert_eq!(press(Key::Enter, &mut draft), Some(Shortcut::Ask));
        assert_eq!(draft, "/launch-2");
        assert_eq!(press(Key::Escape, &mut draft), Some(Shortcut::Close));
    }
}
