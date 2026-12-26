//! What Google and Outlook say about an event, and the few fields that Togle sends them.
use anyhow::{Result, anyhow};
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, SecondsFormat, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use togle_session::collab::visible;
use togle_session::planner::direct::DirectEvent;
use togle_session::planner::{Draft, Keeper, LONGEST, MOST_GUESTS, SHORTEST, TITLE_LIMIT};

pub(super) const GOOGLE_FIELDS: &str = "id,etag,summary,start,end,attendees(email,self),attendeesOmitted,status,organizer(self),recurringEventId,originalStartTime,recurrence,htmlLink";
pub(super) const OUTLOOK_FIELDS: &str = "id,changeKey,subject,start,end,attendees,isCancelled,isAllDay,isOrganizer,type,seriesMasterId,originalStart,webLink";

/// An event with the number that its provider knows it by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stored {
    pub event: DirectEvent,
    pub remote: String,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// Seconds since 1970. Outlook leaves the zone out when it is UTC, and a whole day begins at midnight here.
fn time(keeper: Keeper, value: &Value) -> Option<f64> {
    let at = text(value, "dateTime");
    if at.is_empty() {
        let day: NaiveDate = text(value, "date").parse().ok()?;
        let day = crate::workspace::zone()
            .from_local_datetime(&day.and_time(NaiveTime::MIN))
            .earliest()?;
        return Some(day.timestamp() as f64);
    }
    if let Ok(at) = DateTime::parse_from_rfc3339(at) {
        return Some(at.timestamp_millis() as f64 / 1_000.);
    }
    let zone = text(value, "timeZone");
    if keeper != Keeper::Outlook || !(zone.is_empty() || zone == "UTC") {
        return None;
    }
    let at = NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Some(at.and_utc().timestamp_millis() as f64 / 1_000.)
}

/// An event that Togle can show, or nothing for a cancelled or unreadable one.
pub(super) fn read(keeper: Keeper, row: &Value) -> Option<Stored> {
    let google = keeper == Keeper::Google;
    let remote = text(row, "id");
    let revision = if google {
        text(row, "etag")
    } else {
        row["@odata.etag"]
            .as_str()
            .unwrap_or_else(|| text(row, "changeKey"))
    };
    if remote.is_empty()
        || remote.len() > 1_200
        || revision.is_empty()
        || revision.contains(['\r', '\n'])
        || row["status"] == "cancelled"
        || row["isCancelled"] == true
    {
        return None;
    }
    let start = time(keeper, &row["start"])?;
    let minutes = ((time(keeper, &row["end"])? - start) / 60.).round();
    if minutes < 1. {
        return None;
    }
    let title = text(row, if google { "summary" } else { "subject" });
    // An agent would read signs that nobody sees.
    let title: String = visible(&title.replace(['\t', '\r'], " "))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|letter| !letter.is_control())
        .take(TITLE_LIMIT)
        .collect();
    let people: Vec<_> = row["attendees"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|person| person["self"] != true)
        .collect();
    let mut guests: Vec<String> = people
        .iter()
        .map(|person| {
            if google {
                text(person, "email")
            } else {
                text(&person["emailAddress"], "address")
            }
        })
        .filter(|address| !address.is_empty())
        .map(str::to_owned)
        .collect();
    let complete = guests.len() == people.len() && guests.len() <= MOST_GUESTS;
    guests.truncate(MOST_GUESTS);
    // A moved occurrence can get another number from its provider. The series and the time it was planned for stay.
    let series = text(
        row,
        if google {
            "recurringEventId"
        } else {
            "seriesMasterId"
        },
    );
    let planned = if google {
        time(keeper, &row["originalStartTime"])
    } else {
        DateTime::parse_from_rfc3339(text(row, "originalStart"))
            .ok()
            .map(|at| at.timestamp() as f64)
    };
    let id = match planned.filter(|_| !series.is_empty()) {
        Some(planned) => format!("{keeper:?}\n{series}\n{planned}"),
        None => format!("{keeper:?}\n{remote}"),
    };
    let own = if google {
        row["organizer"]["self"] == true
            && row["recurrence"].is_null()
            && series.is_empty()
            && row["attendeesOmitted"] != true
            && row["start"]["date"].is_null()
    } else {
        row["isOrganizer"] == true && row["type"] == "singleInstance" && row["isAllDay"] != true
    };
    let sized = (f64::from(SHORTEST)..=f64::from(LONGEST)).contains(&minutes);
    Some(Stored {
        event: DirectEvent {
            id: format!("{:x}", Sha256::digest(id))[..32].to_owned(),
            keeper,
            revision: revision.to_owned(),
            title: if title.is_empty() {
                "Untitled meeting".into()
            } else {
                title
            },
            start: start as i64,
            minutes: minutes as u32,
            guests,
            read_only: !(own && complete && sized),
        },
        remote: remote.to_owned(),
    })
}

/// What the provider is told. Notes, sources and answers have no place here. The guest list is left out while it stays
/// the same, because sending it again would reset the replies.
pub(super) fn payload(draft: &Draft, request: &str, before: Option<&DirectEvent>) -> Result<Value> {
    let at = |seconds: i64| {
        DateTime::from_timestamp(seconds, 0)
            .map(|at| at.to_rfc3339_opts(SecondsFormat::Millis, true))
            .ok_or_else(|| anyhow!("Choose a date and time."))
    };
    let start = draft
        .start
        .ok_or_else(|| anyhow!("Choose a date and time."))?;
    let (start, end) = (at(start)?, at(start + i64::from(draft.minutes) * 60)?);
    let sorted = |guests: &[String]| {
        let mut guests = guests.to_vec();
        guests.sort();
        guests
    };
    let invites = match before {
        Some(before) => sorted(&before.guests) != sorted(&draft.guests),
        None => !draft.guests.is_empty(),
    };
    let mut data = if draft.keeper == Keeper::Google {
        json!({"summary": draft.title, "start": {"dateTime": start}, "end": {"dateTime": end}})
    } else {
        let utc = |at: &str| json!({"dateTime": at.trim_end_matches('Z'), "timeZone": "UTC"});
        json!({"subject": draft.title, "start": utc(&start), "end": utc(&end)})
    };
    if draft.keeper == Keeper::Google {
        if before.is_none() {
            data["id"] = json!(format!("geni{request}"));
        }
        if invites {
            data["attendees"] = draft
                .guests
                .iter()
                .map(|email| json!({"email": email}))
                .collect();
        }
        // Togle reads no descriptions, so it writes one only on a new event.
        // A change would overwrite what someone else put there.
        if before.is_none()
            && let Some(agenda) = draft.agenda.as_ref().filter(|text| !text.is_empty())
        {
            data["description"] = json!(agenda);
        }
    } else {
        if before.is_none() {
            data["transactionId"] = json!(request);
        }
        if invites {
            data["attendees"] = draft
                .guests
                .iter()
                .map(|address| json!({"emailAddress": {"address": address}, "type": "required"}))
                .collect();
        }
        // A later change would also drop the join link of an online meeting.
        if before.is_none()
            && let Some(agenda) = draft.agenda.as_ref().filter(|text| !text.is_empty())
        {
            data["body"] = json!({"contentType": "text", "content": agenda});
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_that_togle_must_not_change_are_read_only() {
        let google = json!({"id": "a", "etag": "1", "summary": "  Weekly \n review ",
            "start": {"dateTime": "2026-12-23T09:00:00+02:00"}, "end": {"dateTime": "2026-12-23T07:45:00Z"},
            "organizer": {"self": true}, "attendees": [{"email": "me@example.com", "self": true}, {"email": "dana@example.com"}]});
        let row = read(Keeper::Google, &google).unwrap().event;
        assert_eq!((row.title.as_str(), row.minutes), ("Weekly review", 45));
        let mut hides = google.clone();
        hides["summary"] = json!("Weekly\u{202e}\u{e0041}\treview");
        let hides = read(Keeper::Google, &hides).unwrap().event;
        assert_eq!(hides.title, "Weekly review");
        assert_eq!(row.start, 1_798_009_200);
        assert_eq!(row.guests, ["dana@example.com"]);
        assert!(!row.read_only);
        let with = |key: &str, value: Value| {
            let mut row = google.clone();
            row[key] = value;
            read(Keeper::Google, &row)
        };
        assert!(with("status", json!("cancelled")).is_none());
        assert!(with("etag", json!("1\r\nInjected: yes")).is_none());
        for (key, value) in [
            ("organizer", json!({"email": "dana@example.com"})),
            ("recurringEventId", json!("series")),
            ("attendeesOmitted", json!(true)),
            ("end", json!({"dateTime": "2026-12-25T09:00:00Z"})),
            ("attendees", json!([{"displayName": "No address"}])),
        ] {
            assert!(with(key, value).unwrap().event.read_only, "{key}");
        }

        let outlook = json!({"id": "a", "changeKey": "1", "subject": "", "type": "singleInstance", "isOrganizer": true,
            "start": {"dateTime": "2026-12-23T09:00:00.0000000", "timeZone": "UTC"},
            "end": {"dateTime": "2026-12-23T09:30:00.0000000", "timeZone": "UTC"}});
        let row = read(Keeper::Outlook, &outlook).unwrap().event;
        assert_eq!(
            (row.title.as_str(), row.start, row.minutes),
            ("Untitled meeting", 1_798_016_400, 30)
        );
        assert!(!row.read_only);
        let with = |key: &str, value: Value| {
            let mut row = outlook.clone();
            row[key] = value;
            read(Keeper::Outlook, &row)
        };
        assert!(with("isCancelled", json!(true)).is_none());
        assert!(
            with(
                "start",
                json!({"dateTime": "2026-12-23T08:00:00", "timeZone": "Pacific Standard Time"})
            )
            .is_none()
        );
        assert!(with("type", json!("occurrence")).unwrap().event.read_only);
        assert!(with("isOrganizer", json!(false)).unwrap().event.read_only);
    }

    #[test]
    fn a_moved_occurrence_stays_the_same_event() {
        let row = |id: &str, planned: &str, start: &str| {
            let row = json!({"id": id, "etag": "1", "start": {"dateTime": start}, "end": {"dateTime": "2026-12-23T12:00:00Z"},
                "recurringEventId": "series", "originalStartTime": {"dateTime": planned}});
            read(Keeper::Google, &row).unwrap().event.id
        };
        let before = row("a_1", "2026-12-23T09:00:00Z", "2026-12-23T09:00:00Z");
        let moved = row("a_2", "2026-12-23T10:00:00+01:00", "2026-12-23T11:00:00Z");
        let other = row("a_3", "2026-12-22T09:00:00Z", "2026-12-23T09:00:00Z");
        assert_eq!(before, moved);
        assert_ne!(before, other);
    }

    #[test]
    fn a_payload_holds_the_schedule_and_nothing_else() -> Result<()> {
        let mut draft = Draft {
            title: "Review".into(),
            keeper: Keeper::Google,
            start: Some(1_798_009_200),
            minutes: 45,
            guests: Vec::new(),
            ..Draft::default()
        };
        assert_eq!(
            payload(&draft, "ab", None)?,
            json!({"id": "geniab", "summary": "Review", "start": {"dateTime": "2026-12-23T07:00:00.000Z"},
                "end": {"dateTime": "2026-12-23T07:45:00.000Z"}})
        );
        // An agenda goes with a new event and stays out of a later change.
        draft.agenda = Some("Bring the numbers".into());
        assert_eq!(
            payload(&draft, "ab", None)?["description"],
            "Bring the numbers"
        );
        let before = DirectEvent {
            id: "a".into(),
            keeper: Keeper::Google,
            revision: "1".into(),
            title: "Review".into(),
            start: 1_798_009_200,
            minutes: 45,
            guests: Vec::new(),
            read_only: false,
        };
        assert!(
            payload(&draft, "ab", Some(&before))?
                .get("description")
                .is_none()
        );
        draft.agenda = None;
        draft.keeper = Keeper::Outlook;
        draft.guests = vec!["dana@example.com".into()];
        assert_eq!(
            payload(&draft, "ab", None)?,
            json!({"transactionId": "ab", "subject": "Review",
                "start": {"dateTime": "2026-12-23T07:00:00.000", "timeZone": "UTC"},
                "end": {"dateTime": "2026-12-23T07:45:00.000", "timeZone": "UTC"},
                "attendees": [{"emailAddress": {"address": "dana@example.com"}, "type": "required"}]})
        );
        draft.start = None;
        assert!(payload(&draft, "ab", None).is_err());
        Ok(())
    }
}
