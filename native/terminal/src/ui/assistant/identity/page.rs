//! The assistant's settings page. Every row leads to one page, and the
//! caller lists only the pages that this device can open.
use super::{AssistantSettings, Edit};
use crate::ui::{
    Density, Icon,
    assistant::Conversation,
    glyph::Glyph,
    page::{
        self, ButtonStyle, Card, Field, Item, Page, SmallStyle, Tip, Words, actions, button,
        small_button,
    },
};
use egui::Ui;
use togle_session::assistant::{self, DEFAULT_NAME};

/// The computer that runs the assistant.
#[derive(Clone, Copy)]
pub struct SettingsHost<'a> {
    pub name: &'a str,
    /// The AI that answers there, and whether it can answer now.
    pub model: Option<&'a str>,
    pub state: &'a str,
    pub links: &'a [SettingsLink],
    /// What a person should know about Geni's saved files there.
    pub notice: Option<&'a str>,
}

/// A page that a row of the settings leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsLink {
    Connection,
    Accounts,
    Skills,
    Calendars,
    Devices,
}

impl SettingsLink {
    const fn mark(self, row: Item<'_>) -> Item<'_> {
        match self {
            Self::Connection => row.icon(Icon::Sparkle),
            Self::Accounts => row.icon(Icon::Agents),
            Self::Skills => row.icon(Icon::Slash),
            Self::Calendars => row.icon(Icon::Calendar),
            Self::Devices => row.glyph(Glyph::Handset),
        }
    }

    const fn words(self, density: Density) -> (&'static str, &'static str) {
        match (self, density) {
            (Self::Connection, _) => ("AI connection", ""),
            (Self::Accounts, Density::Desktop) => {
                ("Agent accounts", "Detected sign-ins · Add another account")
            }
            (Self::Accounts, Density::Touch) => {
                ("Agent accounts", "Sign-ins across linked devices")
            }
            (Self::Skills, Density::Desktop) => ("Skills", "Create shortcuts for repeat requests"),
            (Self::Skills, Density::Touch) => ("My skills", "Save and edit shortcuts"),
            (Self::Calendars, Density::Desktop) => ("Calendars", ""),
            (Self::Calendars, Density::Touch) => ("Calendars", "Google and Outlook"),
            (Self::Devices, _) => ("Add a device", "Pair a phone to use this Geni on the go."),
        }
    }
}

/// What a press on this page opens.
enum Chosen {
    Memory,
    Link(SettingsLink),
}

impl AssistantSettings {
    /// Returns the page that someone chose.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        enabled: bool,
        host: SettingsHost<'_>,
        messages: &mut Conversation,
    ) -> Option<SettingsLink> {
        if self.memory.shown() {
            let name = self.name().to_owned();
            let who = (name.as_str(), host.name);
            self.memory.show(ui, density, who, enabled);
            return None;
        }
        let page = Page {
            density,
            id: ui.id().with("assistant-settings"),
            back: "Back to Ask Geni",
            locked: self.saving,
            busy: self.saving,
        };
        let active = enabled && !self.saving;
        let (back, chosen) = page.show(ui, |ui| self.contents(ui, density, active, host, messages));
        if back {
            self.close();
            messages.keep();
            return None;
        }
        match chosen? {
            Chosen::Memory => {
                self.memory.open(None);
                None
            }
            Chosen::Link(link) => Some(link),
        }
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        density: Density,
        active: bool,
        host: SettingsHost<'_>,
        messages: &mut Conversation,
    ) -> Option<Chosen> {
        page::heading(ui, density, "Geni settings", None);
        if let Some(notice) = host.notice {
            Tip::Warning.show(ui, density, notice);
        }
        if let Some(problem) = &self.problem {
            Words::Problem.show(ui, density, problem);
        }
        match density {
            Density::Desktop => self.name_form(ui, density, active),
            Density::Touch => Card::Plain.show(ui, density, |ui| {
                self.name_form(ui, density, active);
            }),
        }
        let chosen = match density {
            Density::Desktop => self.desktop_rows(ui, active, host),
            Density::Touch => self.phone_rows(ui, active, host),
        };
        messages.controls(ui, density, host.name, active);
        chosen
    }

    fn name_form(&mut self, ui: &mut Ui, density: Density, active: bool) {
        let (Some(edit), Some(saved)) = (&mut self.edit, &self.saved) else {
            return;
        };
        let changed = edit.text.trim() != saved.name;
        let valid = assistant::valid(edit.text.trim());
        let stale = edit.original != *saved;
        let ready = active && valid && !stale;
        let field = Field::line("Assistant name", DEFAULT_NAME, 24);
        let editor = ui.push_id(&edit.original.at, |ui| {
            ui.add_enabled_ui(!self.saving, |ui| field.show(ui, density, &mut edit.text))
                .inner
        });
        if editor.inner.changed() {
            self.problem = None;
        }
        if stale {
            Words::Title.show(
                ui,
                density,
                format!("The saved name changed to {}.", saved.name),
            );
            actions(ui, density, |ui| {
                let (theirs, mine) = ("Use saved name", "Keep my edit");
                if small_button(ui, density, theirs, SmallStyle::Plain, active).clicked() {
                    *edit = Edit::from(saved.clone());
                } else if small_button(ui, density, mine, SmallStyle::Quiet, active).clicked() {
                    edit.original = saved.clone();
                }
            });
            return;
        }
        let about = if valid {
            assistant::PURPOSE
        } else {
            assistant::INVALID
        };
        Words::Note.show(ui, density, about);
        if changed && button(ui, density, "Save name", ButtonStyle::Primary, ready).clicked() {
            self.rename = self.change();
            self.saving = self.rename.is_some();
        }
    }

    fn desktop_rows(&self, ui: &mut Ui, active: bool, host: SettingsHost<'_>) -> Option<Chosen> {
        let density = Density::Desktop;
        let mut chosen = None;
        let row = |ui: &mut Ui, link: SettingsLink| {
            let shown = host.links.contains(&link);
            (shown && link_row(ui, density, link, false, active)).then_some(Chosen::Link(link))
        };
        if host.links.contains(&SettingsLink::Connection) {
            Card::Rows.show(ui, density, |ui| {
                let detail = format!("{} · {}", host.name, host.state);
                let item = Item::new(host.model.unwrap_or("Set up AI"), &detail);
                let item = SettingsLink::Connection.mark(item).label("AI connection");
                if item.show(ui, density, active).clicked() {
                    chosen = Some(Chosen::Link(SettingsLink::Connection));
                }
            });
        }
        chosen = chosen.or(row(ui, SettingsLink::Accounts));
        part(ui, |ui| {
            page::section(ui, density, "Personalize", None);
            if self.memory.available() && self.memory_row(ui, density, active) {
                chosen = Some(Chosen::Memory);
            }
            for link in [SettingsLink::Skills, SettingsLink::Calendars] {
                if let Some(link) = row(ui, link) {
                    chosen = Some(link);
                }
            }
        });
        if host.links.contains(&SettingsLink::Devices) {
            part(ui, |ui| {
                let all = Some(("Devices", active));
                if page::section(ui, density, "Phone access", all)
                    || row(ui, SettingsLink::Devices).is_some()
                {
                    chosen = Some(Chosen::Link(SettingsLink::Devices));
                }
            });
        }
        chosen
    }

    fn phone_rows(&self, ui: &mut Ui, active: bool, host: SettingsHost<'_>) -> Option<Chosen> {
        let density = Density::Touch;
        Card::Plain.show(ui, density, |ui| {
            Words::Title.show(ui, density, host.name);
            let model = host.model.unwrap_or("Set up AI");
            Words::Note.show(ui, density, format!("{model} · {}", host.state));
            Words::Small.show(
                ui,
                density,
                "Change the AI connection and desktop permissions on this computer.",
            );
        });
        let mut chosen = None;
        Card::Plain.show(ui, density, |ui| {
            let mut divided = false;
            if self.memory.available() {
                if self.memory_row(ui, density, active) {
                    chosen = Some(Chosen::Memory);
                }
                divided = true;
            }
            for link in host.links {
                if link_row(ui, density, *link, divided, active) {
                    chosen = Some(Chosen::Link(*link));
                }
                divided = true;
            }
        });
        chosen
    }

    fn memory_row(&self, ui: &mut Ui, density: Density, active: bool) -> bool {
        let title = format!("What {} remembers", self.name());
        let mut item = Item::new(&title, "Preferences and learned habits");
        if density == Density::Desktop {
            item = item.icon(Icon::Sparkle);
        }
        item.show(ui, density, active).clicked()
    }
}

fn link_row(ui: &mut Ui, density: Density, link: SettingsLink, divided: bool, on: bool) -> bool {
    let (title, detail) = link.words(density);
    let item = link.mark(Item::new(title, detail));
    item.divided(divided).show(ui, density, on).clicked()
}

/// The rows of one part stand close to its name.
fn part(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        add(ui);
    });
}
