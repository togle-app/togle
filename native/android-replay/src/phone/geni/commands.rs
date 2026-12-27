//! What a line with a slash does on the phone, and the dialogs that it opens.
//! Only the managing computer changes sign-ins, preferences and skills.
use super::{super::agents::Agents, Command, DeviceGeniScope, Page, Panel};
use eframe::egui::{
    Context, Id,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use togle_native_terminal::{
    lend,
    pages::geni::{CommandRow, Guide, GuideAction, Info, InfoAction, guide, info},
    ui::assistant::{Command as Typed, Known, Listed, Names, TaskList, commands},
};
use togle_session::{
    Service,
    geni_workspace::{Target, commands::service_setup},
};

/// What lies over the page.
pub(super) enum Dialog {
    /// The commands. `wrong` when someone sent an unknown one.
    Guide { query: String, wrong: bool },
    /// Only the computer that answers can do this.
    Managed,
    /// No agent reads GitHub.
    Github,
}

impl Panel {
    /// Does what a command asks for when this phone can. None leaves the words
    /// to the computer that answers.
    pub(super) fn typed(
        &mut self,
        scope: &DeviceGeniScope,
        words: &str,
    ) -> Option<Option<Command>> {
        let typed = Typed::of(words, |name| self.skills.has(name))?;
        let target = match typed {
            Typed::Clear => {
                self.wrote();
                self.clearing = Some(self.messages.seen());
                return Some(None);
            }
            Typed::Guide { wrong } => {
                self.wrote();
                self.skills.refresh();
                let query = String::new();
                self.dialog = Some(Dialog::Guide { query, wrong });
                return Some(None);
            }
            Typed::Remember(_) => Target::Preferences,
            Typed::Create(_) => Target::CreateSkill,
            Typed::Open(Target::Goal(goal)) => {
                self.wrote();
                return Some(Some(Command::PlanGoal(goal)));
            }
            Typed::Open(target) => target,
            Typed::Tasks(TaskList::All) => Target::Page(Page::Tasks),
            Typed::Tasks(TaskList::Suggested) => {
                self.wrote();
                return Some(Some(Command::Suggested));
            }
            Typed::NewTask(request) => {
                self.wrote();
                let words = words.to_owned();
                return Some(Some(Command::NewTask { request, words }));
            }
            Typed::Checks(source) if source.service == Service::Github => {
                self.wrote();
                return Some(Some(Command::Github));
            }
            Typed::Checks(source) if service_setup(words) == Some(source.service) => {
                Target::Service(source.service)
            }
            // The phone knows the sessions of every computer. A model could
            // promise checks that no sleeping computer runs.
            Typed::Answer(known @ (Known::Asleep | Known::Updates(_))) => {
                self.messages.known(words.to_owned(), known);
                self.wrote();
                return Some(None);
            }
            // The computer knows these answers and keeps these schedules.
            Typed::Answer(_) | Typed::Schedule(_) | Typed::Checks(_) => return None,
        };
        self.wrote();
        self.open_target(scope.clone(), target, words);
        if self.error.is_some() && self.draft.is_empty() {
            self.draft.text = words.to_owned();
        }
        Some(None)
    }

    /// No computer of this phone has an agent that reads GitHub.
    pub(in crate::phone) fn explain_github(&mut self) {
        self.dialog = Some(Dialog::Github);
    }

    /// The commands that work on this phone, and the shared skills after them.
    fn listed(&self, project: &str, host: &str) -> Vec<Listed> {
        let has = |name: &str| match name {
            "connect-profile" | "setup-vps" | "memory" | "remember" | "create" => false,
            "models" => self.server.models.available(),
            "skills" => self.skills.available(),
            "settings" => self.assistant.available(),
            _ => true,
        };
        let mut rows = commands(Names { project, host }, has);
        rows.extend(self.skills.listed());
        rows
    }

    /// Shows what lies over the page, and does what someone decides there.
    pub(super) fn dialogs(&mut self, ctx: &Context, agents: &Agents, desktop: &str, host: &str) {
        let closed = lend::open(
            self,
            |panel| &mut panel.dialog,
            |panel, dialog| panel.show_dialog(ctx, dialog, agents, (desktop, host)),
        );
        if closed.is_some() {
            ctx.request_repaint();
        }
    }

    /// Draws it, and says whether it stays open.
    fn show_dialog(
        &mut self,
        ctx: &Context,
        dialog: &mut Dialog,
        agents: &Agents,
        (desktop, host): (&str, &str),
    ) -> bool {
        match dialog {
            Dialog::Guide { query, wrong } => {
                // The examples name a project that this phone sees there.
                let report = agents.last_report(desktop);
                let mut folders = report.iter().flat_map(|report| &report.tasks);
                let folder = folders.find(|task| !task.folder.is_empty());
                let project = folder.map_or("Togle", |task| task.folder.as_str());
                let listed = self.listed(project, host);
                let rows: Vec<_> = listed
                    .iter()
                    .map(|row| CommandRow {
                        name: row.name.clone(),
                        title: row.title.clone(),
                    })
                    .collect();
                let page = Guide {
                    query,
                    wrong: *wrong,
                    rows: &rows,
                };
                match guide(ctx, true, page).actions.first() {
                    Some(GuideAction::Choose(at)) => {
                        self.take_command(ctx, &listed[*at]);
                        false
                    }
                    Some(GuideAction::Close) => false,
                    None => true,
                }
            }
            Dialog::Managed => shows(
                ctx,
                "Use the managing computer",
                format!(
                    "Manage sign-ins, saved preferences and skills on {host}. This phone can use the skills that {host} shares."
                ),
                None,
            ),
            Dialog::Github => shows(
                ctx,
                "GitHub checks",
                "GitHub review requests and failed checks need their own authorized connection. No agent reads GitHub here yet."
                    .to_owned(),
                Some("No GitHub setup or request was started."),
            ),
        }
    }

    /// Puts a command into the box. Its example is marked, so typing replaces
    /// it.
    fn take_command(&mut self, ctx: &Context, row: &Listed) {
        let name = format!("/{}", row.name);
        let editor = self.draft.editor();
        self.error = None;
        self.draft.text = match row.example.as_str() {
            "" => name.clone(),
            example => format!("{name} {example}"),
        };
        self.skills.edited(&self.draft.text);
        if !row.example.is_empty() {
            let (from, to) = (name.chars().count() + 1, self.draft.text.chars().count());
            let mut state = TextEditState::load(ctx, editor).unwrap_or_default();
            let marked = CCursorRange::two(CCursor::new(from), CCursor::new(to));
            state.cursor.set_char_range(Some(marked));
            state.store(ctx, editor);
        }
        focus(ctx, editor);
    }
}

fn focus(ctx: &Context, editor: Id) {
    ctx.memory_mut(|memory| memory.request_focus(editor));
}

/// A few words over the page. Returns whether they stay.
fn shows(ctx: &Context, title: &str, words: String, more: Option<&str>) -> bool {
    let page = Info {
        title,
        words,
        more: more.map(str::to_owned),
        press: None,
    };
    let seen = info(ctx, true, page);
    !seen.actions.contains(&InfoAction::Close)
}
