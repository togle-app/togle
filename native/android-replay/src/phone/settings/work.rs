//! What the agents of the computers used, and the computer that answers for
//! Ask Geni. The phone shows both, and a computer changes them.
use super::{
    super::geni::{Access, Server, ServerPress},
    Phone, Press,
};
use eframe::egui::Context;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use togle_native_terminal::{
    pages::settings::{
        Block, Button, Mark, Page, Part, Row,
        account_usage::{self, Source},
    },
    theme::Palette,
    ui::Symbol,
    view::Look,
};

impl Phone {
    pub(super) fn usage_page(&self, p: &'static Palette) -> Page<'static, Press> {
        let now = Instant::now();
        let computers = self.computers(now).into_iter();
        let keys: Vec<_> = computers
            .map(|computer| (computer.key(), computer.symbol(), computer.name))
            .collect();
        let sources = keys.iter().map(|(key, symbol, name)| Source {
            key: key.clone(),
            name: name.clone(),
            symbol: *symbol,
            reading: self.agents.usage_of(key, now),
        });
        let sources: Vec<_> = sources.collect();
        let only = self.prefs.usage_of.as_ref();
        let only = only.and_then(|own| sources.iter().position(|source| source.key == *own));
        let clock = SystemTime::now().duration_since(UNIX_EPOCH);
        account_usage::page(
            p,
            &sources,
            only,
            Err("Set the reserve on the computer."),
            None,
            clock.unwrap_or_default().as_secs(),
            &|press| match press {
                account_usage::Press::Only(at) => {
                    Press::UsageOf(at.map(|at| sources[at].key.clone()))
                }
                // Nobody can choose the reserve here.
                account_usage::Press::Again(_) | account_usage::Press::Reserve(_) => {
                    Press::Reconnect
                }
            },
        )
    }

    /// The computer that answers, and what a server lets this phone change.
    pub(super) fn geni_page<'s>(&self, ctx: &Context, server: &'s mut Server) -> Page<'s, Press> {
        let open = || Button::new(Look::Text, "Open", Press::Geni);
        let Some(geni) = self.geni.answering() else {
            let row = Row::new("Ask Geni").note("Choose the computer that answers there.");
            return vec![Block::default().line(row.button(open())).into()];
        };
        let computers = self.computers(Instant::now());
        let computer = computers.iter().find(|one| one.key() == geni.device);
        let name = computer.map_or("Your computer", |one| &one.name).to_owned();
        let symbol = computer.map_or(Symbol::Laptop, |one| one.symbol());
        let rights = self.agents.last_report(geni.device);
        let rights = rights.and_then(|report| report.access.as_ref());
        let refused = rights.is_some_and(|rights| rights.geni == Some(false));
        let silent = self.agents.is_silent(geni.device);
        let ready = matches!(geni.access, Access::Ready) && !refused && !silent;
        let (note, opens) = match geni.access {
            _ if silent => ("Computer offline", false),
            Access::Off => ("Access off", false),
            _ if refused => ("Access off", false),
            Access::Ready => ("Connected to Geni", false),
            Access::NoAccount => ("Needs an AI account", false),
            Access::Unknown => ("Open Ask Geni to connect.", true),
        };
        let row = Row::new(name.clone()).mark(Mark::Symbol(symbol)).note(note);
        let row = if opens { row.button(open()) } else { row };
        let mut about = Block::default().line(row);
        if ready && self.agents.is_server(geni.device) {
            let reaches = self.geni.reaches();
            let mut page: Page<'s, Press> = vec![about.into()];
            page.extend(server_page(
                ctx,
                server,
                geni.model,
                reaches,
                self.geni.has_skills(),
            ));
            page.push(Part::About(format!(
                "Geni runs on {name}. A server has no window, so you change it here. Choose another computer from the top of Ask Geni."
            )));
            page.push(device_access(geni.device));
            return page;
        }
        if ready {
            about = about.line(Row::new("Assistant").note(geni.name));
            if let Some(model) = geni.model {
                about = about.line(Row::new("Normal Geni CLI").note(model));
            }
            let unread = || "Type / in Ask Geni to see them.".to_owned();
            let skills = geni.skills.unwrap_or_else(unread);
            about = about.line(Row::new("Skills").note(skills));
        }
        vec![
            about.into(),
            Part::About(format!(
                "Geni runs on {name}. Manage its settings there. Choose another computer from the top of Ask Geni."
            )),
            device_access(geni.device),
        ]
    }
}

fn device_access<'a>(device: &str) -> Part<'a, Press> {
    let access = Press::Access(device.to_owned());
    Button::new(Look::Soft, "Device access", access)
        .symbol(Symbol::Both)
        .into()
}

/// Its name, its chat model and its skills. Without an open connection the
/// page leads to Ask Geni, which makes one.
fn server_page<'s>(
    ctx: &Context,
    server: &'s mut Server,
    model: Option<&str>,
    reaches: bool,
    skills: bool,
) -> Page<'s, Press> {
    if !reaches {
        let open = Button::new(Look::Text, "Open", Press::Geni);
        let row = Row::new("Name, chat model and skills").note("Open Ask Geni to change them.");
        return vec![Block::default().line(row.button(open)).into()];
    }
    server.follow(ctx, skills);
    let free = !server.busy();
    let problem = server.problem.clone().map(Part::Problem);
    let Server {
        name,
        models,
        skills,
        ..
    } = server;
    let first = Block::default()
        .lines(name.lines(free, |press| Press::Server(ServerPress::Name(press))))
        .lines(models.lines(model, free, |press| {
            Press::Server(ServerPress::Model(press))
        }));
    let list = skills.block(free, |press| Press::Server(ServerPress::Skill(press)));
    let mut page: Page<'s, Press> = problem.into_iter().collect();
    if !first.is_empty() {
        page.push(first.into());
    }
    page.extend(list.map(Into::into));
    page
}
