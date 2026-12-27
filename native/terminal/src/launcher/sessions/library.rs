//! The Geni sessions and saved conversations, which take the panel of Ask Geni.
use super::super::{Launcher, Page, computers, computers::Place};
use eframe::egui::{self, Context, Key, Modifiers};
use togle_native_terminal::{
    lend,
    pages::{
        accounts::Area,
        library::{self, Library, LibraryAction, Mark, Row, Section},
    },
    ui::{AgentMark, Symbol},
    view,
};
use togle_session::{
    Service,
    geni_threads::{Row as Talk, Topic},
};

/// So many rows stand in one list. The search finds the others.
const ROWS: usize = 150;

/// What someone looks at in the library.
#[derive(Default)]
pub(in crate::launcher) struct Shelf {
    section: Section,
    query: String,
    convert: bool,
    /// The Geni sessions that lead the agent of a task, when someone picks
    /// one of them.
    choices: Vec<Place>,
}

/// What the panel shows, and how many more conversations match.
struct Lists {
    rows: Vec<Row>,
    pinned: Vec<Row>,
    rest: usize,
}

fn section_of(topic: &Topic) -> Section {
    match topic.service {
        Some(Service::Calendar) => Section::Calendar,
        _ => Section::Inbox,
    }
}

/// How the lists name where a conversation is from.
fn role(service: Option<Service>) -> &'static str {
    match service {
        Some(Service::Calendar) => "Calendar",
        Some(Service::Slack) => "Slack",
        Some(Service::Jira) => "Jira",
        Some(Service::Github) => "GitHub",
        Some(Service::Email) | None => "Email",
    }
}

fn symbol(service: Option<Service>) -> Symbol {
    match service {
        Some(Service::Calendar) => Symbol::Calendar2,
        Some(Service::Slack) => Symbol::Slack,
        Some(Service::Jira) => Symbol::Jira,
        Some(Service::Github) => Symbol::Github,
        Some(Service::Email) | None => Symbol::Mail,
    }
}

fn talk_row(talk: &Talk) -> Row {
    let topic = &talk.topic;
    let note = talk.notes.last().map(|note| note.text.as_str());
    let last = note.or(talk.last.as_deref()).unwrap_or("Conversation");
    let about = [topic.account.as_str(), role(topic.service), last];
    let about = about.into_iter().filter(|part| !part.is_empty());
    Row {
        key: topic.id.clone(),
        mark: Mark::Symbol(symbol(topic.service)),
        title: topic.title.clone(),
        about: about.collect::<Vec<_>>().join(" · "),
        can: Ok(()),
        pinned: Some(talk.pinned),
    }
}

/// The name of a place in the list of Geni sessions.
fn key_of(place: &Place) -> String {
    match place {
        Place::Local(id) => id.to_string(),
        Place::Paired { device, key } => format!("{key}@{device}"),
    }
}

/// The area that a section of the list stands for.
fn area_of(section: Section) -> Area {
    match section {
        Section::Calendar => Area::Calendar,
        _ => Area::Inbox,
    }
}

impl Launcher {
    /// Shows the Geni sessions in the panel of Ask Geni.
    pub(in crate::launcher) fn browse_leads(&mut self, ctx: &Context) {
        self.geni.open = true;
        self.agents.dialogs.library = Some(Shelf::default());
        ctx.request_repaint();
    }

    /// Asks which of the Geni sessions that lead the agent of a task to open.
    pub(in crate::launcher) fn choose_lead(&mut self, ctx: &Context, choices: Vec<Place>) {
        self.tasks.managing = false;
        self.browse_leads(ctx);
        if let Some(shelf) = &mut self.agents.dialogs.library {
            shelf.choices = choices;
        }
    }

    /// Whether the panel shows the library. It gives way to a question, and it
    /// is gone once the panel closes. The agents of an account lie over it.
    pub(in crate::launcher) fn library_shows(&mut self) -> bool {
        if !self.geni.open || self.geni.asks() {
            self.agents.dialogs.library = None;
        }
        self.agents.dialogs.library.is_some() && !self.geni.areas.over_list()
    }

    pub(in crate::launcher) fn show_library(&mut self, ctx: &Context) {
        lend::open(
            self,
            |window| &mut window.agents.dialogs.library,
            |window, shelf| window.draw_library(ctx, shelf),
        );
    }

    /// Returns whether the library stays.
    fn draw_library(&mut self, ctx: &Context, shelf: &mut Shelf) -> bool {
        self.geni.read_older();
        let Lists { rows, pinned, rest } = self.library_rows(shelf);
        let choosing = !shelf.choices.is_empty();
        let meeting = self.preparation.is_recording();
        let narrow = view::narrow(ctx);
        let typing = ctx.memory(|memory| memory.has_focus(library::search_id()));
        let page = Library {
            section: shelf.section,
            live: true,
            query: &mut shelf.query,
            convert: shelf.convert,
            converts: self.client.supports_geni_sessions(),
            task: choosing,
            meeting,
            rows,
            pinned,
            rest,
            typing,
        };
        let mut actions = Vec::new();
        self.geni.lend(ctx, |ui: &mut egui::Ui, _| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let p = view::colors(ui);
            let place = ui.max_rect();
            actions = view::show(ui, place, library::panel(p, narrow, page)).actions;
        });
        // A list or a field that is open takes the key first.
        let busy = egui::Popup::is_any_open(ctx) || self.over().is_some();
        if !busy && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            actions.push(LibraryAction::Back);
        }
        for action in actions {
            ctx.request_repaint();
            match action {
                LibraryAction::Back => return false,
                LibraryAction::Close => {
                    self.geni.close();
                    return false;
                }
                LibraryAction::Section(section) => {
                    shelf.section = section;
                    shelf.query.clear();
                    shelf.convert = false;
                }
                LibraryAction::NewLead => self.new_lead(ctx),
                LibraryAction::Convert(convert) => {
                    shelf.convert = convert;
                    shelf.query.clear();
                }
                // The page stays, with its terminal and what is typed there.
                LibraryAction::Ask(section) => {
                    self.geni.open_area(area_of(section));
                    return false;
                }
                LibraryAction::Accounts(section) => {
                    self.geni.open_picker_from_list(area_of(section));
                    return true;
                }
                LibraryAction::Live => {
                    self.page = Page::Meetings;
                }
                LibraryAction::Open(key) => {
                    if let Some(topic) = self.talk(&key) {
                        self.open_conversation(ctx, &topic);
                        return false;
                    }
                    let place = self.library_place(&key);
                    if let Some(place) = place {
                        if choosing {
                            self.geni.close();
                            self.open_lead(ctx, place);
                            return false;
                        }
                        if shelf.convert {
                            self.make_lead(ctx, place);
                            shelf.convert = false;
                        } else {
                            self.show_place(ctx, place);
                        }
                        if narrow {
                            self.geni.close();
                            return false;
                        }
                    }
                }
                LibraryAction::Pin(key, pinned) => {
                    if let Some(topic) = self.talk(&key) {
                        self.geni.pin(topic, pinned);
                    }
                }
                LibraryAction::Page => {
                    self.page = match shelf.section {
                        Section::Calendar => Page::Meetings,
                        _ => Page::Inbox,
                    };
                }
            }
        }
        true
    }

    fn library_place(&self, key: &str) -> Option<Place> {
        let lead = self.leads().into_iter().map(|lead| lead.place);
        let local = self.sessions.iter().map(|row| Place::Local(row.id));
        lead.chain(local).find(|place| key_of(place) == key)
    }

    fn talk(&self, key: &str) -> Option<Topic> {
        let mut talks = self.geni.conversations().iter();
        let talk = talks.find(|talk| talk.topic.id == key)?;
        Some(talk.topic.clone())
    }

    /// The rows of the section, and the pinned conversations below them. Only
    /// the rows that show are made.
    fn library_rows(&self, shelf: &Shelf) -> Lists {
        let talks = self.geni.conversations();
        let query = shelf.query.trim().to_lowercase();
        let matches = |words: &str| words.to_lowercase().contains(&query);
        let talk_matches = |talk: &&Talk| {
            let topic = &talk.topic;
            query.is_empty()
                || matches(&format!(
                    "{} {} {}",
                    topic.title,
                    topic.account,
                    role(topic.service)
                ))
        };
        let mut rest = 0;
        let mut shown = |talks: Vec<&Talk>| -> Vec<Row> {
            rest += talks.len().saturating_sub(ROWS);
            talks.into_iter().take(ROWS).map(talk_row).collect()
        };
        let mut pinned = Vec::new();
        let rows = match shelf.section {
            Section::Geni if shelf.convert => self.convertible(&matches),
            Section::Geni => {
                let choices = &shelf.choices;
                if choices.is_empty() {
                    let kept = talks.iter().filter(|talk| talk.pinned);
                    pinned = shown(kept.filter(talk_matches).collect());
                }
                let leads = self.leads().into_iter();
                leads
                    .filter(|lead| choices.is_empty() || choices.contains(&lead.place))
                    .filter(|lead| {
                        let words = format!("{} {} {}", lead.name, lead.computer, lead.maker);
                        matches(&words)
                    })
                    .map(|lead| {
                        let detail = match lead.state {
                            view::State::Offline => "Offline".to_owned(),
                            view::State::Paused => "Paused".to_owned(),
                            _ => format!("{} linked", lead.members.len()),
                        };
                        Row {
                            key: key_of(&lead.place),
                            mark: Mark::Geni,
                            title: lead.name,
                            about: format!("{} · {} · {detail}", lead.maker, lead.computer),
                            can: Ok(()),
                            pinned: None,
                        }
                    })
                    .collect()
            }
            Section::Live => Vec::new(),
            section => {
                let own = talks
                    .iter()
                    .filter(|talk| section_of(&talk.topic) == section);
                let mut own: Vec<&Talk> = own.filter(talk_matches).collect();
                own.sort_by_key(|talk| !talk.pinned);
                shown(own)
            }
        };
        Lists { rows, pinned, rest }
    }

    /// The agents here that are not Geni sessions yet.
    fn convertible(&self, matches: &dyn Fn(&str) -> bool) -> Vec<Row> {
        let leads = self.leads();
        let here = self.here();
        let rows = self.sessions.iter().filter(|row| {
            let place = Place::Local(row.id);
            row.agent_item() && !row.ended && !leads.iter().any(|lead| lead.place == place)
        });
        rows.filter_map(|row| {
            let cli = row.cli.as_ref()?;
            let title = computers::local(row, &self.agents.names, &self.tasks).title;
            let folder = row.folder.to_string_lossy();
            let folder = super::super::agents::plan::label_of(&folder);
            let about = format!("{} · {here} · {folder}", cli.provider.label());
            matches(&format!("{title} {about}")).then(|| Row {
                key: row.id.to_string(),
                mark: Mark::Agent(AgentMark::from(cli.provider)),
                title,
                about,
                can: Ok(()),
                pinned: None,
            })
        })
        .collect()
    }
}
