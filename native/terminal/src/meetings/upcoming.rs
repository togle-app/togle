//! The next meetings, for pages other than the Calendar.
use super::{Preparation, agenda, agenda::Key};
use crate::services::ServicePanel;
use eframe::egui;
use togle_native_host::Client;

/// A row of the agenda. Only the Calendar reads what is in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct UpcomingKey(pub(super) Key);

pub(crate) struct Upcoming {
    pub key: UpcomingKey,
    pub title: String,
    /// In seconds.
    pub start: i64,
    pub minutes: u32,
    /// The short name of its calendar.
    pub account: String,
    /// It has no brief, no notes and no call.
    pub unprepared: bool,
}

impl Preparation {
    /// The meetings of today and tomorrow that have not ended, of all
    /// calendars that show, by start. It reads what is due.
    pub(crate) fn upcoming(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
    ) -> Vec<Upcoming> {
        self.refresh(ctx, client);
        calendar.refresh_calendar(ctx, client);
        let (clock, all) = self.entries(calendar);
        let last = clock.today().succ_opt().unwrap_or(clock.today());
        let mut rows: Vec<_> = agenda::visible(all)
            .into_iter()
            .filter(|entry| entry.current(clock.now) && !entry.whole(&clock))
            .filter_map(|entry| {
                let start = entry.row.start.filter(|start| clock.day(*start) <= last)?;
                Some(Upcoming {
                    key: UpcomingKey(entry.key),
                    title: entry.title,
                    start,
                    minutes: entry.row.minutes,
                    account: entry.account,
                    unprepared: entry.mark.is_none(),
                })
            })
            .collect();
        rows.sort_by_key(|row| row.start);
        rows
    }

    /// Opens it, so that the Calendar shows it.
    pub(crate) fn open_upcoming(
        &mut self,
        _ctx: &egui::Context,
        client: &mut Client,
        key: &UpcomingKey,
    ) {
        self.open_elsewhere(client, &key.0);
    }
}
