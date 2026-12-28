//! The settings on the phone: the pages of the design with what this phone
//! knows. A page for what only a computer can change says so.
use super::{
    Operation, Phone,
    geni::{Connection, Server, ServerPress},
    look,
    look::AppChoice,
    navigation::Tab,
    phone_name,
};
use eframe::egui::Context;
use std::{path::Path, time::Instant};
use togle_native_terminal::{
    lend,
    pages::{
        accounts::symbol,
        computers::Computer,
        plans,
        route::{note, rows},
        settings::{
            Act, Block, Button, End, Frame, Line, Mark, More, Page, Part, Place, Row, Section,
            Tile,
            rights::{Peer, Switch},
            show,
        },
    },
    terminal_look::TerminalLook,
    theme::{Palette, palette},
    ui::Symbol,
    view::{Look, block, face_of, h3, icon, initials, row, small, strong},
};
use togle_session::{PairedPhone, Service, account_plan::PlanState};

#[path = "settings/own.rs"]
mod own;
#[path = "settings/profiles.rs"]
mod profiles;
#[path = "settings/work.rs"]
mod work;

/// Only a computer can change what a phone may do there.
const LOCKED: &str = "Change phone access on the managing computer.";

/// Any width that the pages lay out as a phone.
const PHONE: f32 = 390.;

#[derive(Clone, Debug, PartialEq)]
enum Press {
    SignOut,
    /// Shows one device on Devices & access.
    Show(Whose),
    /// Asks the computers again whether they are there.
    Reconnect,
    RetryDevice(String),
    /// The sessions of one computer.
    Sessions(String),
    /// The sessions of all computers.
    AllSessions,
    /// The usage of one computer, or of all.
    UsageOf(Option<String>),
    Geni,
    /// Changes Geni on the server that answers.
    Server(ServerPress),
    /// What this phone may do on one computer.
    Access(String),
    /// The profiles of one computer.
    ProfilesOf(String),
    ReadProfiles,
    Tools,
    App(AppChoice),
    Terminal(TerminalLook),
}

/// What the settings remember beside their pages.
#[derive(Default)]
pub(super) struct Prefs {
    pub app: AppChoice,
    /// The last choice for this phone could not be saved.
    unsaved: bool,
    usage_of: Option<String>,
    pub profiles: profiles::Profiles,
}

impl Prefs {
    pub(super) fn read(store: &Path) -> Self {
        Self {
            app: AppChoice::read(store),
            ..Self::default()
        }
    }
}

/// The device that Devices & access shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Whose {
    /// The computer that manages the group.
    #[default]
    First,
    Computer(String),
    Phone,
}

/// What the settings show about this phone and its computers.
struct Known<'a> {
    whose: &'a Whose,
    email: &'a str,
    plan: Option<&'a PlanState>,
    signing_out: bool,
    /// Another action still waits for its answer.
    busy: bool,
    error: Option<&'a str>,
    computers: Vec<Shared>,
}

/// A computer and what this phone may do there.
struct Shared {
    id: String,
    name: String,
    /// What a server is, such as "Server".
    kind: String,
    symbol: Symbol,
    online: bool,
    connects: bool,
    list_timeout: bool,
    /// Why nobody can use it, although it answers.
    help: Option<&'static str>,
    access: &'static str,
    /// Every right of this phone there. None from an older computer, or from
    /// one that never answered.
    rights: Option<PairedPhone>,
    /// The accounts that it shares, such as "Work Email", and whether the
    /// last check of each needs a look.
    accounts: Vec<(Service, String, bool)>,
}

impl Shared {
    /// What this phone can say about one of the shared accounts.
    fn state(&self, broken: bool) -> &'static str {
        match (self.online, broken) {
            (false, _) => "Offline",
            (true, true) => "Check on desktop",
            (true, false) => "Read only",
        }
    }
}

impl Phone {
    /// A new list of pages, for the next time the settings open.
    pub(super) fn first_settings() -> Place {
        Place::new(Section::General, true)
    }

    fn shared(&self, computer: Computer) -> Shared {
        let id = computer.key();
        let symbol = computer.symbol();
        let report = self.agents.last_report(&id);
        let rights = report.and_then(|report| report.access.clone());
        let terminal =
            report.is_some_and(|report| report.tasks.iter().any(|row| row.remote_terminal));
        let reads = report.is_some_and(|report| {
            report.project_tasks || report.tasks.iter().any(|row| row.can_read)
        });
        let access = match (report, &rights) {
            (_, Some(rights)) => Peer::Phone(rights).summary(),
            _ if terminal => "Chat, tasks and terminal input",
            _ if reads => "Chat, tasks and terminal viewing",
            (Some(_), _) => "Can read the shared sessions",
            (None, _) => "Reconnect to see the access",
        };
        let accounts = computer.accounts.into_iter();
        let broken = self.broken_accounts(&id);
        Shared {
            help: self.connection_help(&id, Instant::now()),
            list_timeout: self.agents.list_timed_out(&id),
            id,
            name: computer.name,
            kind: computer.system,
            symbol,
            online: computer.online,
            connects: computer.connects,
            access,
            rights,
            accounts: accounts
                .map(|account| {
                    let broken = broken.contains(&account);
                    (account.0, account.1, broken)
                })
                .collect(),
        }
    }

    pub(super) fn show_settings(&mut self, ctx: &Context) {
        let acts = lend::part(
            self,
            |phone| phone.geni.server_mut(),
            |phone, server| phone.draw_settings(ctx, server),
        );
        for act in acts {
            match act {
                Act::Press(press) => self.follow_settings(ctx, press),
                Act::Close if !self.signing_out => self.close_settings(),
                _ => {}
            }
        }
    }

    fn draw_settings(&mut self, ctx: &Context, server: &mut Server) -> Vec<Act<Press>> {
        let computers = self.computers(Instant::now()).into_iter();
        let computers = computers.map(|computer| self.shared(computer)).collect();
        let Some(email) = &self.account else {
            return Vec::new();
        };
        let p = palette(&ctx.style().visuals);
        let section = self.settings.section(true);
        let own = match section {
            Some(Section::General) => Some(own::general(self.prefs.app, self.prefs.unsaved)),
            Some(Section::Terminal) => Some(own::terminal(ctx, "project", self.prefs.unsaved)),
            Some(Section::Usage) => Some(self.usage_page(p)),
            Some(Section::Profiles) => Some(self.profiles_page()),
            Some(Section::Geni) => Some(self.geni_page(ctx, server)),
            _ => None,
        };
        let asks = matches!(section, Some(Section::Account | Section::Devices));
        let plan = asks.then(|| self.plan.follow(ctx, &self.store, email));
        let known = Known {
            whose: &self.settings_show,
            email,
            plan,
            signing_out: self.signing_out,
            busy: self.pending.is_some(),
            error: self.error.as_deref(),
            computers,
        };
        let frame = Frame {
            narrow: true,
            phone: true,
            foot: None,
        };
        let shown = own.or_else(|| section.map(|section| page(p, section, &known)));
        show(ctx, &mut self.settings, frame, shown.unwrap_or_default())
    }

    pub(super) fn close_settings(&mut self) {
        self.account_open = false;
        self.plan = Default::default();
        self.settings = Self::first_settings();
        self.settings_show = Whose::First;
        self.prefs.unsaved = false;
        self.prefs.usage_of = None;
        self.prefs.profiles = Default::default();
    }

    /// What this phone may do on one computer, or itself.
    pub(super) fn open_access(&mut self, whose: Whose) {
        self.settings.open(Section::Devices);
        self.settings_show = whose;
        self.account_open = true;
    }

    /// What the agents of every computer used.
    pub(super) fn open_usage(&mut self) {
        self.settings.open(Section::Usage);
        self.account_open = true;
    }

    /// The page about Ask Geni, or the computers that this phone reaches.
    pub(super) fn open_geni_settings(&mut self, devices: bool) {
        self.settings = Place::new(Section::Geni, false);
        if devices {
            self.settings.open(Section::Devices);
        }
        self.account_open = true;
    }

    /// The tools that the computers share with this phone, for Ask Geni.
    pub(super) fn shared_connections(&self) -> Vec<Connection> {
        let computers = self.computers(Instant::now()).into_iter();
        let shared = computers.flat_map(|computer| {
            let computer = self.shared(computer);
            let accounts = computer.accounts.iter();
            let tools = accounts.map(|(service, name, broken)| Connection {
                symbol: symbol(*service),
                title: account_title(*service, name),
                detail: format!("{} · {}", computer.name, computer.state(*broken)),
            });
            tools.collect::<Vec<_>>()
        });
        shared.collect()
    }

    fn follow_settings(&mut self, ctx: &Context, press: Press) {
        ctx.request_repaint();
        match press {
            Press::SignOut => self.run(Operation::SignOut),
            Press::Show(whose) => self.settings_show = whose,
            Press::Reconnect => self.agents.ask_again(),
            Press::RetryDevice(id) => self.agents.retry_device(&id),
            Press::Sessions(id) => {
                self.close_settings();
                self.select_tab(ctx, Tab::Agents);
                self.agents.show_only(id);
            }
            Press::AllSessions => {
                self.close_settings();
                self.select_tab(ctx, Tab::Agents);
            }
            Press::UsageOf(computer) => self.prefs.usage_of = computer,
            Press::ProfilesOf(computer) => self.prefs.profiles.computer = Some(computer),
            Press::ReadProfiles => self.prefs.profiles.again(),
            Press::Tools => self.settings.open(Section::Tools),
            Press::Access(computer) => self.open_access(Whose::Computer(computer)),
            Press::App(choice) => {
                self.prefs.unsaved = choice.keep(&self.store).is_err();
                if self.prefs.unsaved {
                    return;
                }
                self.prefs.app = choice;
                if let Some(theme) = choice.theme() {
                    ctx.set_theme(theme);
                }
                #[cfg(target_os = "android")]
                choice.apply(&self.android);
            }
            Press::Terminal(chosen) => {
                chosen.set(ctx);
                self.prefs.unsaved = look::keep(&self.store, ctx).is_err();
            }
            Press::Server(press) => self.geni.change_server(ctx, press),
            Press::Geni => {
                self.close_settings();
                self.select_tab(ctx, Tab::Geni);
            }
        }
    }
}

fn page<'a>(p: &'static Palette, section: Section, known: &Known<'a>) -> Page<'a, Press> {
    let about = |words: &str| vec![Part::About(words.to_owned())];
    match section {
        Section::Account => account_page(known),
        Section::Tools => tools_page(p, known),
        Section::Devices => devices_page(known),
        Section::Voice => about("Set up voice on your computer."),
        Section::Keys => about("Change keyboard shortcuts on your computer."),
        Section::Updates => {
            let app = if cfg!(target_os = "ios") {
                "Togle for iPhone"
            } else {
                "Togle for Android"
            };
            let app = Row::new(app).note(format!("Version {}", env!("CARGO_PKG_VERSION")));
            vec![
                Block::new("Software updates").line(app).into(),
                Part::About("This phone app has no update check of its own.".into()),
            ]
        }
        // `show_settings` fills these from what the phone keeps.
        Section::General
        | Section::Geni
        | Section::Profiles
        | Section::Terminal
        | Section::Usage => Vec::new(),
    }
}

fn account_page<'a>(known: &Known<'a>) -> Page<'a, Press> {
    let face = Mark::Face(initials(known.email), face_of(known.email));
    let label = if known.signing_out {
        "Signing out…"
    } else {
        "Sign out"
    };
    let ready = !known.signing_out && !known.busy;
    let row = Row::new(known.email.to_owned())
        .mark(face)
        .note("Togle account")
        .button(Button::new(Look::Text, label, Press::SignOut).when(ready));
    let words = "Signing out disconnects this phone. Work on your computers keeps running.";
    let block = Block::default()
        .line(row)
        .lines(known.error.map(|words| Line::Problem(words.to_owned())))
        .line(Line::Small(words.into()));
    let plan = known.plan.map(|plan| {
        let notice = super::plan::remote_note(plan).map(|text| Line::Small(text.into()));
        plans::account(plan, None).lines(notice).into()
    });
    std::iter::once(block.into()).chain(plan).collect()
}

/// `<SharedTools>`: the accounts that the computers share. Only a computer can
/// connect one.
fn tools_page<'a>(p: &'static Palette, known: &Known<'a>) -> Page<'a, Press> {
    let shared = known.computers.iter().flat_map(|computer| {
        let accounts = computer.accounts.iter();
        accounts.map(move |account| (computer, account))
    });
    let shared: Vec<_> = shared
        .map(|(computer, (service, name, broken))| {
            let state = computer.state(*broken);
            let words = block().grow().kids([
                strong(p, account_title(*service, name)),
                small(p, format!("{} · {state}", computer.name)),
            ]);
            row().gap(9.).kids([icon(symbol(*service), 16.), words])
        })
        .collect();
    let title = match shared.is_empty() {
        true => "No shared connections",
        false => "Shared connections",
    };
    let words =
        "On your desktop, open Settings to connect tools and choose what to share with this phone.";
    let list = rows(PHONE)
        .kid(h3(p, title))
        .kids(shared)
        .kid(note(p, Symbol::Lock, words));
    vec![Part::Own(list)]
}

/// "Work · Email" for "Work Email". A title that someone gave keeps its words.
fn account_title(service: Service, name: &str) -> String {
    let label = service.label();
    match name.strip_suffix(label).map(str::trim_end) {
        Some("") => name.to_owned(),
        Some(account) => format!("{account} · {label}"),
        None if name == "Inbox" => name.to_owned(),
        None => format!("{name} · {label}"),
    }
}

fn devices_page<'a>(known: &Known<'a>) -> Page<'a, Press> {
    let computers = &known.computers;
    let Some(first) = computers.first() else {
        let none = Block::new("Shared computers").line(Row::new("No computers yet"));
        return vec![none.into(), Part::About(LOCKED.into())];
    };
    let chosen = match known.whose {
        Whose::Phone => None,
        // One that left the group makes room for the first.
        Whose::Computer(id) => Some(computers.iter().find(|one| one.id == *id).unwrap_or(first)),
        Whose::First => Some(first),
    };
    let phone = phone_called(computers);
    let paused = paused(known);
    let state = |online, connects| match (online, connects) {
        (true, _) => "Online",
        _ if paused.is_some() => "Access paused",
        (_, true) => "Connecting",
        _ => "Offline",
    };
    let tiles = computers.iter().map(|one| Tile {
        symbol: one.symbol,
        name: one.name.clone(),
        state: if one.list_timeout && paused.is_none() {
            "No reply"
        } else {
            state(one.online, one.connects)
        }
        .into(),
        online: one.online,
        chosen: chosen.is_some_and(|chosen| chosen.id == one.id),
        press: Press::Show(Whose::Computer(one.id.clone())),
    });
    // The phone is online while it reaches one of them.
    let online = computers.iter().any(|one| one.online);
    let connects = computers.iter().any(|one| one.connects);
    let own = Tile {
        symbol: Symbol::Phone,
        name: phone.clone(),
        state: state(online, connects).into(),
        online,
        chosen: chosen.is_none(),
        press: Press::Show(Whose::Phone),
    };
    let mut page = vec![Part::Tiles(tiles.chain([own]).collect())];
    page.extend(paused.map(|words| Part::About(words.to_owned())));
    let retries = paused.is_none();
    match chosen {
        Some(one) => page.extend(computer_access(one, one.id == first.id, &phone, retries)),
        None => {
            let rows = computers.iter().map(|one| {
                let show = Press::Show(Whose::Computer(one.id.clone()));
                let manage = Button::new(Look::Text, "Manage", show);
                let manage = manage.label(format!("Manage access on {}", one.name));
                Row::new(one.name.clone())
                    .note(one.access)
                    .button(manage)
                    .into()
            });
            let own = Row::new(phone).note("Phone");
            page.push(Block::default().line(own).into());
            page.push(Part::Title("Shared computers".into(), LOCKED.into()));
            page.push(Block::default().lines(rows.collect::<Vec<_>>()).into());
        }
    }
    page
}

/// Why no computer can be reached through Togle, when the account says so.
fn paused(known: &Known<'_>) -> Option<&'static str> {
    use togle_session::account_plan::Obstacle::*;
    let plan = known
        .plan
        .filter(|_| known.computers.iter().all(|one| !one.online))?;
    let ends = matches!(plan.obstacle()?, Paused | Held | BetaEnded | NeedsPro);
    let words = super::plan::remote_note(plan);
    ends.then(|| words.unwrap_or("Remote access is paused. Work stays on each computer."))
}

/// What the computers call this phone.
fn phone_called(computers: &[Shared]) -> String {
    let mut rights = computers.iter().filter_map(|one| one.rights.as_ref());
    let named = rights.next().map(|rights| rights.name.trim());
    let named = named.filter(|name| !name.is_empty());
    named.unwrap_or(phone_name()).to_owned()
}

/// One computer and what this phone may do there. Nobody can change it here.
fn computer_access<'a>(one: &Shared, manages: bool, phone: &str, retries: bool) -> Page<'a, Press> {
    let server = one.symbol == Symbol::Server;
    let kind = match (server, manages) {
        (true, _) => one.kind.clone(),
        (false, true) => "Managing computer".into(),
        (false, false) => "Linked computer".into(),
    };
    let about = Row::new(one.name.clone()).note(kind);
    let about = if one.online || one.connects || !retries {
        about
    } else {
        let again = Button::new(
            Look::Outline,
            "Reconnect",
            Press::RetryDevice(one.id.clone()),
        );
        about.end(End::Group(vec![End::Button(again)]))
    };
    let shares = |rights: &PairedPhone| rights.chat || rights.project_tasks;
    let groups = one.rights.as_ref().is_none_or(shares).then(|| {
        let press = Press::Sessions(one.id.clone());
        Row::new("Terminal groups")
            .note("Open sessions stay on this computer.")
            .button(Button::new(Look::Text, "View sessions", press))
    });
    let block = Block::default()
        .line(about)
        .lines(one.help.map(|words| Line::Problem(words.into())))
        .lines(groups.map(Line::from));
    // A server has no window of its own, so the managing computer sets it up.
    let locked = if manages || server {
        LOCKED.to_owned()
    } else {
        format!("Change phone access on {}.", one.name)
    };
    let title = format!("Access for {phone}");
    let mut page = vec![block.into(), Part::Title(title, locked)];
    let Some(rights) = &one.rights else {
        page.push(Block::default().line(Row::new(one.access)).into());
        if one.online {
            let words = format!("Update Togle on {} to see every permission here.", one.name);
            page.push(Part::About(words));
        }
        return page;
    };
    if !one.online {
        let words = format!("{} is offline. This is what it last allowed.", one.name);
        page.push(Part::About(words));
    }
    let line = |switch: Switch| {
        let row = Row::new(switch.title).note(switch.note);
        Line::from(row.switch_as(switch.label, switch.on, None))
    };
    let [usual, finer] = Peer::Phone(rights).switches(&one.name);
    let mut block = Block::default().lines(usual.into_iter().map(line));
    let finer: Vec<_> = finer.into_iter().map(line).collect();
    if !finer.is_empty() {
        let key = format!("permissions on {}", one.id);
        block = block.line(More::new("More permissions", finer).key(key));
    }
    page.push(block.into());
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_connection_names_its_account_and_its_service() {
        for (service, name, title) in [
            (Service::Email, "Work Email", "Work · Email"),
            (Service::Calendar, "Work", "Work · Calendar"),
            (Service::Calendar, "Calendar", "Calendar"),
            (Service::Email, "Inbox", "Inbox"),
        ] {
            assert_eq!(account_title(service, name), title);
        }
    }
}
