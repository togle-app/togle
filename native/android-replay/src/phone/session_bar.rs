//! The bar over a session and the sheet with its details. The conversation and
//! every terminal of an agent have the same ones: a shell changes the page
//! below the bar, never the name in it.
use super::agents::{SessionHost, program};
use eframe::egui::{self, Ui};
use togle_native_reach::DeviceTask;
use togle_native_terminal::{
    pages::{
        session::{self, Header, Leads, Press, Standing, Tasks},
        team::{Room, View},
    },
    theme::palette,
    ui::{
        account_badge, agent_caption, provider_for, take_back, thread::SessionFacts,
        title_without_provider, titled_sheet,
    },
    view,
};

pub(super) struct SessionBar<'a> {
    pub host: SessionHost<'a>,
    pub task: Option<&'a DeviceTask>,
    /// It belongs to a task.
    pub linked: bool,
    /// The Geni session below its terminal.
    pub geni: Option<&'a OverGeni>,
    /// Its terminal can have the whole screen, and whether it does.
    pub focus: Option<bool>,
}

/// The Geni session that a terminal stands over.
pub(super) struct OverGeni {
    pub name: String,
    /// Where the way back from the Geni session leads to.
    pub back: &'static str,
    /// How many sessions it leads. Only its own terminal has them.
    pub linked: Option<usize>,
}

pub(super) enum BarAction {
    Details,
    Press(Press),
}

impl SessionBar<'_> {
    /// `back` names the page that the arrow leads to. The details open only
    /// while `details` allows it.
    pub fn show(&self, ui: &mut Ui, back: &str, details: bool) -> Option<BarAction> {
        let p = palette(ui.visuals());
        let room = Room::new(ui.ctx(), ui.available_width());
        let provider = self.task.and_then(|row| provider_for(&row.agent));
        let title = self.task.map_or("Conversation", |row| self.host.title(row));
        let nickname = self.task.and_then(|row| row.profile_label.as_deref());
        let account = account_badge(nickname, title, provider);
        let account = account.or(provider.map(|provider| provider.label()));
        let leads = self.geni.and_then(|geni| Some((geni, geni.linked?)));
        // The strip below the header leads back to the Geni session.
        let under = self.geni.filter(|_| leads.is_none());
        let header = Header {
            back: match (leads, under) {
                (Some((geni, _)), _) => Some(geni.back.to_owned()),
                (_, Some(_)) => None,
                _ => Some(back.to_owned()),
            },
            geni: true,
            title: match leads {
                Some((geni, _)) => geni.name.clone(),
                None => title_without_provider(title, provider).to_owned(),
            },
            server: self.host.server,
            computer: self.host.name.to_owned(),
            account: account.unwrap_or_default().to_owned(),
            leads: leads.map(|(_, linked)| Leads {
                view: View::Terminal,
                linked,
                open: false,
            }),
            tasks: if self.linked {
                Tasks::Alone
            } else {
                Tasks::Never
            },
            more: true,
            focus: self.focus,
            ..Header::default()
        };
        let strip = under.map(|geni| session::way_back(p, &geni.name, true, |press| press));
        let el = view::col()
            .kid(session::header(p, header, room, |press| press))
            .maybe(strip);
        let seen = view::show_flow(ui, el);
        let mut pressed = seen.actions.first().copied().map(BarAction::Press);
        let more = seen.answer(session::MORE);
        if details && more.is_some_and(egui::Response::clicked) {
            pressed = Some(BarAction::Details);
        }
        if ui.is_enabled() && take_back(ui.ctx()) {
            let leaves = match self.focus {
                Some(true) => Press::Focus,
                _ => Press::Back,
            };
            pressed = Some(BarAction::Press(leaves));
        }
        pressed
    }

    /// The same over a conversation, with the line that leads to its terminal.
    /// Returns whether someone wants to go there too.
    pub fn show_with(
        &self,
        ui: &mut Ui,
        back: &str,
        line: Standing<'_>,
    ) -> (Option<BarAction>, bool) {
        // They belong together, and the conversation begins right below them.
        ui.spacing_mut().item_spacing.y = 0.;
        let pressed = self.show(ui, back, true);
        let line = session::standing(palette(ui.visuals()), line, ());
        let seen = view::show_flow(ui, line);
        (pressed, !seen.actions.is_empty())
    }

    /// Return true once a command, the cross or the backdrop was pressed.
    pub fn sheet(
        &self,
        ui: &Ui,
        facts: &SessionFacts<'_>,
        actions: impl FnOnce(&mut Ui) -> bool,
    ) -> bool {
        let id = egui::Id::new("session-details");
        let provider = self.task.and_then(|task| provider_for(&task.agent));
        let title = match self.task {
            Some(task) => title_without_provider(self.host.title(task), provider),
            None => "Conversation",
        };
        let (applied, closed) = titled_sheet(ui.ctx(), id, title, |ui| {
            // These lines belong together.
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let mut lines = vec![self.host.name.to_owned()];
                if let Some(task) = self.task {
                    let agent = provider
                        .map(|p| agent_caption(p, task.profile_label.as_deref()))
                        .unwrap_or_else(|| program(task).to_string());
                    lines[0] = format!("{} · {agent}", self.host.name);
                    lines.extend((!task.folder.is_empty()).then(|| task.folder.clone()));
                }
                let p = view::colors(ui);
                let lines = lines.into_iter().map(|words| view::small(p, words));
                view::show_flow::<()>(ui, view::block().kids(lines));
                facts.show(ui, super::now().unwrap_or_default());
            });
            actions(ui)
        });
        applied || closed
    }
}
