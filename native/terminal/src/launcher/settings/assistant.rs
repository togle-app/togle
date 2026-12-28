//! What a person sets about Geni on this computer: its name, the account it
//! answers with, whether it works here, what it remembers, the requests it
//! knows by a short name, and what other agents may do for it.
use super::{Launcher, show};
use crate::launcher::{
    asked::Origin,
    refresh::{Errand, Line as Wire, Watch},
};
use eframe::egui::Context;
use std::{io, time::Duration};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::settings::{
        Block, Button, End, Line, Page, Part, Pick, Row, Section,
        accounts::{Connections, Step},
        forget,
        naming::{self, Naming},
        skills::{self, Skills},
    },
    view::Look,
};
use togle_session::{
    Action, AgentProfile, GeniConnection, LocalSetup, Provider, Reply,
    geni_connections::Source,
    geni_manage::{Command, Control, WorkerAccess},
    memory::Command as Change,
    skills::SkillCommand,
};

mod memory;
use memory::Memory;

/// Another window or a phone can change it as well.
const AGAIN: Duration = Duration::from_secs(5);
const UNCLEAR: &str = "Togle did not confirm this change. Check it and try again.";
const UNOPENED: &str = "Togle could not open this skill. Try again.";
const UNREAD: &str = "Togle could not read this page. It tries again in a few seconds.";

#[derive(Clone, Debug, PartialEq)]
enum Press {
    Name(naming::Press),
    /// Geni answers with this account.
    Account(Source),
    Control(Command),
    Memory(memory::Press),
    Skill(skills::Press),
    Go(Section),
    /// Reads the AI connection again.
    Again,
}

/// A press that the host still works on.
struct Sent {
    errand: Errand,
    writes: bool,
    /// It has the words of the form.
    saves: bool,
    /// The number of the press. A suggestion opens only while it is the last
    /// one.
    press: u64,
}

#[derive(Default)]
pub(in crate::launcher) struct Assistant {
    /// The AI connection that the rest belongs to.
    context: Option<String>,
    generation: u64,
    name: Naming,
    memory: Memory,
    skills: Skills,
    wire: Wire,
    memory_reads: Watch,
    skill_reads: Watch,
    memory_sent: Option<Sent>,
    skill_sent: Option<Sent>,
    /// The host has other skills now, and the box of Geni lists them too.
    skills_changed: bool,
    presses: u64,
    /// When the page showed for the last time.
    pass: u64,
    problem: Option<String>,
    /// Why the last reads brought nothing. The next good one takes it away.
    memory_unread: Option<String>,
    skills_unread: Option<String>,
    /// Details that open with the next page.
    unfolds: Option<&'static str>,
}

impl Assistant {
    pub(in crate::launcher) fn edited(&self) -> bool {
        self.name.edited() || self.memory.edited() || self.skills.edited()
    }

    /// Opens the details with what Geni learned.
    pub(in crate::launcher) fn show_habits(&mut self) {
        self.unfolds = Some(memory::HABITS);
    }

    /// Opens the details with the words that nobody saved yet.
    pub(in crate::launcher) fn reveal_edit(&mut self) {
        if self.memory.edited() {
            self.unfolds = Some(memory::NEW);
        } else if self.skills.edited() {
            self.show_skills();
            self.unfolds = Some(skills::NEW);
        }
    }

    /// Starts the page at the skills.
    pub(in crate::launcher) fn show_skills(&mut self) {
        self.skills.reveal();
    }

    /// Reads what this computer remembers. Another account or another host
    /// starts from the beginning.
    fn refresh(&mut self, ctx: &Context, client: &mut Client, saved: &GeniConnection) {
        self.settle(client);
        // Someone was elsewhere, so nothing opens for a press from before.
        let pass = ctx.cumulative_pass_nr();
        if pass > self.pass + 1 {
            self.presses += 1;
        }
        self.pass = pass;
        let generation = client.generation();
        if self.context != saved.context || self.generation != generation {
            // Another account has another name.
            let same = self.context == saved.context;
            let sent = [&self.memory_sent, &self.skill_sent];
            let lost = sent.into_iter().flatten().any(|sent| sent.writes);
            let problem = self.problem.take().filter(|_| same);
            let name = std::mem::take(&mut self.name);
            let mut skills = std::mem::take(&mut self.skills);
            skills.disconnect(false);
            let mut memory = std::mem::take(&mut self.memory);
            memory.disconnect();
            *self = Self {
                context: saved.context.clone(),
                generation,
                name: if same { name } else { Naming::default() },
                skills,
                memory,
                skills_changed: self.skills_changed || lost,
                presses: self.presses + 1,
                pass,
                problem: problem.or(lost.then(|| UNCLEAR.into())),
                unfolds: self.unfolds,
                ..Self::default()
            };
        }
        if let Some(identity) = &saved.assistant {
            self.name.follow(identity);
        }
        ctx.request_repaint_after(AGAIN);
        if saved.memory {
            self.read_memory(client);
        }
        if client.supports_geni_skills() {
            self.read_skills(client);
        }
    }

    /// Follows what other windows and phones change. What the host says while
    /// it still works on a press is old by then.
    fn read_memory(&mut self, client: &mut Client) {
        let Some(context) = self.context.clone().filter(|_| self.memory_sent.is_none()) else {
            return;
        };
        let ask = || Action::GeniMemory {
            context,
            command: Change::Open,
        };
        self.memory_unread = match self.memory_reads.look(client, AGAIN, ask) {
            None => return,
            Some(Ok(Reply::GeniMemory(mut view))) => {
                // Nothing but a press on its habit opens a suggestion.
                view.suggestion = None;
                self.memory.receive(view, false);
                None
            }
            Some(Ok(Reply::Error(error))) => Some(error),
            Some(_) => Some(UNREAD.into()),
        };
    }

    fn read_skills(&mut self, client: &mut Client) {
        if self.skill_sent.is_some() {
            return;
        }
        let ask = || Action::GeniSkills {
            command: SkillCommand::List,
        };
        self.skills_unread = match self.skill_reads.look(client, AGAIN, ask) {
            None => return,
            Some(Ok(Reply::GeniSkills(answer))) => {
                self.skills.receive(answer, false);
                None
            }
            Some(Ok(Reply::Error(error))) => Some(error),
            Some(_) => Some(UNREAD.into()),
        };
    }

    fn send(&mut self, client: &mut Client, action: Action, writes: bool, saves: bool) -> Sent {
        Sent {
            errand: match writes {
                true => self.wire.ask(client, action),
                false => self.wire.look(client, action),
            },
            writes,
            saves,
            press: self.presses,
        }
    }

    fn remember(&mut self, client: &mut Client, command: Change) {
        let Some(context) = self.context.clone() else {
            return self.memory.failed();
        };
        let writes = !matches!(command, Change::Open | Change::ReviewSkill { .. });
        let saves = matches!(command, Change::Preference { .. });
        let action = Action::GeniMemory { context, command };
        self.memory_reads.known();
        self.memory_sent = Some(self.send(client, action, writes, saves));
        self.settle(client);
    }

    fn skill(&mut self, client: &mut Client, command: SkillCommand) {
        let writes = command.writes();
        let saves = matches!(command, SkillCommand::Save { .. });
        self.skill_reads.known();
        let action = Action::GeniSkills { command };
        self.skill_sent = Some(self.send(client, action, writes, saves));
        self.settle(client);
    }

    /// Takes the answers that are there. A change counts as well when the page
    /// is closed by now.
    fn settle(&mut self, client: &Client) {
        let memory = self.memory_sent.as_ref();
        if let Some(reply) = memory.and_then(|sent| sent.errand.take(client))
            && let Some(sent) = self.memory_sent.take()
        {
            self.remembered(reply, &sent);
        }
        let skill = self.skill_sent.as_ref();
        if let Some(reply) = skill.and_then(|sent| sent.errand.take(client))
            && let Some(sent) = self.skill_sent.take()
        {
            self.skilled(reply, &sent);
        }
    }

    fn remembered(&mut self, reply: io::Result<Reply>, sent: &Sent) {
        // A read from before the answer knows nothing of it.
        self.memory_reads.known();
        let counts = sent.press == self.presses;
        let problem = match reply {
            Ok(Reply::GeniMemory(mut view)) => {
                let skill = view.suggestion.take().filter(|_| !sent.writes && counts);
                self.memory.done(view);
                self.memory_unread = None;
                match skill.map(|skill| self.skills.review(skill)) {
                    Some(Ok(())) => self.unfolds = Some(skills::NEW),
                    Some(Err(words)) => self.problem = Some(words.into()),
                    None => {}
                }
                return;
            }
            Ok(Reply::Error(error)) => error,
            _ if sent.writes => UNCLEAR.into(),
            _ => UNOPENED.into(),
        };
        self.memory.failed();
        // Another device may have changed it, so the page reads it again.
        self.memory_reads.again();
        if sent.writes || counts {
            self.problem = Some(problem);
        }
    }

    fn skilled(&mut self, reply: io::Result<Reply>, sent: &Sent) {
        self.skill_reads.known();
        self.skills_changed |= sent.writes;
        self.problem = Some(match reply {
            Ok(Reply::GeniSkills(answer)) => {
                self.skills.receive(answer, sent.saves);
                self.skills_unread = None;
                return;
            }
            Ok(Reply::Error(error)) => error,
            _ if sent.writes => UNCLEAR.into(),
            _ => UNOPENED.into(),
        });
        self.skills.failed();
        self.skill_reads.again();
    }

    /// Sends what a press asks for.
    fn take(&mut self, client: &mut Client, press: Press) {
        match press {
            Press::Memory(press) => {
                if let Some(command) = self.memory.act(press) {
                    self.presses += 1;
                    self.remember(client, command);
                }
            }
            Press::Skill(press) => {
                self.presses += 1;
                if let Some(command) = self.skills.act(press) {
                    self.skill(client, command);
                }
            }
            _ => {}
        }
    }
}

/// What the page shows of the rest of the window.
struct Around<'a> {
    /// The AI accounts, or why nobody can choose one now.
    accounts: Result<&'a Connections, String>,
    /// The profiles that someone took off the launchers.
    hidden: &'a [AgentProfile],
    control: Option<&'a Control>,
    problem: Option<&'a str>,
    /// The accounts of the agents, such as "Work and Personal".
    spaces: String,
}

fn page<'a>(state: &'a mut Assistant, around: &Around<'_>) -> Page<'a, Press> {
    let mut page: Page<'a, Press> = Vec::new();
    let unread = state
        .memory_unread
        .as_ref()
        .or(state.skills_unread.as_ref());
    let problem = state.problem.as_ref().or(unread).cloned();
    let problem = problem.or_else(|| around.problem.map(str::to_owned));
    page.extend(problem.map(Part::Problem));
    let mut first = Block::default().lines(state.name.lines(true, Press::Name));
    first = first.line(normal(around));
    if let Some(control) = around.control {
        let on = |on: bool| Some(Press::Control(Command::Enable { on }));
        let suggest = |on: bool| Some(Press::Control(Command::Suggest { on }));
        let here = Row::new("Geni on this desktop");
        let here = match &control.unread {
            Some(why) => {
                let again = Press::Control(Command::Status);
                here.trouble(why.clone())
                    .button(Button::new(Look::Text, "Try again", again))
            }
            None => here.note("Also controls availability on linked phones."),
        };
        first = first.line(here.switch(control.enabled, on(!control.enabled)));
        let ideas = Row::new("AI suggestions").note("Show suggestions in normal conversations.");
        let offers = control.suggestions.on();
        first = first.line(ideas.switch(offers, suggest(!offers)));
    }
    first = first.lines(state.memory.lines());
    page.push(first.into());
    let live = around
        .accounts
        .as_ref()
        .ok()
        .map(|accounts| meeting(accounts));
    page.extend(live.map(Into::into));
    page.extend(state.skills.block(true, Press::Skill).map(Into::into));
    page.push(access(around).into());
    page
}

/// The account that answers in Geni's everyday chat.
fn normal<'a>(around: &Around<'_>) -> Line<'a, Press> {
    let accounts = match &around.accounts {
        Ok(accounts) => accounts,
        Err(words) => {
            let again = Button::new(Look::Text, "Try again", Press::Again);
            let row = Row::new("Normal Geni CLI").trouble(words.clone());
            return row.button(again).into();
        }
    };
    if accounts.view().is_none() && accounts.problem().is_none() {
        let words = "Reading the AI accounts…";
        return Row::new("Normal Geni CLI").note(words).into();
    }
    let rows = accounts.view().map_or(&[][..], |view| &view.rows);
    let hidden = |source: &Source| {
        let mut hidden = around.hidden.iter();
        matches!(source, Source::Profile(id)
            if hidden.any(|one| one.provider == Provider::Codex && one.id == *id))
    };
    let known = !rows.is_empty();
    let rows: Vec<_> = rows.iter().filter(|row| !hidden(&row.source)).collect();
    let options = rows.iter().map(|row| {
        let kind = row.service.map_or("Codex", |service| service.label());
        let words = format!("{kind} · {}", row.name);
        (words, Press::Account(row.source.clone()))
    });
    let options: Vec<_> = options.collect();
    let row = Row::new("Normal Geni CLI");
    if !known {
        let connect = Button::new(
            Look::Soft,
            "Connect an account",
            Press::Go(Section::Account),
        );
        return row.note("Geni needs an AI account.").button(connect).into();
    }
    let chosen = rows.iter().position(|row| row.default);
    let pick = Pick::new("Normal Geni CLI", chosen, options).hint("Unavailable");
    let row = row.note("Each profile keeps its own chat history on this computer.");
    row.end(End::Pick(pick)).into()
}

fn meeting<'a>(accounts: &Connections) -> Block<'a, Press> {
    let live = accounts.live();
    let words = live.map(|key| format!("OpenAI · {}", key.name));
    let words = words.unwrap_or_else(|| match accounts.view() {
        None if accounts.problem().is_none() => "Reading the AI accounts…".into(),
        _ => "No connection".into(),
    });
    let link = |words: &str, to| Button::new(Look::Text, words, Press::Go(to));
    let manage = link("Manage", Section::Account).label("Manage the live meeting AI");
    let voice = link("Voice & meetings", Section::Voice);
    Block::new("Live meeting")
        .line(Row::new("Live meeting AI").note(words).button(manage))
        .line(Row::new("Microphone, transcription & calls").button(voice))
}

fn access<'a>(around: &Around<'_>) -> Block<'a, Press> {
    let link = |words: &str, to| Button::new(Look::Text, words, Press::Go(to));
    let title = match around.spaces.as_str() {
        "" => "Accounts",
        names => names,
    };
    let tools = Row::new(title).note("Each account uses its own agent and tools.");
    let mut block = Block::new("Workspaces & access");
    block = block.line(tools.button(link("Connected tools", Section::Tools)));
    if let Some(control) = around.control {
        let choices = [
            ("Ask first", WorkerAccess::AskFirst),
            ("Read only", WorkerAccess::ReadOnly),
        ];
        let chosen = choices.iter().position(|(_, to)| *to == control.workers);
        let options = choices.map(|(words, access)| {
            let set = Press::Control(Command::Workers { access });
            (words.to_owned(), set)
        });
        let row = Row::new("Worker access");
        let row = row.note("Controls Geni assignments. Agents can still message each other.");
        block = block.line(row.pick(chosen, options.into()));
    }
    block.line(Row::new("Phone access").button(link("Devices", Section::Devices)))
}

impl Launcher {
    pub(super) fn show_assistant(&mut self, ctx: &Context) -> bool {
        let control = self.settings.control.read(&mut self.client).cloned();
        let saved = self.geni.reached(&mut self.client).cloned();
        self.settle_assistant();
        let state = &mut self.settings.assistant;
        if let Ok(saved) = &saved {
            state.refresh(ctx, &mut self.client, saved);
        }
        let accounts = self.geni.accounts(&mut self.client).map(|accounts| {
            accounts.settle(ctx);
            &*accounts
        });
        let around = Around {
            accounts,
            hidden: &self.setup.hidden,
            control: control.as_ref(),
            problem: self.settings.control.problem.as_deref(),
            spaces: spaces(&self.setup),
        };
        if let Some(details) = state.unfolds.take() {
            self.settings.place.unfold(details);
        }
        let mut page = page(state, &around);
        let says = self.asked.says(Origin::Geni);
        page.extend(says.map(|says| Part::About(says.into())));
        let (mut pressed, close) = show(ctx, &mut self.settings.place, page);
        // Enter also takes the focus out of a field.
        pressed.dedup();
        for press in pressed {
            self.settings.assistant.problem = None;
            self.take_assistant(ctx, press);
            self.settle_assistant();
            ctx.request_repaint();
        }
        close
    }

    /// Takes what the host answered to a press on the page of Geni. It counts
    /// as well when the page is closed by now.
    pub(in crate::launcher) fn settle_assistant(&mut self) {
        let state = &mut self.settings.assistant;
        state.settle(&self.client);
        if std::mem::take(&mut state.skills_changed) {
            self.geni.skills_changed();
        }
        match self.geni.renamed(&self.client) {
            Some(Ok(saved)) => state.name.settle(saved),
            Some(Err(problem)) => {
                state.name.failed();
                state.problem = Some(problem);
            }
            None => {}
        }
    }

    fn take_assistant(&mut self, ctx: &Context, press: Press) {
        let state = &mut self.settings.assistant;
        match press {
            Press::Name(press) => {
                let change = match state.name.act(press) {
                    Ok(Some(change)) => change,
                    Ok(None) => return,
                    Err(words) => return state.problem = Some(words.into()),
                };
                if let Err(error) = self.geni.rename(&mut self.client, change) {
                    state.name.failed();
                    state.problem = Some(error);
                }
            }
            Press::Account(source) => {
                let step = Step::Use(source);
                if let Some(wish) = self.geni.change_accounts(step, &mut self.client) {
                    let done = self.sign_in_for_geni(ctx, wish);
                    self.settings.assistant.problem = done.err().map(|error| error.to_string());
                }
            }
            Press::Control(command) => self.settings.control.change(&mut self.client, command),
            Press::Go(section) => self.settings.place.open(section),
            Press::Again => self.geni.connect_again(),
            press => {
                if let Press::Memory(press) = &press
                    && press.turns()
                {
                    forget(ctx, memory::FIELD);
                }
                state.take(&mut self.client, press);
            }
        }
    }
}

/// The accounts of the agents here, such as "Work and Personal".
fn spaces(setup: &LocalSetup) -> String {
    let mut names: Vec<&str> = Vec::new();
    for profile in setup.background_profiles() {
        if !names.contains(&profile.name.as_str()) {
            names.push(&profile.name);
        }
    }
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests;
