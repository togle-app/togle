//! The desktop uses the same calendar clock and row grouping at every width.
//! A click is always resolved to one of the current, visible owners.
use super::{Calendars, Clock, Entry, Key, Owner, Tint, busy, detail, entries, groups, visible};
use chrono::NaiveDate;
use eframe::egui::{self, Ui};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::meetings::{AgendaEvent, AgendaList, AgendaState};
use togle_session::{
    Action, Meeting, Reply,
    planner::{PlannerCommand, PlannerResult},
};

#[derive(Default)]
pub(in crate::meetings) struct Browser {
    state: AgendaState,
    day: Option<NaiveDate>,
    choosing: Option<Vec<Owner>>,
    search: Option<Search>,
    header: Option<(u64, String, Tint)>,
}

struct Search {
    query: String,
    generation: u64,
    when: Instant,
    found: Option<Vec<u64>>,
}

/// The agenda only asks for matching local IDs. Private meeting text never
/// enters a calendar report or a request to a paired computer.
impl Browser {
    pub(in crate::meetings) fn refresh_search(&mut self, ctx: &egui::Context, client: &mut Client) {
        let query = self.state.query();
        if query.is_empty() || !client.supports_meeting_planner() {
            self.search = None;
            return;
        }
        let generation = client.generation();
        let pause = Duration::from_millis(180);
        if self
            .search
            .as_ref()
            .is_none_or(|s| s.generation != generation || s.query != query)
        {
            self.search = Some(Search {
                query: query.into(),
                generation,
                when: Instant::now() + pause,
                found: None,
            });
        }
        let Some(search) = self.search.as_mut() else {
            return;
        };
        let now = Instant::now();
        if now < search.when {
            ctx.request_repaint_after(search.when.duration_since(now));
            return;
        }
        let command = PlannerCommand::Find {
            query: search.query.clone(),
        };
        search.found = match client.call(Action::Planner { command }) {
            Ok(Reply::Planner(PlannerResult::Found(ids))) => Some(ids),
            _ => None,
        };
        search.when = now + Duration::from_secs(3);
    }

    /// The calendar, the day and the guests of the open meeting.
    pub(in crate::meetings) fn summary(&self, id: u64) -> Option<(&str, Tint)> {
        self.header
            .as_ref()
            .filter(|(meeting, ..)| *meeting == id)
            .map(|(_, text, tint)| (text.as_str(), *tint))
    }

    pub(in crate::meetings) fn prepare(
        &mut self,
        meetings: &[Meeting],
        calendars: &Calendars<'_>,
        selected: Option<u64>,
    ) -> Vec<Entry> {
        let found = self
            .search
            .as_ref()
            .filter(|s| s.query == self.state.query())
            .and_then(|s| Some((s.query.as_str(), s.found.as_deref()?)));
        let all = entries(meetings, calendars, &[], None, found);
        self.header = selected.and_then(|id| {
            let row = all.iter().find(|row| row.saved() == Some(id))?;
            let mut text = detail(row, &calendars.clock);
            match row.guests.len() {
                0 => {}
                1 => text.push_str(" · 1 guest"),
                count => text.push_str(&format!(" · {count} guests")),
            }
            if let Some(note) = row.elsewhere {
                text.push_str(" · ");
                text.push_str(note);
            }
            Some((id, text, row.tint))
        });
        visible(all)
    }

    pub(in crate::meetings) fn show(
        &mut self,
        ui: &mut Ui,
        rows: &[Entry],
        calendars: &Calendars<'_>,
        selected: Option<&Key>,
        above: impl FnOnce(&mut Ui),
    ) -> Option<AgendaEvent<Key>> {
        let clock = calendars.clock;
        let today = clock.today();
        let day = self.day.unwrap_or(today);
        let visible: Vec<_> = rows.iter().collect();
        let groups = groups(&visible, day, self.state.query(), &clock);
        let selected = rows
            .iter()
            .find(|row| row.owners.iter().any(|owner| Some(&owner.key) == selected))
            .map(|row| &row.key);
        let marked = busy(rows);
        let direct = calendars.direct.iter().filter(|c| c.state.connected());
        let mut tints = Vec::new();
        if !calendars.hides_local() {
            tints.push(Tint::Togle);
        }
        tints.extend(
            direct
                .clone()
                .filter(|c| !calendars.hides_direct(c.keeper))
                .map(|c| Tint::from(c.keeper)),
        );
        if calendars.agents.iter().any(|c| !c.hidden)
            || calendars
                .shared
                .iter()
                .any(|row| !calendars.hides_shared(row))
        {
            tints.push(Tint::Agent);
        }
        let connected = !rows.is_empty()
            || !calendars.agents.is_empty()
            || !calendars.shared.is_empty()
            || direct.count() > 0;
        let notice = calendars
            .direct
            .iter()
            .find(|c| c.problem.is_some() && !calendars.hides_direct(c.keeper))
            .map(|_| "A calendar could not sync. Review Calendars.");
        let list = AgendaList {
            day,
            today,
            busy: &|date| {
                marked
                    .iter()
                    .any(|slot| clock.day(slot.start) <= date && date <= clock.day(slot.end() - 1))
            },
            groups: &groups,
            selected,
            notice,
            calendars: &tints,
            connected,
            ready: true,
            live: false,
            records: false,
            calls: None,
        };
        let mut pane =
            ui.new_child(egui::UiBuilder::new().max_rect(ui.available_rect_before_wrap()));
        let event = list.show_with(&mut pane, &mut self.state, above);
        if self.choosing.is_some() {
            return self.pick_owner(ui.ctx(), rows).map(AgendaEvent::Open);
        }
        match event? {
            AgendaEvent::Day(chosen) => {
                self.day = (chosen != today).then_some(chosen);
                None
            }
            AgendaEvent::Open(key) => {
                let entry = rows.iter().find(|row| row.key == key)?;
                if entry.owners.len() == 1 {
                    return Some(AgendaEvent::Open(key));
                }
                self.choosing = Some(entry.owners.clone());
                ui.ctx().request_repaint();
                None
            }
            event => Some(event),
        }
    }

    /// A disappearing device, changed grant or hidden calendar closes the
    /// choice. It can never turn an old tap into a request to a different host.
    fn pick_owner(&mut self, ctx: &egui::Context, rows: &[Entry]) -> Option<Key> {
        let owners = self.choosing.take()?;
        let entry = rows.iter().find(|row| row.owners == owners)?;
        let modal = egui::Modal::new(egui::Id::new("agenda-owner")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 52.).clamp(130., 320.));
            ui.heading("Choose a calendar");
            ui.label(&entry.title);
            let mut chosen = None;
            egui::ScrollArea::vertical()
                .max_height(ctx.content_rect().height() * 0.48)
                .show(ui, |ui| {
                    for owner in &owners {
                        if ui.button(&owner.label).clicked() {
                            chosen = Some(owner.key.clone());
                        }
                    }
                });
            (chosen, ui.button("Cancel").clicked())
        });
        if modal.inner.0.is_none() && !modal.inner.1 && !modal.should_close() {
            self.choosing = Some(owners);
        }
        modal.inner.0
    }

    /// Only an existing local record may open by default. Opening a calendar
    /// event can create a private record, and needs an explicit click.
    pub(in crate::meetings) fn initial(&self, rows: &[Entry], clock: Clock) -> Option<u64> {
        if self.day.is_some() || self.state.search.is_some() || self.choosing.is_some() {
            return None;
        }
        rows.iter()
            .filter(|row| {
                row.current(clock.now) && row.owners.len() == 1 && row.row.on(clock.today(), &clock)
            })
            .min_by_key(|row| row.row.start)
            .and_then(Entry::saved)
    }
}
