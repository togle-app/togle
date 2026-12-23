//! A shared event has no local meeting ID, recording controls or editable
//! private sources. Only the present host grant can authorize preparation.
use super::{DESKTOP, ServicePanel};
use chrono::TimeZone;
use chrono_tz::Tz;
use eframe::egui;
use std::{collections::BTreeMap, time::Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    group::{Calendar, EventKey, prepare_event},
    meetings::{CallButton, MeetingEvent, MeetingHead, Tint, meeting_column},
    page::Words,
};
use togle_session::group_reports::Request;

#[derive(Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SharedEvent {
    key: Box<EventKey>,
    scope: String,
}

pub(crate) struct SharedRow {
    pub(crate) event: SharedEvent,
    pub(crate) title: String,
    pub(crate) label: String,
    pub(crate) calendar: Option<(u64, u64)>,
    pub(crate) start: Option<i64>,
    pub(crate) minutes: Option<i64>,
    pub(crate) ready: bool,
    /// Opaque provider occurrence. Only used for display grouping, never authority.
    pub(crate) occurrence: Option<String>,
}

impl SharedEvent {
    pub(super) fn scope(&self) -> &str {
        &self.scope
    }

    #[cfg(test)]
    pub(crate) fn sample(
        host: &str,
        scope: &str,
        event: &togle_session::group_reports::ProjectEvent,
    ) -> Self {
        Self {
            key: Box::new(EventKey::for_event(host, event)),
            scope: scope.into(),
        }
    }
}

impl ServicePanel {
    pub(super) fn shared_rows(&self) -> Vec<SharedRow> {
        let report = Calendar::collect(self.group.feed.calendars(Instant::now()));
        report
            .items
            .iter()
            .filter_map(|row| {
                let scope = self.group.scope(row.host.id)?.to_string();
                let item = &row.data;
                let name = item
                    .source
                    .strip_prefix("Calendar · ")
                    .unwrap_or(&item.source);
                let mut label = format!("{name} · {}", row.host.name);
                if item.start.is_none() {
                    label.push_str(" · ");
                    label.push_str(&item.when);
                }
                Some(SharedRow {
                    event: SharedEvent {
                        key: Box::new(EventKey::for_event(row.host.id, item)),
                        scope,
                    },
                    occurrence: item.key.clone().filter(|key| !key.is_empty()),
                    title: item.title.clone(),
                    label,
                    calendar: row
                        .calendar()
                        .map(|calendar| (calendar.id, calendar.color_id())),
                    start: item.start,
                    minutes: item.minutes.and_then(|n| i64::try_from(n).ok()),
                    ready: item.preparation.is_some(),
                })
            })
            .collect()
    }

    pub(super) fn shared_sources(&self) -> BTreeMap<(String, u64), (u64, String)> {
        let mut sources = BTreeMap::new();
        for row in self.shared_rows() {
            if let Some((id, color)) = row.calendar {
                sources
                    .entry((row.event.scope, id))
                    .or_insert((color, row.label));
            }
        }
        sources
    }

    pub fn current_shared(&self, selection: &SharedEvent) -> bool {
        self.group.scope(selection.key.device()) == Some(selection.scope.as_str())
            && selection
                .key
                .resolve(&Calendar::collect(
                    self.group.feed.calendars(Instant::now()),
                ))
                .is_some_and(|row| {
                    let hidden = self
                        .calendar
                        .visibility
                        .as_ref()
                        .and_then(|v| v.shared.get(&selection.scope));
                    !row.data
                        .calendar
                        .is_some_and(|key| hidden.is_some_and(|ids| ids.contains(&key)))
                })
    }

    /// Fills the pane beside the list. Returns whether someone goes back.
    pub fn shared_detail(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        selection: &SharedEvent,
        alone: bool,
    ) -> bool {
        let report = Calendar::collect(self.group.feed.calendars(Instant::now()));
        let Some(row) = selection
            .key
            .resolve(&report)
            .filter(|_| self.group.scope(selection.key.device()) == Some(selection.scope.as_str()))
        else {
            return false;
        };
        let mut send = None;
        let item = &row.data;
        let zone = self
            .jobs
            .as_ref()
            .and_then(|jobs| jobs.timezone.parse::<Tz>().ok())
            .unwrap_or(chrono_tz::UTC);
        let when = item
            .start
            .and_then(|start| zone.timestamp_opt(start, 0).single())
            .map(|day| day.format("%b %-d, %Y · %-I:%M %p %Z").to_string())
            .unwrap_or_else(|| item.when.clone());
        let head = MeetingHead::<()> {
            title: &item.title,
            detail: &format!("{when} · {} · {}", item.source, row.host.name),
            tint: Tint::Agent,
            alone,
            can_edit: false,
            call: CallButton::Nothing,
            choices: &[],
        };
        let back = matches!(head.show(ui), Some(MeetingEvent::Back));
        meeting_column(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("shared-brief", selection))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.;
                    if let Some(text) = &item.preparation {
                        Words::Title.show(ui, DESKTOP, "Preparation");
                        Words::Body.show(ui, DESKTOP, text);
                    } else {
                        let text = "No preparation has been shared for this meeting.";
                        Words::Note.show(ui, DESKTOP, text);
                    }
                    if let Some(error) = &self.group.error {
                        Words::Problem.show(ui, DESKTOP, error);
                    }
                    let ready = self.group.ready();
                    if row.host.preparation
                        && let Some(target) =
                            prepare_event(ui, DESKTOP, row.host.name, item, ready, false)
                    {
                        send = Some((row.host.id.to_owned(), Request::Prepare(target)));
                    }
                });
        });
        if let Some((device, request)) = send {
            self.group.submit(client, &device, request);
            ui.ctx().request_repaint();
        }
        back
    }
}
