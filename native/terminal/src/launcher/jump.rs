//! Jump to: what this window knows, in one list, and where each of it leads.
use super::{
    Launcher, Page, SettingsSection,
    agents::Spot,
    computers::{self, Agent, Place},
};
use crate::{geni::Destination, meetings::UpcomingKey, services::LetterKey, tasks::TaskTarget};
use eframe::egui::Context;
use togle_native_terminal::{
    lend,
    pages::{
        frame::{Found, Jump, JumpAction, Tab, find, jump},
        tree::start::Kind,
    },
    ui::{SessionNames, Symbol},
    view,
};
use togle_session::{Service, Session};

#[derive(Clone, Debug, PartialEq)]
enum Goes {
    Geni,
    /// The review of a new goal.
    Plan,
    /// The Geni sessions in the panel of Ask Geni.
    Leads,
    /// Geni gets asked this.
    Ask(&'static str),
    Task,
    /// New session, with this kind chosen.
    New(Kind),
    Usage,
    Settings,
    Keys,
    Tab(Tab),
    Session(Place),
    OpenTask(TaskTarget),
    Letter(LetterKey),
    Meeting(UpcomingKey),
}

/// The open dialog. Its list changes only with the text, so nothing moves
/// under the hand of someone who chooses.
#[derive(Default)]
pub(super) struct Open {
    text: String,
    all: Vec<Found>,
    goes: Vec<Goes>,
    /// The ones that fit the text.
    fits: Vec<usize>,
    chosen: usize,
}

impl Open {
    fn search(&mut self, known: Vec<(Found, Goes)>) {
        (self.all, self.goes) = known.into_iter().unzip();
        self.fits = find(&self.all, &self.text);
        self.chosen = 0;
    }

    fn leads(&self, at: usize) -> Option<Goes> {
        self.goes.get(*self.fits.get(at)?).cloned()
    }
}

fn found(symbol: Symbol, name: impl Into<String>, detail: impl Into<String>) -> Found {
    Found {
        symbol,
        name: name.into(),
        detail: detail.into(),
    }
}

fn commands() -> impl Iterator<Item = (Found, Goes)> {
    let find_time = "Find an available time";
    let connect = "Connect my inbox and calendar";
    let commands = [
        (Symbol::GeniSpark, "Ask Geni", "Alt G", Goes::Geni),
        (Symbol::Branch, "Plan a goal", "Geni", Goes::Plan),
        (
            Symbol::GeniSpark,
            "New Geni session",
            "Coordinate agents",
            Goes::New(Kind::Geni),
        ),
        (
            Symbol::History,
            "Geni sessions",
            "Ask Geni → Sessions",
            Goes::Leads,
        ),
        (Symbol::Plus, "New task", "Tasks", Goes::Task),
        (
            Symbol::Terminal,
            "New terminal",
            "Shell",
            Goes::New(Kind::Terminal),
        ),
        (
            Symbol::Bot,
            "Start agent",
            "Sessions",
            Goes::New(Kind::Agent),
        ),
        (
            Symbol::Calendar2,
            "Find a meeting time",
            "Meetings",
            Goes::Ask(find_time),
        ),
        (
            Symbol::Plug,
            "Choose inbox and calendar agents",
            "MCP",
            Goes::Ask(connect),
        ),
        (Symbol::Usage, "Agent usage", "All devices", Goes::Usage),
        (Symbol::Settings, "Settings", "Preferences", Goes::Settings),
        (Symbol::Keyboard, "Keyboard shortcuts", "Guide", Goes::Keys),
    ];
    let commands = commands.into_iter();
    let commands = commands.map(|(symbol, name, detail, goes)| (found(symbol, name, detail), goes));
    let tabs = Tab::ALL.into_iter().map(|tab| {
        let name = format!("Open {}", tab.name());
        let keys = format!("Alt {}", tab.number());
        (found(tab.symbol(), name, keys), Goes::Tab(tab))
    });
    commands.chain(tabs)
}

/// A terminal that belongs to no agent.
fn shell(row: &Session) -> bool {
    row.parent.is_none()
        && !row.ended
        && !row.sign_in
        && row.background_job.is_none()
        && !row.agent_item()
}

impl Launcher {
    pub(super) fn open_jump(&mut self, ctx: &Context) {
        let mut open = Open::default();
        open.search(self.reachable());
        self.jump = Some(open);
        ctx.request_repaint();
    }

    pub(super) fn show_jump(&mut self, ctx: &Context) {
        lend::open(
            self,
            |window| &mut window.jump,
            |window, open| window.draw_jump(ctx, open),
        );
    }

    /// Returns whether it stays open.
    fn draw_jump(&mut self, ctx: &Context, open: &mut Open) -> bool {
        let before = open.text.clone();
        let fits: Vec<&Found> = open.fits.iter().map(|at| &open.all[*at]).collect();
        let shown = Jump {
            text: &mut open.text,
            found: &fits,
            chosen: open.chosen,
        };
        let seen = jump(ctx, view::narrow(ctx), shown);
        let typed = open.text != before;
        if typed {
            open.search(self.reachable());
            ctx.request_repaint();
        }
        for action in seen.actions {
            let at = match action {
                JumpAction::Close => return false,
                JumpAction::Choose(at) => {
                    if !typed {
                        open.chosen = at;
                    }
                    continue;
                }
                // Enter came together with the last letters, so it means what
                // they find.
                JumpAction::Open(_) | JumpAction::Ask if typed => 0,
                JumpAction::Open(at) => at,
                JumpAction::Ask => usize::MAX,
            };
            match open.leads(at) {
                Some(goes) => self.follow_jump(ctx, goes),
                None => self.geni.ask(open.text.clone()),
            }
            ctx.request_repaint();
            return false;
        }
        true
    }

    /// Everything that Jump to finds, with where it leads.
    fn reachable(&mut self) -> Vec<(Found, Goes)> {
        let clock = self.meetings.calendars().clock;
        let mut all: Vec<_> = commands().collect();
        let here = self.here();
        let leads = self.leads();
        // An agent that leads others goes by the name of its Geni session.
        let session = |agent: Agent, name: String, computer: &str| {
            let lead = leads.iter().find(|lead| lead.place == agent.place);
            let one = match lead {
                Some(lead) => {
                    let name = format!("{} · Geni · {}", lead.name, lead.maker);
                    found(Symbol::GeniSpark, name, computer)
                }
                None => found(Symbol::Terminal, name, computer),
            };
            (one, Goes::Session(agent.place))
        };
        let names = &self.agents.names;
        let own = self.sessions.iter().filter(|row| {
            let kept = row.agent_item() && !self.agents.is_archived(row.id);
            kept || shell(row)
        });
        all.extend(own.map(|row| {
            let agent = computers::local(row, names, &self.tasks);
            let name = if row.agent_item() {
                format!("{} · {}", agent.title, agent.maker)
            } else {
                format!("{} · Terminal", agent.title)
            };
            session(agent, name, &here)
        }));
        for computer in self.paired.computers() {
            let Some(report) = &computer.report else {
                continue;
            };
            let names = SessionNames::paired(report.sessions);
            let current = report.sessions.iter().filter(|row| !row.archived);
            all.extend(current.map(|row| {
                let device = &computer.host.device;
                let agent = computers::paired(device, row, &names);
                let name = if row.agent.trim().is_empty() {
                    format!("{} · Terminal", agent.title)
                } else {
                    format!("{} · {}", agent.title, agent.maker)
                };
                session(agent, name, &computer.host.name)
            }));
        }
        all.extend(self.tasks.named().into_iter().map(|task| {
            let computer = task.computer.unwrap_or_else(|| here.clone());
            let one = found(Symbol::Tasks, task.title, computer);
            (one, Goes::OpenTask(task.target))
        }));
        all.extend(self.inbox.every_letter().into_iter().map(|letter| {
            let symbol = match letter.service {
                Service::Slack => Symbol::Slack,
                Service::Jira => Symbol::Jira,
                _ => Symbol::Mail,
            };
            let place = letter.place;
            let place = place.unwrap_or_else(|| letter.service.label().to_owned());
            let who = letter.who.unwrap_or(letter.account);
            let one = found(symbol, letter.title, format!("{place} · {who}"));
            (one, Goes::Letter(letter.key))
        }));
        all.extend(self.around.meetings().iter().map(|(key, title, start)| {
            let day = clock.day(*start).format("%a, %b %-d").to_string();
            let one = found(Symbol::Calendar2, title, day);
            (one, Goes::Meeting(key.clone()))
        }));
        all
    }

    fn follow_jump(&mut self, ctx: &Context, goes: Goes) {
        match goes {
            Goes::Geni => self.geni.open = true,
            Goes::Plan => self.plan_goal(ctx, ""),
            Goes::Ask(words) => self.geni.ask(words.to_owned()),
            Goes::Task => self.tasks.new_task(),
            Goes::New(kind) => self.new_session(ctx, Spot::default(), kind),
            Goes::Leads => self.browse_leads(ctx),
            Goes::Usage => self.follow(ctx, Destination::Usage),
            Goes::Settings => self.show_preferences(ctx),
            Goes::Keys => {
                self.show_preferences(ctx);
                self.show_section(SettingsSection::Keys);
            }
            Goes::Tab(Tab::Sessions) if self.lists_sessions() => {}
            Goes::Tab(tab) => self.go(ctx, tab),
            Goes::Session(place) => {
                self.geni.reveal_destination(ctx);
                self.enter_place(ctx, place);
            }
            Goes::OpenTask(target) => self.go_to_task(ctx, target),
            Goes::Letter(key) => {
                self.turn_to(ctx, Page::Inbox);
                self.inbox.open_letter(&key);
            }
            Goes::Meeting(key) => {
                self.turn_to(ctx, Page::Meetings);
                self.preparation.open_upcoming(ctx, &mut self.client, &key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str) -> Open {
        let mut open = Open {
            text: text.to_owned(),
            ..Default::default()
        };
        open.search(commands().collect());
        open
    }

    #[test]
    fn a_text_leads_to_the_command_that_it_finds() {
        assert_eq!(open("").leads(0), Some(Goes::Geni));
        assert_eq!(open("plan").leads(0), Some(Goes::Plan));
        assert_eq!(open("task").leads(0), Some(Goes::Task));
        assert_eq!(open("open tasks").leads(0), Some(Goes::Tab(Tab::Tasks)));
        assert_eq!(open("alt 4").leads(0), Some(Goes::Tab(Tab::Inbox)));
        assert_eq!(open("shortcuts").leads(0), Some(Goes::Keys));
        assert_eq!(open("geni sessions").leads(0), Some(Goes::Leads));
        for (text, kind) in [
            ("new geni", Kind::Geni),
            ("new terminal", Kind::Terminal),
            ("start agent", Kind::Agent),
        ] {
            assert_eq!(open(text).leads(0), Some(Goes::New(kind)));
        }
        assert_eq!(open("zebra").leads(0), None);
        let mut known = open("open");
        known.chosen = 3;
        known.text = "settings".into();
        known.search(commands().collect());
        assert_eq!((known.chosen, known.fits.len()), (0, 1));
    }

    #[test]
    fn a_terminal_without_an_agent_is_found_as_long_as_it_runs() {
        let row = |more: serde_json::Value| -> Session {
            let mut row = serde_json::json!({"id": 1, "pid": 1, "folder": "/fixture"});
            let fields = more.as_object().unwrap().clone();
            row.as_object_mut().unwrap().extend(fields);
            serde_json::from_value(row).unwrap()
        };
        assert!(shell(&row(serde_json::json!({}))));
        assert!(!shell(&row(serde_json::json!({"ended": true}))));
        assert!(!shell(&row(serde_json::json!({"parent": 4}))));
        let agent = serde_json::json!({"cli": {"provider": "codex", "id": "a", "name": "A"}});
        assert!(!shell(&row(agent)));
    }
}
