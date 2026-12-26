//! A pretend Google and Outlook on this computer. Nothing here reaches a real calendar.
use super::sign_in::tests::return_to;
use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: String,
    pub body: Value,
}

#[derive(Default)]
pub(crate) struct Service {
    pub events: Vec<Value>,
    pub asked: Vec<Asked>,
    /// Who the sign-in belongs to.
    pub subject: String,
    /// Splits the list after this many events.
    pub page: Option<usize>,
    /// Answers the next change with this status.
    pub refuse: Option<u16>,
    tokens: u64,
}

pub(crate) struct Pretend {
    pub base: String,
    pub google: Arc<Mutex<Service>>,
    pub outlook: Arc<Mutex<Service>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Pretend {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

pub(crate) fn iso(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub(crate) fn event(keeper: Keeper, id: &str, title: &str, start: i64, guests: &[&str]) -> Value {
    let (start, end) = (iso(start), iso(start + 1_800));
    if keeper == Keeper::Google {
        json!({
            "id": id, "etag": "\"1\"", "status": "confirmed", "summary": title,
            "start": {"dateTime": start}, "end": {"dateTime": end},
            "organizer": {"self": true},
            "attendees": guests.iter().map(|email| json!({"email": email})).collect::<Vec<_>>(),
        })
    } else {
        let utc = |at: &str| json!({"dateTime": at.trim_end_matches('Z'), "timeZone": "UTC"});
        json!({
            "id": id, "@odata.etag": "W/\"1\"", "subject": title, "start": utc(&start), "end": utc(&end),
            "isOrganizer": true, "isAllDay": false, "isCancelled": false, "type": "singleInstance",
            "attendees": guests.iter()
                .map(|address| json!({"emailAddress": {"address": address}})).collect::<Vec<_>>(),
        })
    }
}

impl Service {
    fn answer(&mut self, keeper: Keeper, base: &str, asked: &Asked) -> (u16, Value) {
        let google = keeper == Keeper::Google;
        let revision = if google { "etag" } else { "@odata.etag" };
        let path = asked.path.as_str();
        if path == "/token" {
            self.tokens += 1;
            return (
                200,
                json!({"access_token": format!("access-{}", self.tokens), "expires_in": 3600,
                    "refresh_token": format!("refresh-{}", self.tokens)}),
            );
        }
        if path == "/profile" {
            return (
                200,
                json!({"sub": self.subject, "email": "me@example.com", "email_verified": true,
                    "id": self.subject, "userPrincipalName": "me@example.com"}),
            );
        }
        if asked.method == "GET" && matches!(path, "/events" | "/calendar/calendarView") {
            let from =
                usize::from(asked.query.contains("pageToken=") || asked.query.contains("skip="));
            let size = self.page.unwrap_or(self.events.len().max(1));
            let rows: Vec<_> = self
                .events
                .iter()
                .skip(from * size)
                .take(size)
                .cloned()
                .collect();
            let more = from == 0 && self.events.len() > size;
            return (
                200,
                if google {
                    json!({"items": rows, "nextPageToken": more.then_some("two/2")})
                } else {
                    json!({"value": rows, "@odata.nextLink":
                        more.then(|| format!("{base}/outlook/calendar/calendarView?skip=1"))})
                },
            );
        }
        if asked.method != "GET"
            && let Some(status) = self.refuse.take()
        {
            return (status, json!({}));
        }
        if asked.method == "POST" && path == "/events" {
            let mut made = asked.body.clone();
            if !google {
                made["id"] = json!(format!("made-{}", self.events.len()));
                made["type"] = json!("singleInstance");
                made["isOrganizer"] = json!(true);
            }
            made["organizer"] = json!({"self": true});
            made[revision] = json!("\"1\"");
            self.events.push(made.clone());
            return (200, made);
        }
        let id = path.strip_prefix("/events/").unwrap_or_default();
        let Some(at) = self.events.iter().position(|row| row["id"] == id) else {
            return (404, json!({}));
        };
        match asked.method.as_str() {
            "PATCH" => {
                let row = &mut self.events[at];
                for (key, value) in asked.body.as_object().unwrap() {
                    row[key] = value.clone();
                }
                row[revision] = json!("\"changed\"");
                (200, row.clone())
            }
            "DELETE" => {
                self.events.remove(at);
                (204, Value::Null)
            }
            _ => (200, self.events[at].clone()),
        }
    }
}

impl Pretend {
    pub fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let service = || {
            Arc::new(Mutex::new(Service {
                subject: "person".into(),
                ..Default::default()
            }))
        };
        let pretend = Self {
            base: base.clone(),
            google: service(),
            outlook: service(),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let (google, outlook, stop) = (
            Arc::clone(&pretend.google),
            Arc::clone(&pretend.outlook),
            Arc::clone(&pretend.stop),
        );
        std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(3));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    if reader.read_line(&mut head).unwrap_or(0) == 0 {
                        break;
                    }
                }
                let length = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let mut first = head.split(' ');
                let method = first.next().unwrap_or_default().to_owned();
                let target = first.next().unwrap_or_default().to_owned();
                let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                let (keeper, path) = match path.strip_prefix("/google") {
                    Some(path) => (Keeper::Google, path),
                    None => (
                        Keeper::Outlook,
                        path.strip_prefix("/outlook").unwrap_or_default(),
                    ),
                };
                let asked = Asked {
                    method,
                    path: path.to_owned(),
                    query: query.to_owned(),
                    headers: head.clone(),
                    body: serde_json::from_slice(&body).unwrap_or_else(|_| {
                        Value::String(String::from_utf8_lossy(&body).into_owned())
                    }),
                };
                let service = if keeper == Keeper::Google {
                    &google
                } else {
                    &outlook
                };
                let mut service = service.lock().unwrap();
                let (status, answer) = service.answer(keeper, &base, &asked);
                service.asked.push(asked);
                let text = if status == 204 {
                    String::new()
                } else {
                    answer.to_string()
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} Pretend\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
                    text.len()
                );
            }
        });
        pretend
    }

    pub fn service(&self, keeper: Keeper) -> std::sync::MutexGuard<'_, Service> {
        if keeper == Keeper::Google {
            self.google.lock().unwrap()
        } else {
            self.outlook.lock().unwrap()
        }
    }

    /// The requests with this method, oldest first.
    pub fn asked(&self, keeper: Keeper, method: &str) -> Vec<Asked> {
        self.service(keeper)
            .asked
            .iter()
            .filter(|asked| asked.method == method && asked.path != "/token")
            .cloned()
            .collect()
    }
}

impl Calendars {
    pub fn fixture(root: &Path, base: &str) -> Self {
        Self {
            sealer: Some(Sealer::fixture()),
            endpoints: |keeper, base| {
                let name = if keeper == Keeper::Google {
                    "google"
                } else {
                    "outlook"
                };
                let base = format!("{base}/{name}");
                Endpoints {
                    authorize: format!("{base}/authorize"),
                    token: format!("{base}/token"),
                    profile: format!("{base}/profile"),
                    events: format!("{base}/events"),
                    view: if keeper == Keeper::Google {
                        format!("{base}/events")
                    } else {
                        format!("{base}/calendar/calendarView")
                    },
                    ..Endpoints::of(keeper)
                }
            },
            base: base.to_owned(),
            // Tests ask for a check when they want one.
            next_sync: Some(Instant::now() + SYNC_EVERY),
            ..Self::new(root)
        }
    }

    /// Everything that finishes until no request is running.
    pub fn settle(&mut self) -> Vec<Finished> {
        let until = Instant::now() + Duration::from_secs(30);
        let mut finished = self.take();
        while self.rows.values().any(|row| row.running.is_some()) {
            assert!(
                Instant::now() < until,
                "the pretend calendar never answered"
            );
            std::thread::sleep(Duration::from_millis(3));
            finished.extend(self.take());
        }
        finished
    }

    /// Signs in the way a browser does.
    pub fn sign_in(&mut self, keeper: Keeper) -> Vec<Finished> {
        let client = if keeper == Keeper::Google {
            "fixture.apps.googleusercontent.com"
        } else {
            "00000000-0000-4000-8000-000000000000"
        };
        let url = self.connect(keeper, client, None).unwrap();
        assert!(return_to(&url, None, "code=fixture").starts_with("HTTP/1.1 200"));
        self.settle()
    }

    fn problem(&mut self, keeper: Keeper) -> Option<String> {
        self.view()
            .calendars
            .into_iter()
            .find(|row| row.keeper == keeper)
            .unwrap()
            .problem
    }
}

pub(crate) fn soon() -> i64 {
    crate::workspace::now() / 60 * 60 + 7_200
}

fn draft(keeper: Keeper, title: &str, start: i64, guests: &[&str]) -> Draft {
    Draft {
        title: title.into(),
        keeper,
        start: Some(start),
        minutes: 30,
        guests: guests.iter().map(|&guest| guest.to_owned()).collect(),
        ..Draft::default()
    }
}

#[test]
fn both_calendars_sign_in_list_and_change_only_what_was_reviewed() -> Result<()> {
    for keeper in Keeper::DIRECT {
        let pretend = Pretend::start();
        let root = tempfile::tempdir()?;
        let start = soon();
        pretend.service(keeper).events = vec![
            event(keeper, "first", "Review", start, &["dana@example.com"]),
            event(keeper, "second", "Lunch", start + 7_200, &[]),
        ];
        pretend.service(keeper).page = Some(1);
        let mut desk = Calendars::fixture(root.path(), &pretend.base);
        let done = desk.sign_in(keeper);
        assert!(
            matches!(
                &done[..],
                [Finished::Listed {
                    checked: Some(_),
                    ..
                }]
            ),
            "{done:?}"
        );
        let view = desk.view();
        let info = view
            .calendars
            .iter()
            .find(|row| row.keeper == keeper)
            .unwrap();
        assert_eq!(info.state, DirectState::Connected);
        assert_eq!(info.account.as_deref(), Some("me@example.com"));
        assert_eq!(view.events.len(), 2, "both pages are read");
        let first = view.events[0].clone();
        assert_eq!(
            (first.title.as_str(), first.minutes, first.start),
            ("Review", 30, start)
        );

        // The same guests are not sent again, because that would reset their answers.
        let moved = draft(keeper, "Review", start + 600, &["dana@example.com"]);
        let ticket = desk.write(moved, Some(&first.id), Some(7))?;
        let done = desk.settle();
        assert!(
            matches!(&done[..], [Finished::Saved { ticket: saved, meeting: Some(7), event }]
                if *saved == ticket && event.start == start + 600 && event.id == first.id),
            "{done:?}"
        );
        let sent = pretend.asked(keeper, "PATCH").pop().unwrap();
        assert!(
            sent.headers.to_lowercase().contains("if-match: "),
            "{}",
            sent.headers
        );
        let mut fields: Vec<_> = sent.body.as_object().unwrap().keys().cloned().collect();
        fields.sort();
        let title = if keeper == Keeper::Google {
            "summary"
        } else {
            "subject"
        };
        let mut expected = vec!["end".to_owned(), "start".into(), title.into()];
        expected.sort();
        assert_eq!(fields, expected);

        let ticket = desk.write(
            draft(keeper, "Kick-off", start + 9_000, &["lee@example.com"]),
            None,
            None,
        )?;
        let done = desk.settle();
        assert!(
            matches!(&done[..], [Finished::Saved { ticket: saved, meeting: None, event }]
                if *saved == ticket && event.guests == ["lee@example.com"]),
            "{done:?}"
        );
        let made = pretend.asked(keeper, "POST").pop().unwrap();
        if keeper == Keeper::Google {
            assert!(made.query.contains("sendUpdates=all"));
            assert!(made.body["id"].as_str().unwrap().starts_with("geni"));
        } else {
            let request = made.body["transactionId"].as_str().unwrap();
            assert!(request.len() == 32 && request.bytes().all(|byte| byte.is_ascii_hexdigit()));
        }

        desk.remove(keeper, &first.id, 7)?;
        let done = desk.settle();
        assert!(
            matches!(&done[..], [Finished::Removed { meeting: 7, .. }]),
            "{done:?}"
        );
        assert_eq!(pretend.service(keeper).events.len(), 2);
        assert_eq!(desk.view().events.len(), 2);
    }
    Ok(())
}

#[test]
fn a_change_there_stops_the_change_here() -> Result<()> {
    let pretend = Pretend::start();
    let root = tempfile::tempdir()?;
    let start = soon();
    pretend.service(Keeper::Google).events =
        vec![event(Keeper::Google, "first", "Review", start, &[])];
    let mut desk = Calendars::fixture(root.path(), &pretend.base);
    desk.sign_in(Keeper::Google);
    let first = desk.view().events[0].clone();
    // Someone edits it in the calendar after the person reviewed it here.
    pretend.service(Keeper::Google).events[0]["etag"] = json!("\"2\"");
    desk.write(
        draft(Keeper::Google, "Mine", start, &[]),
        Some(&first.id),
        Some(1),
    )?;
    let done = desk.settle();
    assert!(
        matches!(&done[..], [Finished::Failed { problem, .. }]
            if problem.contains("changed in its original calendar")),
        "{done:?}"
    );
    assert!(pretend.asked(Keeper::Google, "PATCH").is_empty());
    assert_eq!(
        pretend.service(Keeper::Google).events[0]["summary"],
        "Review"
    );

    // A change between the look and the request is refused by the service itself.
    desk.sync(Keeper::Google)?;
    desk.settle();
    for (status, words) in [
        (412, "Refresh and review it again"),
        (403, "calendar permissions"),
        (500, "didn’t confirm this request"),
    ] {
        pretend.service(Keeper::Google).refuse = Some(status);
        desk.remove(Keeper::Google, &first.id, 1)?;
        let done = desk.settle();
        assert!(
            matches!(&done[..], [Finished::Failed { problem, .. }] if problem.contains(words)),
            "{status}: {done:?}"
        );
    }
    assert_eq!(desk.view().events.len(), 1);
    // An expired token is replaced once, and the change goes through.
    pretend.service(Keeper::Google).refuse = Some(401);
    desk.remove(Keeper::Google, &first.id, 1)?;
    assert!(matches!(&desk.settle()[..], [Finished::Removed { .. }]));
    Ok(())
}

#[test]
fn a_sign_in_is_sealed_survives_a_restart_and_leaves_nothing_behind() -> Result<()> {
    let pretend = Pretend::start();
    let root = tempfile::tempdir()?;
    pretend.service(Keeper::Outlook).events = vec![event(
        Keeper::Outlook,
        "first",
        "Private title",
        soon(),
        &[],
    )];
    let mut desk = Calendars::fixture(root.path(), &pretend.base);
    desk.sign_in(Keeper::Outlook);
    let binding = desk.binding(Keeper::Outlook).unwrap();
    let file = std::fs::read(root.path().join(FILE))?;
    for secret in ["refresh-1", "access-1", "me@example.com", "Private title"] {
        assert!(
            !file
                .windows(secret.len())
                .any(|part| part == secret.as_bytes()),
            "{secret} is readable"
        );
    }
    drop(desk);

    let mut desk = Calendars::fixture(root.path(), &pretend.base);
    assert_eq!(desk.view().events.len(), 1);
    assert_eq!(desk.binding(Keeper::Outlook), Some(binding));
    desk.sync(Keeper::Outlook)?;
    assert_eq!(desk.view().calendars[1].state, DirectState::Syncing);
    assert!(desk.sync(Keeper::Outlook).is_err(), "one request at a time");
    desk.settle();
    assert_eq!(desk.problem(Keeper::Outlook), None);

    // The refresh token suddenly belongs to someone else.
    drop(desk);
    pretend.service(Keeper::Outlook).subject = "another person".into();
    let mut desk = Calendars::fixture(root.path(), &pretend.base);
    desk.sync(Keeper::Outlook)?;
    assert!(desk.settle().is_empty());
    assert!(
        desk.problem(Keeper::Outlook)
            .unwrap()
            .contains("account changed")
    );
    assert_eq!(desk.view().events.len(), 1);

    desk.disconnect(Keeper::Outlook)?;
    assert!(!root.path().join(FILE).exists());
    assert!(desk.view().events.is_empty());
    assert!(desk.sync(Keeper::Outlook).is_err());
    Ok(())
}

#[test]
fn a_sign_in_can_be_cancelled_and_needs_a_real_client() -> Result<()> {
    let pretend = Pretend::start();
    let root = tempfile::tempdir()?;
    let mut desk = Calendars::fixture(root.path(), &pretend.base);
    for (keeper, wrong) in [
        (Keeper::Google, "https://example.com"),
        (Keeper::Google, ".apps.googleusercontent.com"),
        (Keeper::Outlook, "not-a-client"),
        (Keeper::Outlook, "fixture.apps.googleusercontent.com"),
    ] {
        let refused = desk.connect(keeper, wrong, None);
        assert!(refused.unwrap_err().to_string().contains("client ID"));
    }
    let client = "fixture.apps.googleusercontent.com";
    desk.connect(Keeper::Google, client, None)?;
    assert_eq!(desk.view().calendars[0].state, DirectState::SigningIn);
    assert!(desk.busy());
    assert!(desk.connect(Keeper::Google, client, None).is_err());
    desk.cancel_sign_in(Keeper::Google);
    assert!(desk.settle().is_empty());
    assert!(desk.problem(Keeper::Google).unwrap().contains("cancelled"));
    assert_eq!(desk.view().calendars[0].state, DirectState::Off);
    assert!(!root.path().join(FILE).exists());
    assert!(pretend.service(Keeper::Google).asked.is_empty());
    Ok(())
}
