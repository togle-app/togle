//! Terminals on other devices that send each new screen here by themselves.
//! The device connection keeps them, and a window takes what is new.
use super::{
    PeerBinding,
    terminal::{Response, request_id, response},
};
use crate::reach_setup::pace::{Pace, apart};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use togle_native_reach::LiveTerminal;

/// A window that shows a terminal asks much more often than this.
const FORGOTTEN: Duration = Duration::from_secs(20);
const LOST: &str = "The other computer disconnected";
// A relay takes 34 messages per second. Leave room for other traffic even
// when the window receives hundreds of small keyboard or pointer events.
const KEY_SLOT: Duration = Duration::from_millis(36);
/// The relay takes so many messages in a second. Keys leave this room for
/// answers.
pub const FOR_ANSWERS: usize = 3;
/// Keys that go out evenly leave these places for the word that screens of
/// other terminals came.
const FOR_WORDS: usize = 2;

/// What the connection can do now.
#[derive(Clone, Copy)]
pub struct Way {
    room: usize,
    /// How far apart keys go so that all of them find room.
    apart: Duration,
    /// Nothing waits in the connection that a terminal did not hear yet.
    heard: bool,
}

impl Way {
    /// `spare` is what the relay takes now, and `spare_in` says how long until
    /// it takes so many messages more.
    pub fn of(spare: usize, spare_in: impl FnMut(usize) -> Duration, heard: bool) -> Self {
        Self {
            room: spare.saturating_sub(FOR_ANSWERS),
            apart: apart(FOR_ANSWERS + FOR_WORDS, spare_in),
            heard,
        }
    }
}

#[derive(Clone, Default)]
pub struct Follows(Arc<Mutex<All>>);

#[derive(Default)]
struct All {
    follows: BTreeMap<String, Follow>,
    /// The time between the keys of all terminals. They share the relay. An
    /// idle window can send a few writes at once. After that, group the suffix
    /// in the live byte queue.
    keys: Pace,
}

struct Follow {
    binding: PeerBinding,
    live: LiveTerminal,
    /// What no window has taken yet.
    news: Option<Response>,
    fault: Option<String>,
    asked: Instant,
    /// When keys last went out.
    typed: Option<Instant>,
    /// The other device did not answer in time. Its answer can still wait in
    /// the connection.
    late: bool,
    /// The window is done with it. Its last keys may still wait.
    closing: bool,
}

impl Follows {
    fn all(&self) -> MutexGuard<'_, All> {
        self.0.lock().unwrap()
    }

    /// The other device sends the screens of this terminal from now on.
    pub fn add(&self, binding: PeerBinding, live: LiveTerminal, now: Instant) {
        let lease = live.lease().to_owned();
        let follow = Follow {
            binding,
            live,
            news: None,
            fault: None,
            asked: now,
            typed: None,
            late: false,
            closing: false,
        };
        self.all().follows.insert(lease, follow);
    }

    pub fn close(&self, lease: &str) {
        if let Some(follow) = self.all().follows.get_mut(lease) {
            follow.closing = true;
        }
    }

    /// What came since the window last asked.
    pub(super) fn take(
        &self,
        lease: &str,
        size: Option<(u16, u16)>,
        now: Instant,
    ) -> Result<(Option<Response>, bool)> {
        let mut all = self.all();
        let All { follows, keys } = &mut *all;
        let follow = follows.get_mut(lease).context(LOST)?;
        follow.asked = now;
        if size.is_some() {
            follow.live.resize(size);
        }
        if let Some(news) = follow.news.take() {
            return Ok((Some(news), false));
        }
        if let Some(fault) = &follow.fault {
            bail!("{fault}");
        }
        Ok((None, follow.wait(now, keys).is_zero()))
    }

    pub fn seen(&self, lease: &str) -> Option<u64> {
        Some(self.all().follows.get(lease)?.live.seen())
    }

    #[cfg(test)]
    pub fn type_keys(&self, lease: &str, words: &str) -> Result<bool> {
        self.type_at(lease, words, None)
    }

    /// Change the preferred size only with an accepted batch of keys.
    pub fn type_at(&self, lease: &str, words: &str, size: Option<(u16, u16)>) -> Result<bool> {
        let mut all = self.all();
        let follow = all.follows.get_mut(lease);
        let follow = follow.filter(|follow| follow.fault.is_none());
        let follow = follow.context(LOST)?;
        // A refusal may have arrived between polling and typing. Leave
        // the suffix with the window until it has heard that refusal.
        if follow
            .news
            .as_ref()
            .is_some_and(|news| news.input_refused || news.master_ended)
        {
            return Ok(false);
        }
        let fits = follow.live.type_keys(words);
        if fits && size.is_some() && !togle_session::Wheel::navigation_only(words) {
            follow.live.resize(size);
        }
        Ok(fits)
    }

    /// The requests that go out now, with the device that gets each.
    pub fn due(
        &self,
        now: Instant,
        way: Way,
        trusted: impl Fn(&PeerBinding) -> bool,
    ) -> Result<Vec<(String, String, Value)>> {
        let room = way.room;
        let mut notes = Vec::new();
        let mut all = self.all();
        let All { follows, keys } = &mut *all;
        let turns = follows.values_mut();
        let mut turns: Vec<_> = turns.filter(|follow| follow.fault.is_none()).collect();
        // Keys go before the word that a screen came. Of two terminals the one
        // comes first whose last keys are older.
        turns.sort_by_key(|follow| (!follow.live.unsent(), follow.typed));
        for follow in turns {
            if !trusted(&follow.binding) {
                follow.fault = Some("Pairing changed. Reopen Terminal.".into());
                continue;
            }
            if let Err(error) = follow.live.check(now) {
                // After a long sleep the answer is often here already. It is
                // too late only once nothing waits in the connection.
                let again = std::mem::replace(&mut follow.late, true);
                if follow.live.goes_on() && !(again && way.heard) {
                    continue;
                }
                follow.fault = Some(error.to_string());
                // An earlier host keeps the terminal for this view until it
                // hears that the view ended. Then it can open again at once.
                if !follow.live.goes_on() && notes.len() < room {
                    let request = json!({"op": "close", "lease": follow.live.lease()});
                    notes.push((follow.binding.remote.clone(), request_id()?, request));
                }
                continue;
            }
            follow.late = false;
            let forgotten = now.saturating_duration_since(follow.asked) >= FORGOTTEN;
            if !forgotten && !follow.wait(now, keys).is_zero() {
                continue;
            }
            let writing = follow.live.unsent();
            let previous = notes.len();
            let device = &follow.binding.remote;
            while notes.len() < room
                && (!follow.closing || follow.live.unsent())
                && let Some(next) = follow.live.due(now)?
            {
                notes.push((device.clone(), next.id, next.request));
            }
            // Drain the whole available batch, including both ends of a
            // bracketed paste. Never charge a slot when the relay was full.
            if writing && notes.len() != previous {
                follow.typed = Some(now);
                keys.went(now, way.apart.max(KEY_SLOT), true);
            }
            // Let a forgotten viewer send its last pending acknowledgement
            // in the same order as a viewer that explicitly closes the tab.
            follow.closing |= forgotten;
            if follow.closing && !follow.live.unsent() && notes.len() < room {
                let request = json!({"op": "close", "lease": follow.live.lease()});
                notes.push((device.clone(), request_id()?, request));
                follow.fault = Some(LOST.into());
            }
        }
        follows.retain(|_, follow| {
            let asked = now.saturating_duration_since(follow.asked) < FORGOTTEN;
            follow.fault.is_none() || (!follow.closing && asked)
        });
        Ok(notes)
    }

    /// How long nobody here has something to say.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let all = self.all();
        let live = all.follows.values();
        let live = live.filter(|follow| follow.fault.is_none());
        live.map(|follow| follow.wait(now, &all.keys)).min()
    }

    /// The secure channel to this device ended, or to all of them.
    pub fn lost(&self, device: Option<&str>) {
        for follow in self.all().follows.values_mut() {
            if device.is_none_or(|device| follow.binding.remote == device) {
                follow.fault.get_or_insert_with(|| LOST.into());
            }
        }
    }

    /// Whether this note is about a terminal that sends its screens.
    pub fn receive(&self, device: &str, note: &Value, now: Instant) -> bool {
        let mut all = self.all();
        let own = |follow: &&mut Follow| follow.binding.remote == device;
        if note["kind"] == "terminal-output" {
            let lease = note["frame"]["lease"].as_str().or(note["lease"].as_str());
            let follow = lease.and_then(|lease| all.follows.get_mut(lease));
            let follow = follow.filter(own);
            if let Some(follow) = follow {
                match note["error"].as_str() {
                    Some(error) => follow.fail(error),
                    None => follow.install(&note["frame"], now),
                }
            }
            return true;
        }
        let id = note["id"].as_str().unwrap_or_default();
        if note["kind"] != "terminal-response" || id.is_empty() {
            return false;
        }
        let refused = note["code"] == "in-use";
        let mut own = all.follows.values_mut().filter(own);
        let asked = own.find_map(|follow| {
            let ours = match refused {
                true => follow.live.turned_away(id),
                false => follow.live.answers(id),
            };
            ours.then_some(follow)
        });
        let Some(follow) = asked else {
            return false;
        };
        match note["error"].as_str() {
            // Someone types there. The view goes on without these keys.
            Some(error) if refused => follow.tell(error),
            Some(error) => follow.fail(error),
            None => follow.install(&note["frame"], now),
        }
        true
    }
}

impl Follow {
    fn wait(&self, now: Instant, keys: &Pace) -> Duration {
        if self.closing || self.late || !self.live.goes_on() {
            return Duration::ZERO;
        }
        if self.live.unsent()
            && let Some(next) = keys.next()
        {
            return next.saturating_duration_since(now);
        }
        self.live.wait(now)
    }

    fn fail(&mut self, error: &str) {
        let words = error.chars().take(240).collect();
        self.fault.get_or_insert(words);
    }

    /// The window shows these words. There is always a screen to go with.
    fn tell(&mut self, words: &str) {
        let news = self.news.get_or_insert_with(|| Response {
            lease: self.live.lease().to_owned(),
            revision: self.live.seen(),
            live: true,
            ..Response::default()
        });
        news.input_notice = Some(words.chars().take(180).collect());
        news.input_refused = true;
    }

    fn install(&mut self, frame: &Value, now: Instant) {
        let Some(frame) = self.live.rebuilt(frame, now) else {
            // A later screen came first.
            return;
        };
        let mut news = match response(&frame) {
            Ok(news) => news,
            Err(error) => return self.fail(&error.to_string()),
        };
        let screen = news.screen.as_ref().map(|_| news.revision);
        if screen.is_some_and(|screen| screen < self.live.seen()) {
            // A later screen came first.
            return;
        }
        self.live.came(screen, news.sequence, now);
        // The number is a later one when a screen got lost on its way.
        let same = screen.is_none() && news.revision == self.live.seen();
        news.still = same && news.taken.is_some();
        news.taken = news.taken.map(|taken| self.live.read(taken));
        if let Some(screen) = &mut news.screen {
            // Include locally counted refusals before merging other pushes.
            screen.taken = news.taken;
        }
        match &mut self.news {
            Some(earlier) => earlier.add(news),
            None => self.news = Some(news),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use togle_native_reach::{CHANGES, Rows, Screens, Sent, Shown};

    const LEASE: &str = "llllllllllllllllllllll";
    const DEVICE: &str = "dddddddddddddddddddddd";

    fn binding() -> PeerBinding {
        PeerBinding {
            account: "account".into(),
            owner: "owner".into(),
            local: "local".into(),
            local_membership: 1,
            remote: DEVICE.into(),
            remote_membership: 1,
        }
    }

    fn screen(number: u64, words: &str, more: Value) -> Value {
        let mut frame = json!({"lease": LEASE, "data": words, "next": number, "end": number,
            "reset": true, "historyRows": 0, "size": {"cols": 80, "rows": 24}, "live": true});
        for (name, value) in more.as_object().unwrap() {
            frame[name] = value.clone();
        }
        json!({"kind": "terminal-output", "frame": frame})
    }

    fn follows(now: Instant) -> Follows {
        on_a_host(true, now)
    }

    /// The same on a host that counts its refusals, or on an earlier one.
    fn on_a_host(attempts: bool, now: Instant) -> Follows {
        let follows = Follows::default();
        let live = LiveTerminal::new(LEASE.into(), 1, attempts, now);
        follows.add(binding(), live, now);
        follows
    }

    /// A connection in which nothing waits, with room for so many messages.
    fn way(room: usize) -> Way {
        Way {
            room,
            apart: Duration::ZERO,
            heard: true,
        }
    }

    fn due(follows: &Follows, now: Instant) -> Vec<(String, String, Value)> {
        follows.due(now, way(9), |_| true).unwrap()
    }

    #[test]
    fn a_window_takes_the_newest_screen_and_no_word_gets_lost() {
        let now = Instant::now();
        let follows = follows(now);
        assert!(follows.take(LEASE, None, now).unwrap().0.is_none());
        let panes = json!({"inputNotice": "Look", "taken": 2, "sequence": 1});
        assert!(follows.receive(DEVICE, &screen(2, "two", panes), now));
        assert!(follows.receive(DEVICE, &screen(4, "four", json!({"taken": 3})), now));
        // An earlier screen that came late changes nothing.
        assert!(follows.receive(DEVICE, &screen(3, "three", json!({})), now));
        let (news, _) = follows.take(LEASE, None, now).unwrap();
        let news = news.unwrap();
        assert_eq!(news.screen.unwrap().ansi, "four");
        assert_eq!(news.input_notice.as_deref(), Some("Look"));
        assert!(!news.input_refused);
        assert_eq!((news.taken, news.revision), (Some(3), 4));
        assert!(follows.take(LEASE, None, now).unwrap().0.is_none());
        // Another device cannot say anything about it.
        assert!(follows.receive("other", &screen(9, "nine", json!({})), now));
        assert!(follows.take(LEASE, None, now).unwrap().0.is_none());
    }

    /// The next screen of a host that sends only what changed.
    fn part(host: &mut Sent, number: u64, words: &str, more: Value) -> (Value, String) {
        let rows = ["A long greeting for everyone", words, ""].map(str::to_owned);
        let shown = Shown {
            number,
            scrolled: 0,
            rows: Rows::new(80, rows.into(), "\x1b[2;1H\x1b[?25h".into()),
            marks: togle_session::TerminalMarks::default(),
        };
        let (rows, text) = host.next(&shown);
        let whole = shown.rows.text();
        host.keep(shown);
        let mut note = screen(number, &text, more);
        note["frame"]["rows"] = rows;
        note["frame"]["size"]["rows"] = json!(3);
        (note, whole)
    }

    /// A terminal whose host does so, at its first screen.
    fn building(host: &mut Sent, now: Instant) -> Follows {
        let (first, _) = part(host, 1, "$ ", json!({"changes": CHANGES}));
        let (_, screens) = Screens::opened(&first["frame"]).unwrap();
        let live = LiveTerminal::new(LEASE.into(), 1, true, now);
        let follows = Follows::default();
        follows.add(binding(), live.with_screens(screens), now);
        host.confirmed(1);
        follows
    }

    #[test]
    fn a_window_gets_whole_screens_from_a_host_that_sends_changes() {
        let now = Instant::now();
        let mut host = Sent::default();
        let follows = building(&mut host, now);
        // One gets lost, and one overtakes another.
        part(&mut host, 2, "$ l", json!({}));
        let (late, _) = part(&mut host, 3, "$ ls", json!({"taken": 2}));
        let (last, whole) = part(&mut host, 4, "$ ls -a", json!({"taken": 5}));
        assert_eq!(last["frame"]["rows"]["base"], 1);
        for note in [&last, &late] {
            assert!(follows.receive(DEVICE, note, now));
        }
        let news = follows.take(LEASE, None, now).unwrap().0.unwrap();
        let shown = news.screen.unwrap();
        assert_eq!((shown.ansi, shown.taken), (whole, Some(5)));
        assert_eq!((news.revision, follows.seen(LEASE)), (4, Some(4)));

        // This one doesn't fit, so the window keeps the last one.
        let more = json!({"taken": 6, "sequence": 1, "inputNotice": "Look"});
        let (mut wrong, _) = part(&mut host, 5, "$ ls -al", more);
        wrong["frame"]["rows"]["at"] = json!([2]);
        assert!(follows.receive(DEVICE, &wrong, now));
        let news = follows.take(LEASE, None, now).unwrap().0.unwrap();
        assert!(news.screen.is_none() && news.taken.is_none());
        assert_eq!(news.input_notice.as_deref(), Some("Look"));
        assert_eq!(follows.seen(LEASE), Some(4));
        assert_eq!(follows.wait(now), Some(Duration::ZERO));
        let asked = due(&follows, now);
        assert_eq!(asked.len(), 1);
        let request = &asked[0].2;
        assert_eq!(
            (&request["whole"], &request["from"]),
            (&json!(true), &json!(4))
        );
        host.clear();
        let (next, whole) = part(&mut host, 5, "$ ls -al", json!({"taken": 6}));
        assert!(follows.receive(DEVICE, &next, now));
        let news = follows.take(LEASE, None, now).unwrap().0.unwrap();
        assert_eq!(news.screen.unwrap().ansi, whole);
        assert_eq!(news.taken, Some(6));
    }

    #[test]
    fn a_window_never_shows_a_change_that_it_did_not_agree_to() {
        let now = Instant::now();
        let mut host = Sent::default();
        part(&mut host, 1, "$ ", json!({}));
        host.confirmed(1);
        let follows = follows(now);
        let (change, _) = part(&mut host, 2, "$ l", json!({}));
        assert!(follows.receive(DEVICE, &change, now));
        assert!(follows.take(LEASE, None, now).is_err());
    }

    #[test]
    fn a_receipt_and_a_screen_keep_their_own_counts_in_either_order() {
        let now = Instant::now();
        for receipt_first in [false, true] {
            let follows = follows(now);
            let pixels = screen(2, "before Enter", json!({"taken": 0}));
            let receipt = json!({"kind":"terminal-output", "frame":{
                "lease":LEASE, "next":2, "end":2, "data":"", "live":true, "taken":1
            }});
            let pair = if receipt_first {
                [&receipt, &pixels]
            } else {
                [&pixels, &receipt]
            };
            for note in pair {
                assert!(follows.receive(DEVICE, note, now));
            }
            let news = follows.take(LEASE, None, now).unwrap().0.unwrap();
            assert_eq!(news.taken, Some(1));
            let frame = news.screen.unwrap();
            assert_eq!(frame.ansi, "before Enter");
            assert_eq!(frame.taken, Some(0));
            assert!(follows.take(LEASE, None, now).unwrap().0.is_none());
            let next = screen(3, "after Enter", json!({"taken": 1}));
            assert!(follows.receive(DEVICE, &next, now));
            let news = follows.take(LEASE, None, now).unwrap().0.unwrap();
            assert_eq!(news.screen.unwrap().taken, Some(1));
        }
    }

    #[test]
    fn a_receipt_says_whether_the_newest_screen_here_still_stands() {
        let now = Instant::now();
        let follows = follows(now);
        let news = || follows.take(LEASE, None, now).unwrap().0.unwrap();
        let receipt = |number: u64, more: Value| {
            let mut note = json!({"kind":"terminal-output", "frame":{
                "lease":LEASE, "next":number, "end":number, "data":"", "live":true
            }});
            for (name, value) in more.as_object().unwrap() {
                note["frame"][name] = value.clone();
            }
            assert!(follows.receive(DEVICE, &note, now));
        };
        assert!(follows.receive(DEVICE, &screen(2, "$ ", json!({"taken": 0})), now));
        assert!(!news().still);
        receipt(2, json!({"taken": 1}));
        let same = news();
        assert!(same.still && same.screen.is_none());
        assert_eq!(same.taken, Some(1));
        receipt(2, json!({"agentStatus": "working"}));
        assert!(!news().still, "it counts nothing");
        // The host has sent a later screen that never got here.
        receipt(3, json!({"taken": 2}));
        assert!(!news().still);
    }

    #[test]
    fn keys_go_out_with_the_next_turn_and_a_refusal_keeps_the_view() {
        let now = Instant::now();
        let follows = follows(now);
        follows.type_keys(LEASE, "ls").unwrap();
        assert_eq!(follows.wait(now), Some(Duration::ZERO));
        assert!(follows.due(now, way(0), |_| true).unwrap().is_empty());
        let sent = due(&follows, now);
        assert_eq!(sent.len(), 1);
        let (device, id, request) = &sent[0];
        assert_eq!((device.as_str(), &request["input"]), (DEVICE, &json!("ls")));
        let refusal = json!({"kind": "terminal-response", "id": id, "error": "In use",
            "code": "in-use"});
        assert!(follows.receive(DEVICE, &refusal, now));
        // New output coalesces with the pending refusal, even if it
        // contains a routine advisory about a single key.
        let later = screen(2, "new", json!({"inputNotice": "Navigation", "taken": 0}));
        assert!(follows.receive(DEVICE, &later, now));
        assert!(!follows.type_keys(LEASE, "tail").unwrap());
        let (news, _) = follows.take(LEASE, None, now).unwrap();
        let news = news.unwrap();
        assert!(news.input_refused);
        assert_eq!(news.input_notice.as_deref(), Some("In use"));
        let shown = news.screen.unwrap();
        assert_eq!(shown.ansi, "new");
        assert_eq!(shown.taken, Some(2));
        assert_eq!(news.taken, shown.taken);
        assert!(follows.type_keys(LEASE, "x").unwrap());
        let request = &due(&follows, now)[0].2;
        assert_eq!(request["sequence"], 1);
        assert_eq!(request["attempt"], 1);
        assert_eq!(request["input"], "x");
        // Answers to other requests are left alone.
        let other = json!({"kind": "terminal-response", "id": "other", "frame": {}});
        assert!(!follows.receive(DEVICE, &other, now));
    }

    #[test]
    fn a_refusal_of_an_earlier_host_closes_the_view_and_says_why() {
        let now = Instant::now();
        let follows = on_a_host(false, now);
        follows.type_keys(LEASE, "ls").unwrap();
        let sent = due(&follows, now);
        let refusal = json!({"kind": "terminal-response", "id": sent[0].1, "error": "In use",
            "code": "in-use"});
        assert!(follows.receive(DEVICE, &refusal, now));
        assert_eq!(follows.wait(now), Some(Duration::ZERO));
        let sent = due(&follows, now);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].2, json!({"op": "close", "lease": LEASE}));
        // The window hears of the refusal first, then why the view ended.
        assert!(follows.type_keys(LEASE, "x").is_err());
        let (news, _) = follows.take(LEASE, None, now).unwrap();
        assert!(news.unwrap().input_refused);
        let error = follows.take(LEASE, None, now).unwrap_err().to_string();
        assert!(error.contains("Update Togle there"), "{error}");
        assert!(due(&follows, now).is_empty());
    }

    #[test]
    fn a_window_hears_why_its_terminal_stopped() {
        let now = Instant::now();
        for end in 0..4 {
            let follows = follows(now);
            match end {
                0 => follows.lost(Some(DEVICE)),
                1 => follows.lost(None),
                2 => assert!(follows.due(now, way(9), |_| false).unwrap().is_empty()),
                _ => {
                    let note = json!({"kind": "terminal-output", "lease": LEASE,
                        "error": "This terminal closed", "code": "pane-closed"});
                    assert!(follows.receive(DEVICE, &note, now));
                }
            }
            assert!(follows.take(LEASE, None, now).is_err());
            assert!(follows.type_keys(LEASE, "x").is_err());
            assert!(due(&follows, now).is_empty() && follows.wait(now).is_none());
        }
    }

    #[test]
    fn a_terminal_that_no_window_shows_is_closed() {
        let now = Instant::now();
        let follows = follows(now);
        let later = now + FORGOTTEN;
        let sent = due(&follows, later);
        let ops: Vec<_> = sent.iter().map(|(_, _, request)| &request["op"]).collect();
        assert_eq!(ops, ["keep", "close"]);
        assert_eq!(sent[1].2, json!({"op": "close", "lease": LEASE}));
        assert!(follows.take(LEASE, None, later).is_err());
        assert!(due(&follows, later).is_empty() && follows.wait(later).is_none());
    }

    #[test]
    fn a_followed_terminal_keeps_passive_and_navigation_traffic_unsized() {
        let now = Instant::now();
        let follows = follows(now);
        // Earlier viewers measured on Follow. An updated desktop sends
        // that information on Input instead, also while resizing a split.
        follows.take(LEASE, Some((95, 23)), now).unwrap();
        assert!(due(&follows, now).is_empty());
        assert!(follows.type_at(LEASE, "\x1b[A", Some((81, 36))).unwrap());
        let scroll = due(&follows, now);
        assert_eq!(scroll[0].2["input"], "\x1b[A");
        assert!(scroll[0].2.get("size").is_none());
        assert!(follows.type_at(LEASE, "z", Some((137, 41))).unwrap());
        let key = due(&follows, now);
        assert_eq!(key[0].2["size"], json!({"cols":137,"rows":41}));
        follows.take(LEASE, None, now).unwrap();
        let beat = due(&follows, now + Duration::from_secs(9));
        assert_eq!(beat[0].2["op"], "keep");
        assert!(beat[0].2.get("size").is_none());
    }

    #[test]
    fn bursts_share_relay_messages_without_delaying_ordinary_typing_or_close() {
        let now = Instant::now();
        let follows = follows(now);
        let mut sent = String::new();
        for c in "open".chars() {
            assert!(follows.type_keys(LEASE, &c.to_string()).unwrap());
            let batch = due(&follows, now);
            assert_eq!(batch.len(), 1);
            sent.push_str(batch[0].2["input"].as_str().unwrap());
        }
        for key in [" ", "é", "雪", "\x1b[D", "\x7f", "📱"] {
            assert!(follows.type_keys(LEASE, key).unwrap());
            assert!(due(&follows, now).is_empty());
        }
        assert_eq!(follows.wait(now), Some(KEY_SLOT));
        let at = now + KEY_SLOT;
        assert!(follows.due(at, way(0), |_| true).unwrap().is_empty());
        let batch = due(&follows, at);
        assert_eq!(batch.len(), 1);
        sent.push_str(batch[0].2["input"].as_str().unwrap());
        assert_eq!(sent, "open é雪\x1b[D\x7f📱");
        follows.type_keys(LEASE, "\r").unwrap();
        assert!(due(&follows, at).is_empty());
        follows.close(LEASE);
        let batch = due(&follows, at);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].2["input"], "\r");
        assert_eq!(batch[1].2["op"], "close");
    }

    #[test]
    fn sustained_fast_input_leaves_room_for_replies_and_never_reorders() {
        let now = Instant::now();
        let follows = follows(now);
        let mut expected = String::new();
        let mut sent = String::new();
        let mut count = 0;
        for i in 0..1000 {
            let key = (i % 10).to_string();
            let at = now + Duration::from_millis(i);
            assert!(follows.type_keys(LEASE, &key).unwrap());
            expected.push_str(&key);
            for (_, _, note) in due(&follows, at) {
                sent.push_str(note["input"].as_str().unwrap());
                count += 1;
            }
            assert!(expected.len() - sent.len() <= KEY_SLOT.as_millis() as usize);
        }
        assert!(count <= 31);
        let rested = now + Duration::from_secs(2);
        for (_, _, note) in due(&follows, rested) {
            sent.push_str(note["input"].as_str().unwrap());
        }
        assert_eq!(sent, expected);
        assert!(follows.type_keys(LEASE, "x").unwrap());
        assert_eq!(due(&follows, rested)[0].2["input"], "x");
    }

    /// Someone types all the time in the first terminals of a connection, and
    /// programs print in the others. Returns when the keys of each one went
    /// out.
    fn typed_in(typed: usize, others: usize) -> Vec<Vec<u64>> {
        const MESSAGES: usize = 34;
        let start = Instant::now();
        let at = |step: u64| start + Duration::from_millis(step);
        let follows = Follows::default();
        let leases = (0..typed + others).map(|index| format!("{index:0>22}"));
        let leases: Vec<_> = leases.collect();
        for lease in &leases {
            let live = LiveTerminal::new(lease.clone(), 1, true, start);
            follows.add(binding(), live, start);
        }
        let mut sent = VecDeque::new();
        let mut went = vec![Vec::new(); typed];
        for step in 0..5_000 {
            while sent.front().is_some_and(|gone| gone + 1_000 <= step) {
                sent.pop_front();
            }
            for (index, lease) in leases.iter().enumerate() {
                if index < typed {
                    if step % 16 == 0 {
                        assert!(follows.type_keys(lease, "x").unwrap());
                    }
                } else if (step + 30 * index as u64).is_multiple_of(100) {
                    let mut note = screen(2 + step / 100, "more", json!({}));
                    note["frame"]["lease"] = json!(lease);
                    assert!(follows.receive(DEVICE, &note, at(step)));
                }
            }
            let spare_in = |messages: usize| {
                let missing = messages.saturating_sub(MESSAGES - sent.len());
                let last = missing.checked_sub(1).map(|last| at(sent[last] + 1_000));
                last.map_or(Duration::ZERO, |last| last - at(step))
            };
            let way = Way::of(MESSAGES - sent.len(), spare_in, true);
            for (_, _, request) in follows.due(at(step), way, |_| true).unwrap() {
                if !request["input"].is_null() {
                    let lease = leases.iter().position(|lease| request["lease"] == **lease);
                    went[lease.unwrap()].push(step);
                }
                sent.push_back(step);
            }
            assert!(sent.len() <= MESSAGES - FOR_ANSWERS);
        }
        went
    }

    #[test]
    fn keys_go_before_the_word_that_a_screen_came() {
        let now = Instant::now();
        let follows = follows(now);
        let other = "0".repeat(22);
        let live = LiveTerminal::new(other.clone(), 1, true, now);
        follows.add(binding(), live, now);
        for number in 2..6 {
            let mut note = screen(number, "more", json!({}));
            note["frame"]["lease"] = json!(other);
            assert!(follows.receive(DEVICE, &note, now));
        }
        follows.type_keys(LEASE, "x").unwrap();
        let first = follows.due(now, way(1), |_| true).unwrap();
        assert_eq!((first.len(), &first[0].2["input"]), (1, &json!("x")));
        let next = due(&follows, now);
        assert_eq!((next.len(), &next[0].2["op"]), (1, &json!("keep")));
    }

    #[test]
    fn keys_go_out_evenly_beside_other_terminals_of_the_connection() {
        let longest = |went: &[u64]| {
            assert!(went.last().unwrap() + 100 > 5_000);
            let pairs = went.windows(2).map(|pair| pair[1] - pair[0]);
            pairs.max().unwrap()
        };
        for others in [0, 1, 3] {
            let went = typed_in(1, others).remove(0);
            let longest = longest(&went);
            assert!(longest <= 80, "{others}: {longest}");
            assert!(went.len() >= 110, "{others}: {}", went.len());
        }
        // Two terminals share the room.
        let went = typed_in(2, 0);
        for went in &went {
            assert!(longest(went) <= 90, "{went:?}");
        }
        assert!(went[0].len().abs_diff(went[1].len()) <= 1);
    }

    #[test]
    fn a_window_keeps_a_terminal_until_all_that_came_was_heard() {
        let start = Instant::now();
        let follows = follows(start);
        follows.type_keys(LEASE, "l").unwrap();
        assert_eq!(due(&follows, start).len(), 1);
        // This computer slept. The answer waits behind something else.
        let slept = start + Duration::from_secs(11);
        let behind = Way {
            heard: false,
            ..way(9)
        };
        for way in [way(9), behind] {
            assert!(follows.due(slept, way, |_| true).unwrap().is_empty());
            assert_eq!(follows.wait(slept), Some(Duration::ZERO));
        }
        let answer = screen(2, "$ l", json!({"sequence": 1, "taken": 1}));
        assert!(follows.receive(DEVICE, &answer, slept));
        due(&follows, slept);
        let (news, _) = follows.take(LEASE, None, slept).unwrap();
        assert_eq!(news.unwrap().screen.unwrap().ansi, "$ l");
        // This time nothing came.
        follows.type_keys(LEASE, "s").unwrap();
        assert_eq!(due(&follows, slept).len(), 1);
        let late = slept + Duration::from_secs(11);
        assert!(due(&follows, late).is_empty());
        assert!(follows.take(LEASE, None, late).is_ok());
        assert!(due(&follows, late).is_empty());
        let error = follows.take(LEASE, None, late).unwrap_err().to_string();
        assert_eq!(error, "The other computer did not reply");
    }

    #[test]
    fn the_last_keys_go_out_before_a_window_lets_go() {
        let now = Instant::now();
        let follows = follows(now);
        assert!(follows.type_keys(LEASE, "exit").unwrap());
        follows.close(LEASE);
        // There is only room for one message now.
        let first = follows.due(now, way(1), |_| true).unwrap();
        assert_eq!(first[0].2["input"], "exit");
        assert_eq!((first.len(), follows.wait(now)), (1, Some(Duration::ZERO)));
        let last = due(&follows, now);
        assert_eq!((last.len(), &last[0].2["op"]), (1, &json!("close")));
        assert!(follows.wait(now).is_none());
    }
}
