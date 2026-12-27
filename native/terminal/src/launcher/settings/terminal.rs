//! Tasks and terminals: how they sort and look, the terminals without an
//! agent, and the tasks of the earlier app.
use super::{Launcher, SettingsSection, show};
use crate::{
    devices::PairedSelection,
    file_dialog::{Choosing, FileDialog},
    launcher::{
        Page as Tab,
        agents::Sorting,
        asked::{self, Origin},
        previous,
    },
};
use eframe::egui::Context;
use std::path::PathBuf;
use togle_native_terminal::{
    pages::settings::{Block, Button, End, Field, Line, More, Page, Pick, Row, terminal_text},
    terminal_look::TerminalLook,
    theme,
    ui::Density,
    view::Look,
};
use togle_session::Action;

const DESK: Density = Density::Desktop;
/// The details with a folder and a program.
const PROGRAM: &str = "Start a terminal";

#[derive(Clone, Debug, PartialEq)]
enum Press {
    Sort(bool),
    /// Whether task shortcuts open the Chat.
    Chat(bool),
    /// Whether new sessions get the tools to work with others.
    Together(bool),
    Look(TerminalLook),
    /// The list of all sessions.
    Sessions,
    Open(u64),
    OpenPaired(PairedSelection),
    PickFolder,
    PickProgram,
    Shell,
    Run,
    Clear,
    Earlier(previous::Step),
}

#[derive(Default)]
pub(super) struct Terminal {
    /// Why the newest terminal did not open.
    problem: Option<String>,
    choosing: Choosing<Wants>,
}

/// What a dialog of this page asks for.
enum Wants {
    Folder,
    Program,
}

/// A terminal that someone can go back to.
struct Open {
    title: String,
    folder: String,
    press: Press,
}

fn tasks(
    sorting: Option<Sorting>,
    connected: bool,
    trouble: Option<&str>,
) -> Vec<Line<'static, Press>> {
    let Some(sorting) = sorting else {
        return Vec::new();
    };
    let on = sorting != Sorting::Off;
    let row = Row::new("Sort tasks by subject");
    let row = match sorting {
        Sorting::Paused => {
            row.trouble("Sorting is paused. Turn it off and back on to use this account.")
        }
        Sorting::Off if !connected => row.note("Connect an AI account to enable sorting."),
        _ => row.note("Group related items in your open tasks. Your AI account gets their names, the names of their folders and the start of your first questions. Tasks that you move stay where you put them."),
    };
    let set = (connected || on).then_some(Press::Sort(!on));
    let mut lines = vec![row.switch(on, set).into()];
    lines.extend(trouble.map(|reason| Line::Problem(reason.into())));
    lines
}

fn terminals(ctx: &Context, folder: &str) -> Block<'static, Press> {
    let block = Block::new("Terminal").lines(terminal_text::lines(ctx, DESK, folder, Press::Look));
    let unsaved = theme::terminals_unsaved(ctx);
    block
        .lines(unsaved.then(|| Line::Problem("Could not save the look of the terminals.".into())))
        .line(
            Row::new("Terminal groups")
                .note("Start a shell or agent from a pinned folder.")
                .button(Button::new(Look::Text, "Sessions", Press::Sessions)),
        )
}

/// `waits` says what the host does for the last press. The buttons rest
/// meanwhile.
fn standalone<'a>(
    open: Vec<Open>,
    problem: Option<&str>,
    waits: Option<&str>,
    folder: &'a mut String,
    program: &'a mut String,
    arguments: &'a mut String,
) -> Block<'a, Press> {
    let rows = open.into_iter().map(|terminal| {
        let label = format!("Open {} in {}", terminal.title, terminal.folder);
        Row::new(terminal.title)
            .note(terminal.folder)
            .button(Button::new(Look::Text, "Open", terminal.press).label(label))
            .into()
    });
    let place = PathBuf::from(folder.trim());
    let shell = Button::new(Look::Soft, "Open project shell", Press::Shell);
    let run = Button::new(Look::Soft, "Run in Terminal", Press::Run);
    let ready = place.is_absolute() && PathBuf::from(program.trim()).is_absolute();
    let filled = !program.is_empty() || !arguments.is_empty();
    let browse = |label: &str, press| Button::new(Look::Plain, "Browse", press).label(label);
    let mut lines = vec![
        Field::new("Project folder", folder).into(),
        Line::Buttons(vec![
            browse("Browse for a folder", Press::PickFolder),
            shell.when(place.is_absolute() && waits.is_none()),
        ]),
    ];
    if !place.is_absolute() {
        let words = "Choose a project folder or enter its full path.";
        lines.push(Line::Small(words.into()));
    }
    lines.push(Field::new("Other program", program).into());
    lines.push(
        Field::new("Arguments", arguments)
            .hint("Optional, one per line")
            .lines()
            .limit(8192)
            .into(),
    );
    let mut buttons = vec![
        browse("Browse for a program", Press::PickProgram),
        run.when(ready && waits.is_none()),
    ];
    if filled {
        let clear = Button::new(Look::Plain, "Clear", Press::Clear);
        buttons.push(clear.label("Clear program and arguments"));
    }
    lines.push(Line::Buttons(buttons));
    Block::new("Terminals without an agent")
        .lines(rows)
        .line(More::new(PROGRAM, lines))
        .lines(waits.map(|waits| Line::Small(waits.into())))
        .lines(problem.map(|problem| Line::Problem(problem.into())))
}

impl Launcher {
    /// Plain programs, sign-ins and diagnostic shells have no agent card.
    /// This is the way back to them.
    fn open_terminals(&self) -> Vec<Open> {
        let here = self.sessions.iter().filter(|row| {
            row.parent.is_none() && !row.ended && row.background_job.is_none() && !row.agent_item()
        });
        let here = here.map(|row| Open {
            title: match &row.label {
                Some(label) => label.clone(),
                None if row.sign_in => "Sign in".into(),
                None => "Terminal".into(),
            },
            folder: row.folder.display().to_string(),
            press: Press::Open(row.id),
        });
        let paired = self.paired.standalone_terminals().into_iter();
        let paired = paired.map(|row| Open {
            title: row.title,
            folder: format!("{} · {}", row.computer, row.folder),
            press: Press::OpenPaired(row.selection),
        });
        here.chain(paired).collect()
    }

    /// Takes what the host did about the earlier tasks.
    fn settle_earlier(&mut self, ctx: &Context) {
        if self.previous_tasks.settle(&self.client) {
            self.tasks.refresh(ctx, &mut self.client);
        }
    }

    pub(super) fn show_terminal_settings(&mut self, ctx: &Context) -> bool {
        self.settle_earlier(ctx);
        let open = self.open_terminals();
        let context = self.geni.sorting_connection();
        let connected = context.is_some_and(|id| !id.is_empty());
        let sorting = self.agents.sorting(context);
        let chat = self.shortcuts.open_chat();
        let words = ["Chat", "Terminal"].map(str::to_owned);
        let views = words
            .into_iter()
            .zip([Press::Chat(true), Press::Chat(false)]);
        let opens = Pick::new(
            "Open task shortcuts in",
            Some(usize::from(!chat)),
            views.collect(),
        );
        let unsaved = self.shortcuts.unsaved();
        let tasks = Block::new("Tasks")
            .lines(tasks(sorting, connected, self.agents.problem()))
            .line(
                Row::new("Open task shortcuts in")
                    .note("Chat under Tasks, or the terminal under Sessions.")
                    .end(End::Pick(opens)),
            )
            .lines(
                unsaved.then(|| Line::Problem("Could not save the task shortcut setting.".into())),
            );
        self.settings.together.read(&mut self.client);
        let here = self.here();
        let together = self.settings.together.block(&here, Press::Together);
        let mut page: Page<'_, Press> = vec![tasks.into()];
        page.extend(together.map(Into::into));
        page.extend([
            terminals(ctx, &self.folder).into(),
            standalone(
                open,
                self.settings.terminal.problem.as_deref(),
                self.asked.says(Origin::Terminals),
                &mut self.folder,
                &mut self.program,
                &mut self.arguments,
            )
            .into(),
            self.previous_tasks.block(Press::Earlier).into(),
        ]);
        let (pressed, close) = show(ctx, &mut self.settings.place, page);
        for press in pressed {
            self.take_terminal(ctx, press);
        }
        close
    }

    fn take_terminal(&mut self, ctx: &Context, press: Press) {
        ctx.request_repaint();
        match press {
            Press::Sort(on) => {
                let context = self.geni.sorting_connection();
                self.agents.sort_subjects(&mut self.client, context, on);
            }
            Press::Chat(chat) => self.shortcuts.set_open_chat(chat),
            Press::Together(on) => self.settings.together.turn(&mut self.client, on),
            Press::Look(look) => theme::change_terminals(ctx, look),
            Press::Sessions => {
                self.show_agents();
                self.page = Tab::Sessions;
            }
            Press::Open(id) => {
                let opened = self.enter(ctx, id);
                self.went(opened);
            }
            Press::OpenPaired(selection) => {
                self.paired.enter(ctx, &mut self.client, selection);
                if self.paired.in_use() {
                    self.suspend_local();
                    self.page = Tab::Agents;
                }
            }
            Press::PickFolder => {
                let choosing = &mut self.settings.terminal.choosing;
                choosing.open(ctx, FileDialog::folder(), Wants::Folder);
            }
            Press::PickProgram => {
                let choosing = &mut self.settings.terminal.choosing;
                choosing.open(ctx, FileDialog::file(), Wants::Program);
            }
            Press::Shell => {
                let start = Action::StartProjectShell {
                    folder: PathBuf::from(self.folder.trim()),
                    title: None,
                };
                self.settings.terminal.problem = None;
                self.request(ctx, Origin::Terminals, start);
            }
            Press::Run => {
                let action = Action::Start {
                    program: self.program.trim().into(),
                    args: self.arguments.lines().map(str::to_owned).collect(),
                    folder: self.folder.trim().into(),
                };
                let mut press = asked::Press::from(Origin::Terminals);
                press.program = Some((self.program.clone(), self.arguments.clone()));
                self.settings.terminal.problem = None;
                self.request(ctx, press, action);
            }
            Press::Clear => self.clear_program(),
            Press::Earlier(step) => {
                self.previous_tasks.act(&mut self.client, step);
                self.settle_earlier(ctx);
            }
        }
    }

    /// Takes what someone chose in a dialog of this page. Other pages use the
    /// folder too, so this doesn't wait until the page shows again.
    pub(in crate::launcher) fn take_chosen(&mut self) {
        if let Some((wants, path)) = self.settings.terminal.choosing.take_path() {
            let path = path.display().to_string();
            match wants {
                Wants::Folder => self.folder = path,
                Wants::Program => self.program = path,
            }
        }
    }

    /// A terminal opened, or the page says why not.
    fn went(&mut self, opened: anyhow::Result<()>) {
        self.settings.terminal.problem = opened.err().map(|error| error.to_string());
        if self.settings.terminal.problem.is_none() {
            self.error = None;
            self.page = Tab::Agents;
        }
    }

    /// The page says why no terminal opened. What someone entered stays.
    pub(in crate::launcher) fn no_terminal(&mut self, problem: String) {
        self.settings.terminal.problem = Some(problem);
    }

    pub(in crate::launcher) fn clear_program(&mut self) {
        self.program.clear();
        self.arguments.clear();
    }

    /// Shows the program that someone began to enter.
    pub(in crate::launcher) fn reveal_program(&mut self) {
        self.settings_jump = Some(SettingsSection::Terminals);
        self.settings.reveal = Some(PROGRAM);
    }
}
