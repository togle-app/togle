//! What this phone changes about Geni on a server. A server has no window, so
//! the settings on this phone are the place for its name, its chat model and
//! its skills. Every other computer changes them itself.
use super::{Command, DeviceGeniScope, Panel, Request};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_native_terminal::pages::settings::{
    chat_model::{self, Models},
    forget,
    naming::{self, Naming},
    skills::{self, Skills},
};
use togle_session::{
    assistant::{Identity, Rename},
    skills::{SkillCommand, SkillResult},
};

/// Another phone can change the skills as well.
const AGAIN: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq)]
pub(in crate::phone) enum Press {
    Name(naming::Press),
    Model(chat_model::Press),
    Skill(skills::Press),
}

enum Ask {
    Rename(Rename),
    Skill(SkillCommand),
}

impl Ask {
    fn writes(&self) -> bool {
        match self {
            Self::Rename(_) => true,
            Self::Skill(command) => command.writes(),
        }
    }
}

#[derive(Default)]
pub(in crate::phone) struct Server {
    pub name: Naming,
    pub models: Models,
    pub skills: Skills,
    /// Why the server did not do what someone pressed last.
    pub problem: Option<String>,
    asks: VecDeque<Ask>,
    /// The server got one of them and did not answer yet.
    waits: bool,
    /// That one changes something there.
    writes: bool,
    read: Option<Instant>,
}

impl Server {
    /// Words that the server does not have yet, or a change on its way.
    pub fn edited(&self) -> bool {
        self.busy() || self.name.edited() || self.skills.edited()
    }

    /// The server still has to do something.
    pub fn busy(&self) -> bool {
        self.writes || self.models.writing() || self.asks.iter().any(Ask::writes)
    }

    /// No request goes out by itself after the connection broke. What someone
    /// typed stays.
    pub fn interrupt(&mut self) {
        if self.busy() {
            let words =
                "The request was interrupted. Check what the server saved before you try again.";
            self.failed(words.into());
        }
        self.asks.clear();
        self.skills.failed();
        self.waits = false;
        self.models.interrupt();
        self.read = None;
    }

    /// Another account or computer answers from now on. A name that someone
    /// typed stays for the same computer.
    pub fn disconnect(&mut self, elsewhere: bool) {
        self.interrupt();
        let mut old = std::mem::take(self);
        old.skills.disconnect(elsewhere);
        self.skills = old.skills;
        if !elsewhere && old.name.edited() {
            self.name = old.name;
            self.problem = old.problem;
        }
    }

    pub fn act(&mut self, ctx: &eframe::egui::Context, press: Press) {
        self.problem = None;
        match press {
            Press::Name(press) => match self.name.act(press) {
                Ok(change) => self.asks.extend(change.map(Ask::Rename)),
                Err(words) => self.problem = Some(words.into()),
            },
            Press::Model(press) => {
                // The search starts empty in every list.
                if press == chat_model::Press::Open {
                    forget(ctx, chat_model::SEARCH);
                }
                self.models.act(press);
            }
            Press::Skill(press) => {
                let command = self.skills.act(press);
                self.asks.extend(command.map(Ask::Skill));
            }
        }
    }

    /// The page shows, so its list has to be the current one.
    pub fn follow(&mut self, ctx: &eframe::egui::Context, skills: bool) {
        self.models.settle(ctx);
        let old = self.read.is_none_or(|at| at.elapsed() >= AGAIN);
        if skills && old && !self.waits && self.asks.is_empty() {
            self.read = Some(Instant::now());
            self.asks.push_back(Ask::Skill(SkillCommand::List));
        }
    }

    fn take_request(&mut self, scope: &DeviceGeniScope) -> Option<Request> {
        if self.waits {
            return None;
        }
        let scope = scope.clone();
        if let Some(command) = self.models.take_request() {
            return Some(Request::Models { scope, command });
        }
        let ask = self.asks.pop_front()?;
        self.waits = true;
        self.writes = ask.writes();
        Some(match ask {
            Ask::Rename(change) => Request::RenameAssistant { scope, change },
            Ask::Skill(command) => Request::Skills { scope, command },
        })
    }

    fn answered(&mut self) {
        self.waits = false;
        self.writes = false;
    }

    pub fn renamed(&mut self, saved: Identity) {
        self.answered();
        self.name.settle(saved);
    }

    pub fn received(&mut self, command: &SkillCommand, answer: SkillResult) {
        self.answered();
        let saved = matches!(command, SkillCommand::Save { .. });
        self.skills.receive(answer, saved);
    }

    pub fn failed(&mut self, problem: String) {
        self.answered();
        self.asks.clear();
        self.name.failed();
        self.skills.failed();
        // The page shows what the server has now.
        self.read = None;
        self.problem = Some(problem);
    }
}

impl Panel {
    /// This phone reaches the server that someone chose, and can change it.
    pub(in crate::phone) fn reaches(&self) -> bool {
        self.open && self.current_scope().is_some()
    }

    pub(in crate::phone) fn has_skills(&self) -> bool {
        self.skills.available()
    }

    /// The settings draw the page from this and put it back.
    pub(in crate::phone) fn lend_server(&mut self) -> Server {
        std::mem::take(&mut self.server)
    }

    pub(in crate::phone) fn return_server(&mut self, server: Server) {
        self.server = server;
    }

    pub(in crate::phone) fn change_server(&mut self, ctx: &eframe::egui::Context, press: Press) {
        self.server.act(ctx, press);
    }

    /// A press during an access check waits. It is never lost.
    pub(super) fn server_request(&mut self, desktop: &str, working: bool) -> Option<Command> {
        let scope = self.current_scope().filter(|_| !working)?;
        let request = self.server.take_request(&scope)?;
        Some(Command::Request(desktop.to_owned(), request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{
        self, CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect,
        accesskit::Role,
    };
    use togle_native_terminal::pages::settings::{Block, show_parts};

    /// Draws the row with the name. Returns the middle of its field.
    fn draw(ctx: &Context, server: &mut Server, events: Vec<Event>) -> Pos2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(390., 760.))),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let row = Block::default().lines(server.name.lines(true, |press| press));
                show_parts(ui, "name", vec![row.into()]);
            });
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let mut nodes = update.nodes.iter().map(|(_, node)| node);
        let field = nodes.find(|node| node.role() == Role::TextInput);
        let area = field.and_then(|field| field.bounds()).expect("the field");
        let middle = [(area.x0 + area.x1) / 2., (area.y0 + area.y1) / 2.];
        egui::pos2(middle[0] as f32, middle[1] as f32)
    }

    fn typed() -> Server {
        let ctx = Context::default();
        ctx.enable_accesskit();
        togle_native_terminal::theme::apply(&ctx);
        let mut server = Server::default();
        server.name.follow(&Identity {
            name: "Geni".into(),
            at: "revision".into(),
        });
        draw(&ctx, &mut server, Vec::new());
        let at = draw(&ctx, &mut server, Vec::new());
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(
            &ctx,
            &mut server,
            vec![Event::PointerMoved(at), press(true)],
        );
        draw(&ctx, &mut server, vec![press(false)]);
        draw(&ctx, &mut server, vec![Event::Text("Mira".into())]);
        assert!(server.name.edited());
        server
    }

    #[test]
    fn a_typed_name_outlives_a_new_connection_to_the_same_server() {
        let mut server = typed();
        server.disconnect(false);
        assert!(server.name.edited());
        let mut server = typed();
        server.disconnect(true);
        assert!(!server.name.edited());
    }
}
