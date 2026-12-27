//! A session in front whose computer does not answer. It keeps its place, and
//! it opens again when its computer is back.
use super::{Client, PairedSelection, PairedSessions, entry};
use eframe::egui::{Context, Ui};
use std::time::Instant;
use togle_native_terminal::ui::{BannerButton, Density, Vacant, page::SmallStyle};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Away {
    pub key: String,
    pub title: String,
}

impl PairedSessions {
    /// Someone chose a session that its computer listed before it went away.
    pub(super) fn wait_for(&mut self, device: &str, key: &str) {
        let now = Instant::now();
        let Some(entry) = self.catalog.entries.get(device) else {
            return;
        };
        if entry.current(now).is_some() || self.matches_selection(device, key) {
            return;
        }
        let Some(row) = entry.rows().iter().find(|row| row.key == key) else {
            return;
        };
        let away = Away {
            key: key.to_owned(),
            title: row.title.clone(),
        };
        self.reset_view();
        self.device = Some(device.to_owned());
        self.away = Some(away);
    }

    /// Opens the session that was in front, as soon as its computer lists it
    /// again.
    pub(super) fn come_back(&mut self, ctx: &Context, client: &mut Client) {
        let (Some(away), Some(device)) = (&self.away, &self.device) else {
            return;
        };
        let entry = self.catalog.entries.get(device);
        let Some(report) = entry.and_then(|entry| entry.current(Instant::now())) else {
            return;
        };
        let mut rows = report.rows.iter();
        let shared = rows.any(|row| row.key == away.key && (row.can_read || row.terminal));
        let selection = PairedSelection::of(device.clone(), away.key.clone());
        self.away = None;
        if shared {
            self.choose(client, selection);
            self.entry = entry::Entry::default();
            self.entry.keys.want(ctx);
        } else {
            self.notice = Some("This session is no longer shared.".into());
        }
    }

    /// Stands in for the session until then.
    pub(super) fn show_away(&mut self, ui: &mut Ui) {
        let Some(away) = &self.away else { return };
        let device = self.device.clone().unwrap_or_default();
        let entry = self.catalog.entries.get(&device);
        let name = entry.map_or("The computer", |entry| entry.host.name.as_str());
        let text = format!(
            "{name} is offline. “{}” opens here when it is back.",
            away.title
        );
        let vacant = Vacant {
            text: &text,
            problem: None,
            busy: false,
            buttons: vec![BannerButton {
                label: "Try again",
                style: SmallStyle::Main,
                enabled: true,
                action: (),
            }],
        };
        if vacant.show(ui, Density::Desktop).is_some() {
            self.ask_again(&device);
            ui.ctx().request_repaint();
        }
    }
}
