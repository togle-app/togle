//! Calendar changes that a phone reviewed. A phone gets the connected
//! calendars only with its own permission, and each change passes the same
//! checks as one from the window.
use super::{Host, digest, now};
use crate::reach_setup::{Peer, redacted};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use togle_session::planner::{
    Change, Keeper, PlannerResult,
    direct::DirectLink,
    phone::{
        DeviceMeetingChange, DeviceMeetingChanged, PhoneCalendar, PhoneCalendars, PhoneMeeting,
        PhoneTarget, calendar_number, saved_key,
    },
};

const CHANGED: &str = "This invitation changed. Reopen the meeting before editing.";
const ACCESS: &str = "Calendar access changed. Review the meeting again.";
const REFRESH: &str = "Refresh your meetings before continuing.";
/// How long a request from a phone stays good, in milliseconds.
const FRESH: u64 = 35_000;
/// How many events a phone gets.
const SHOWN: usize = 40;

struct Shared<'a> {
    key: String,
    title: &'a str,
    keeper: Keeper,
    start: i64,
    minutes: u32,
    change: Option<PhoneMeeting>,
}

fn row(shared: Shared<'_>, account: &str, zone: chrono_tz::Tz) -> Option<Value> {
    let start = chrono::DateTime::from_timestamp(shared.start, 0)?.with_timezone(&zone);
    let mut row = json!({
        "title": redacted(shared.title, 200),
        "source": format!("Calendar · {account}"),
        "calendar": calendar_number(shared.keeper),
        "key": shared.key,
        "day": start.date_naive().to_string(),
        "time": start.format("%-I:%M %p").to_string(),
        "minutes": shared.minutes,
        "start": shared.start,
        "when": start.format("%a, %b %-d · %H:%M %Z").to_string(),
    });
    if let Some(change) = shared.change {
        row["change"] = json!(change);
    }
    Some(row)
}

impl Host {
    /// Adds the saved meetings, the connected calendars and what a new meeting
    /// can go into.
    pub(in crate::server) fn add_phone_calendars(&mut self, report: &mut Value, grant: String) {
        self.settle_calendars();
        let view = self.planning.calendars.view();
        let zone = report["timezone"]
            .as_str()
            .and_then(|zone| zone.parse().ok());
        let zone = zone.unwrap_or(chrono_tz::UTC);
        let now = now();
        let mut calendars: Vec<_> = view
            .calendars
            .iter()
            .filter(|calendar| calendar.state.connected())
            .map(|calendar| PhoneCalendar {
                keeper: calendar.keeper,
                account: calendar
                    .account
                    .clone()
                    .unwrap_or_else(|| calendar.keeper.label().into()),
            })
            .collect();
        calendars.push(PhoneCalendar {
            keeper: Keeper::Togle,
            account: Keeper::Togle.label().into(),
        });
        let account = |keeper| calendars.iter().find(|one| one.keeper == keeper);
        let over = |start: i64, minutes: u32| start + i64::from(minutes) * 60 < now;
        let mut rows = report["items"].as_array().cloned().unwrap_or_default();
        let mut saved = Vec::new();
        for meeting in self.workspace.meetings() {
            saved.extend(meeting.direct.clone());
            // A meeting of a calendar that an agent reads is in the report
            // already, and changes in its own calendar.
            if meeting.cancelled || meeting.calendar.is_some() {
                continue;
            }
            let Some(start) = meeting.starts_at else {
                continue;
            };
            let keeper = meeting
                .direct
                .as_ref()
                .map_or(Keeper::Togle, |link| link.keeper);
            let minutes = meeting.length();
            let Some(calendar) = account(keeper).filter(|_| !over(start, minutes)) else {
                continue;
            };
            let event = meeting.direct.as_ref().and_then(|link| {
                let mut events = view.events.iter();
                events.find(|event| event.keeper == link.keeper && event.id == link.event)
            });
            let change = event
                .is_none_or(|event| !event.read_only)
                .then(|| PhoneMeeting {
                    target: PhoneTarget::Saved {
                        id: meeting.id,
                        version: meeting.version,
                    },
                    keeper,
                    guests: meeting.guests.clone(),
                    agenda: meeting.direct.is_none().then(|| meeting.agenda.clone()),
                    request: meeting.request.clone(),
                });
            let shared = Shared {
                key: saved_key(meeting.id),
                title: &meeting.title,
                keeper,
                start,
                minutes,
                change,
            };
            rows.extend(row(shared, &calendar.account, zone));
        }
        for event in &view.events {
            let link = DirectLink {
                keeper: event.keeper,
                event: event.id.clone(),
            };
            let Some(calendar) = account(event.keeper) else {
                continue;
            };
            if saved.contains(&link) || over(event.start, event.minutes) {
                continue;
            }
            let change = (!event.read_only).then(|| PhoneMeeting {
                target: PhoneTarget::Event {
                    link,
                    revision: event.revision.clone(),
                },
                keeper: event.keeper,
                guests: event.guests.clone(),
                agenda: None,
                request: None,
            });
            let shared = Shared {
                key: digest(&["phone", event.keeper.label(), &event.id]),
                title: &event.title,
                keeper: event.keeper,
                start: event.start,
                minutes: event.minutes,
                change,
            };
            rows.extend(row(shared, &calendar.account, zone));
        }
        rows.sort_by_key(|row| row["start"].as_i64());
        rows.truncate(SHOWN);
        report["items"] = Value::Array(rows);
        report["planner"] = json!(PhoneCalendars { grant, calendars });
    }

    /// Makes a change that a phone reviewed, or says what came of one.
    pub(in crate::server) fn device_meeting_change(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<DeviceMeetingChanged> {
        let at = request["at"]
            .as_u64()
            .context("Missing meeting request time")?;
        ensure!(
            peer.now.saturating_sub(at) <= FRESH && at <= peer.now.saturating_add(10_000),
            "The request expired. Review the meeting again."
        );
        let asked: DeviceMeetingChange =
            serde_json::from_value(request["request"].clone()).context(REFRESH)?;
        let permission = self
            .reach_setup
            .access
            .calendar_epoch(peer.book, peer.pass, folder)?;
        let phone = peer.pass.keys.device.clone();
        match asked {
            DeviceMeetingChange::Make {
                grant,
                target,
                draft,
                notify,
            } => {
                ensure!(permission == Some(grant), ACCESS);
                let id = request["n"].as_str().context(REFRESH)?;
                ensure!(
                    self.reach_setup
                        .access
                        .reserve_reply(peer.pass, id, at, peer.now)?,
                    "This review was sent already. Check the calendar."
                );
                self.settle_calendars();
                let draft = *draft;
                let change = match target {
                    None => Change::Create { draft },
                    Some(PhoneTarget::Saved { id, version }) => {
                        let meeting = self.workspace.meeting(id);
                        ensure!(meeting.is_ok_and(|one| one.version == version), CHANGED);
                        Change::Edit { id, version, draft }
                    }
                    Some(PhoneTarget::Event { link, revision }) => {
                        let found = self
                            .planning
                            .calendars
                            .event(link.keeper, &link.event)
                            .filter(|event| event.revision == revision)
                            .context(CHANGED)?;
                        let meeting = self.workspace.open_direct(link, &found)?;
                        Change::Edit {
                            id: meeting.id,
                            version: meeting.version,
                            draft,
                        }
                    }
                };
                match self.change_meeting(change, notify)? {
                    PlannerResult::Saved(Some(meeting)) => {
                        Ok(DeviceMeetingChanged::Saved(saved_key(meeting.id)))
                    }
                    PlannerResult::Working { ticket } => {
                        self.planning.phones.insert(ticket, phone);
                        Ok(DeviceMeetingChanged::Working(ticket))
                    }
                    _ => anyhow::bail!(REFRESH),
                }
            }
            DeviceMeetingChange::Outcome { grant, ticket } => {
                ensure!(permission == Some(grant), ACCESS);
                // A result is handed out once, so only the phone that asked
                // for the change may take it.
                ensure!(self.planning.phones.get(&ticket) == Some(&phone), REFRESH);
                self.settle_calendars();
                match self.planned(ticket)? {
                    PlannerResult::Pending => Ok(DeviceMeetingChanged::Pending),
                    PlannerResult::Saved(Some(meeting)) => {
                        self.planning.phones.remove(&ticket);
                        Ok(DeviceMeetingChanged::Saved(saved_key(meeting.id)))
                    }
                    _ => anyhow::bail!(REFRESH),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;
    use togle_native_reach::{BookData, DeviceKind, Roster};
    use togle_session::{WorkspaceView, planner::Draft};

    #[test]
    fn a_phone_changes_meetings_only_with_its_permission_and_the_version_it_saw() -> Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path().join("data");
        std::fs::create_dir(&root)?;
        std::fs::create_dir(home.path().join("Shared"))?;
        let shared = home.path().join("Shared").canonicalize()?;
        let mut host = Host::new(Workspace::open(&root)?, root)?;
        let fixture = include_str!("../../../../reach/tests/legacy-phone-fixture.json");
        let fixture: Value = serde_json::from_str(fixture)?;
        let at = fixture["now"].as_u64().context("time")?;
        let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
        let mut members = book.members.iter();
        let owner = members.find(|pass| Some(&pass.keys.device) == book.owner.as_ref());
        let keys = owner.context("owner")?.keys.clone();
        let book = Roster::open(keys, book, at)?;
        let mut devices = book.devices(at);
        let pass = devices
            .find(|pass| pass.role == DeviceKind::Phone)
            .context("phone")?;
        let peer = Peer {
            book: &book,
            pass,
            now: at,
            connection: "test",
        };
        let device = pass.keys.device.clone();
        let allow = |host: &mut Host, view, on| {
            let access = &mut host.reach_setup.access;
            access.set_project(&book, &device, shared.clone(), view, on, at)
        };
        let epoch = |host: &mut Host| {
            let access = &mut host.reach_setup.access;
            access.calendar_epoch(&book, pass, &shared)
        };
        let soon = now() + 86_400;
        let draft = |title: &str| {
            Box::new(Draft {
                title: title.into(),
                keeper: Keeper::Togle,
                start: Some(soon),
                minutes: 30,
                ..Draft::default()
            })
        };
        let mut sent = 0;
        let mut ask = |host: &mut Host, asked: &DeviceMeetingChange| {
            sent += 1;
            let note = json!({"n": format!("{sent:0>24}"), "at": at, "request": asked});
            host.device_meeting_change(&shared, &peer, &note)
        };
        let report = |host: &mut Host, grant: &str| {
            let mut report = json!({"items": [], "timezone": "UTC"});
            host.add_phone_calendars(&mut report, grant.into());
            report
        };

        // Sharing the calendar alone allows no changes.
        allow(&mut host, WorkspaceView::Calendar, true)?;
        assert_eq!(epoch(&mut host)?, None);
        let first = DeviceMeetingChange::Make {
            grant: "0".repeat(32),
            target: None,
            draft: draft("Plan the release"),
            notify: false,
        };
        let refused = ask(&mut host, &first).unwrap_err();
        assert_eq!(refused.to_string(), ACCESS);
        assert!(host.workspace.meetings().is_empty());

        allow(&mut host, WorkspaceView::CalendarChanges, true)?;
        let grant = epoch(&mut host)?.context("permission")?;
        let make = |target, title| DeviceMeetingChange::Make {
            grant: grant.clone(),
            target,
            draft: draft(title),
            notify: false,
        };
        let DeviceMeetingChanged::Saved(key) = ask(&mut host, &make(None, "Plan the release"))?
        else {
            panic!("not saved")
        };
        let rows = report(&mut host, &grant);
        assert_eq!(rows["planner"]["calendars"][0]["keeper"], "togle");
        assert_eq!(rows["items"][0]["key"], key.as_str());
        let change: PhoneMeeting = serde_json::from_value(rows["items"][0]["change"].clone())?;
        let seen = Some(change.target);
        let moved = ask(&mut host, &make(seen.clone(), "Plan the next release"))?;
        assert_eq!(moved, DeviceMeetingChanged::Saved(key));
        // Another review of the version from before the change.
        let late = ask(&mut host, &make(seen, "Old title")).unwrap_err();
        assert_eq!(late.to_string(), CHANGED);
        assert_eq!(host.workspace.meetings()[0].title, "Plan the next release");

        // A permission that was taken away and given again refuses old reviews.
        allow(&mut host, WorkspaceView::CalendarChanges, false)?;
        assert_eq!(epoch(&mut host)?, None);
        allow(&mut host, WorkspaceView::CalendarChanges, true)?;
        let old = ask(&mut host, &make(None, "Again")).unwrap_err();
        assert_eq!(old.to_string(), ACCESS);
        assert_eq!(host.workspace.meetings().len(), 1);
        Ok(())
    }
}
