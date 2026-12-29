//! The viewer's side of a terminal on another device whose host sends each
//! new screen by itself. Keys go out without waiting for the ones before
//! them. No clock, socket or thread lives here.
use crate::rows::{Screens, without};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_session::{Wheel, terminal_chunk_len};

/// A host lets go of a viewer that says nothing for 24 seconds.
const BEAT: Duration = Duration::from_secs(8);
/// YOLO that was switched on from here ends after 5 seconds of silence.
const YOLO_BEAT: Duration = Duration::from_secs(2);
/// The host sends ten screens before it waits. It hears of them earlier.
const TOGETHER: usize = 4;
const CONFIRMS: Duration = Duration::from_millis(400);
/// A host that has not answered by now is gone.
const ANSWERS: Duration = Duration::from_secs(10);
/// The host hears at most this often that it has to send a whole screen.
const WHOLE: Duration = Duration::from_secs(1);
/// The most words that wait here for their way to the host.
const WORDS: usize = 64 * 1024;
/// Why keys end the view when the host does not count its refusals.
pub(crate) const OLD_HOST: &str = "Someone typed in this terminal on its computer, so your keys \
    were not sent. Update Togle there, or open the terminal again.";

pub struct LiveTerminal {
    lease: String,
    /// The last screen that came.
    seen: u64,
    /// How many came since the host heard of one, and when the first did.
    fresh: Option<(usize, Instant)>,
    /// When the host last heard from here.
    spoke: Instant,
    typed: String,
    /// The number of the last keys that went out.
    sequence: u64,
    /// How often keys were turned away. A relay can hold back what went out
    /// before, and the numbers of those keys come again. The host tells them
    /// apart by this. None for a host that does not know it.
    attempt: Option<u64>,
    /// Such a host turned keys away, so no more of them can go out.
    over: bool,
    /// The bytes that went out and were not turned away.
    sent: u64,
    /// The bytes that were turned away, and how many the host took before.
    refused: VecDeque<(u64, u64)>,
    /// The bytes that were turned away before the last ones it read.
    skipped: u64,
    /// Requests without an answer, oldest first.
    waiting: VecDeque<Waiting>,
    size: Option<(u16, u16)>,
    /// The host keeps one size for each device. It never gives the size of a
    /// phone to a program that someone uses on a larger screen.
    sizes: bool,
    /// The size of this device that such a host knows.
    told_size: Option<(u16, u16)>,
    keeps_yolo: bool,
    /// The last YOLO preference sent to the host.
    told_yolo: bool,
    /// The screens on which a host builds that sends only what changed.
    screens: Option<Screens>,
    /// Since when nothing that it sent fits them.
    unfit: Option<Instant>,
    /// Whether to ask for a whole screen, and when that happened last.
    whole: bool,
    asked: Option<Instant>,
}

struct Waiting {
    id: String,
    keys: Option<Keys>,
    at: Instant,
}

struct Keys {
    number: u64,
    /// Position before this request, excluding bytes the host refused.
    before: u64,
}

/// A request for the host. `id` comes back with its answer.
pub struct LiveRequest {
    pub id: String,
    pub request: Value,
}

impl LiveTerminal {
    /// `seen` is the screen that came with the answer to "open", and
    /// `attempts` says whether the host counts its refusals.
    pub fn new(lease: String, seen: u64, attempts: bool, now: Instant) -> Self {
        Self {
            lease,
            seen,
            fresh: None,
            spoke: now,
            typed: String::new(),
            sequence: 0,
            attempt: attempts.then_some(0),
            over: false,
            sent: 0,
            refused: VecDeque::new(),
            skipped: 0,
            waiting: VecDeque::new(),
            size: None,
            sizes: false,
            told_size: None,
            keeps_yolo: false,
            told_yolo: false,
            screens: None,
            unfit: None,
            whole: false,
            asked: None,
        }
    }

    /// With the screen from the answer to "open", if its host sends changes.
    pub fn with_screens(mut self, screens: Option<Screens>) -> Self {
        self.screens = screens;
        self
    }

    /// The size from "open", if its host keeps one for each device.
    pub fn with_size(mut self, sizes: bool, opened: (u16, u16)) -> Self {
        self.sizes = sizes;
        if sizes {
            self.size = Some(opened);
            self.told_size = self.size;
        }
        self
    }

    /// The frame with the whole text of its screen. If the change doesn't fit
    /// what is here, the frame comes without a picture: the last complete one
    /// stays, and the host never hears that this one arrived. None for a frame
    /// from before the last screen.
    pub fn rebuilt<'a>(&mut self, frame: &'a Value, now: Instant) -> Option<Cow<'a, Value>> {
        // Nobody agreed on changes with the others. Their reader refuses them.
        let ours = !frame["rows"].is_null() && frame["lease"] == self.lease.as_str();
        let Some(screens) = self.screens.as_mut().filter(|_| ours) else {
            return Some(Cow::Borrowed(frame));
        };
        match screens.take(frame) {
            Ok(None) => None,
            Ok(Some(whole)) => {
                self.unfit = None;
                self.whole = false;
                Some(Cow::Owned(whole))
            }
            Err(_) => {
                self.unfit.get_or_insert(now);
                // Another whole one comes by itself when nobody confirms it.
                self.whole = !frame["rows"]["base"].is_null();
                let picture = ["rows", "compressed", "taken", "links", "wrapped"];
                let mut rest = without(frame, &picture);
                rest.insert("reset".into(), json!(false));
                rest.insert("data".into(), json!(""));
                Some(Cow::Owned(Value::Object(rest)))
            }
        }
    }

    /// How long until this viewer asks for a whole screen, if it needs one.
    fn asks(&self, now: Instant) -> Option<Duration> {
        let next = self.asked.map_or(now, |at| at + WHOLE);
        self.whole.then(|| next.saturating_duration_since(now))
    }

    pub fn lease(&self) -> &str {
        &self.lease
    }

    pub fn seen(&self) -> u64 {
        self.seen
    }

    /// Whether there was room for the words.
    pub fn type_keys(&mut self, words: &str) -> bool {
        let fits = !self.over && self.typed.len() + words.len() <= WORDS;
        if fits {
            self.typed.push_str(words);
        }
        fits
    }

    /// Words that still wait here.
    pub fn unsent(&self) -> bool {
        !self.typed.is_empty()
    }

    /// Words that the program may not have yet.
    pub fn typing(&self) -> bool {
        !self.typed.is_empty() || self.waiting.iter().any(|sent| sent.keys.is_some())
    }

    /// Bytes after the last contiguous acknowledgement. A later reply alone
    /// cannot release a receipt while an earlier request is outstanding.
    pub(crate) fn pending_bytes(&self) -> u64 {
        let first = self.waiting.iter().find_map(|sent| sent.keys.as_ref());
        let posted = first.map_or(0, |keys| self.sent - keys.before);
        posted + self.typed.len() as u64
    }

    /// Remember the grid for the next write. An older host applies any
    /// size it sees, even on a keep-alive while someone else is typing.
    pub fn resize(&mut self, size: Option<(u16, u16)>) {
        self.size = size;
    }

    /// The view has this size now. The host hears it at once, also when nobody
    /// types. An older one never does, because it would give this size to
    /// the program that others use.
    pub fn shows(&mut self, size: (u16, u16)) {
        if self.sizes {
            self.size = Some(size);
        }
    }

    fn resized(&self) -> bool {
        self.sizes && self.size != self.told_size
    }

    /// Whether YOLO goes on that was switched on from here.
    pub fn keep_yolo(&mut self, keep: bool) {
        self.keeps_yolo = keep;
    }

    /// What to say now. Ask again until nothing is left.
    pub fn due(&mut self, now: Instant) -> Result<Option<LiveRequest>> {
        let mut request = json!({"lease": self.lease, "from": self.seen,
            "keepYolo": self.keeps_yolo});
        let keys = if !self.typed.is_empty() {
            let end = terminal_chunk_len(&self.typed);
            let words: String = self.typed.drain(..end).collect();
            let before = self.sent;
            self.sequence += 1;
            self.sent += words.len() as u64;
            request["op"] = json!("sync");
            if let Some((cols, rows)) = self.size
                && !Wheel::navigation_only(&words)
            {
                request["size"] = json!({"cols": cols, "rows": rows});
            }
            request["input"] = json!(words);
            request["sequence"] = json!(self.sequence);
            if let Some(attempt) = self.attempt {
                request["attempt"] = json!(attempt);
            }
            Some(Keys {
                number: self.sequence,
                before,
            })
        } else if self.wait(now).is_zero() {
            request["op"] = json!("keep");
            if self.resized()
                && let Some((cols, rows)) = self.size
            {
                request["size"] = json!({"cols": cols, "rows": rows});
                self.told_size = self.size;
            }
            None
        } else {
            return Ok(None);
        };
        if self.asks(now).is_some_and(|wait| wait.is_zero()) {
            request["whole"] = json!(true);
            self.whole = false;
            self.asked = Some(now);
        }
        self.told_yolo = self.keeps_yolo;
        self.fresh = None;
        self.spoke = now;
        let mut random = [0; 16];
        getrandom::fill(&mut random)
            .map_err(|_| anyhow::anyhow!("Could not prepare the terminal request"))?;
        let id = URL_SAFE_NO_PAD.encode(random);
        self.waiting.push_back(Waiting {
            id: id.clone(),
            keys,
            at: now,
        });
        Ok(Some(LiveRequest { id, request }))
    }

    /// How long nothing has to be said.
    pub fn wait(&self, now: Instant) -> Duration {
        if !self.typed.is_empty() || self.told_yolo != self.keeps_yolo || self.resized() {
            return Duration::ZERO;
        }
        let beat = self.spoke + if self.keeps_yolo { YOLO_BEAT } else { BEAT };
        let next = match self.fresh {
            Some((count, _)) if count >= TOGETHER => now,
            Some((_, since)) => beat.min(since + CONFIRMS),
            None => beat,
        };
        let next = next.saturating_duration_since(now);
        self.asks(now).map_or(next, |asks| asks.min(next))
    }

    /// Whether keys can still go out after the host turned some away.
    pub fn goes_on(&self) -> bool {
        !self.over
    }

    /// The time goes on while nobody here reads or says anything.
    #[cfg(test)]
    pub(crate) fn sleeps(&mut self, time: Duration) {
        for sent in &mut self.waiting {
            sent.at -= time;
        }
    }

    /// Fails once the host answers no more, or cannot take keys any more.
    pub fn check(&self, now: Instant) -> Result<()> {
        ensure!(self.goes_on(), OLD_HOST);
        let late = |sent: &Waiting| now.saturating_duration_since(sent.at) >= ANSWERS;
        ensure!(
            !self.waiting.front().is_some_and(late),
            "The other computer did not reply"
        );
        // Keys must not go on into a terminal that nobody sees any more.
        let blind = |since: Instant| now.saturating_duration_since(since) >= ANSWERS;
        ensure!(
            !self.unfit.is_some_and(blind),
            "The screen of the other computer did not arrive"
        );
        Ok(())
    }

    /// Something came for this terminal. `keys` is the number of the last
    /// keys that the host took.
    pub fn came(&mut self, screen: Option<u64>, keys: Option<u64>, now: Instant) {
        if let Some(screen) = screen {
            self.seen = self.seen.max(screen);
            let (count, since) = self.fresh.unwrap_or((0, now));
            self.fresh = Some((count + 1, since));
        }
        if let Some(last) = keys {
            let open = |keys: &Keys| keys.number > last;
            self.waiting
                .retain(|sent| sent.keys.as_ref().is_none_or(open));
        }
    }

    /// How many of all typed bytes are done with, when the host says that the
    /// program had time to show so many of those that it took.
    pub fn read(&mut self, taken: u64) -> u64 {
        while let Some((_, bytes)) = self.refused.front().filter(|(before, _)| *before <= taken) {
            self.skipped += bytes;
            self.refused.pop_front();
        }
        taken + self.skipped
    }

    /// The viewer already counted a chunk it held outside the full queue.
    /// A refusal discards it at the same boundary as the rejected suffix.
    pub(crate) fn discarded(&mut self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        if let Some((before, dropped)) = self.refused.back_mut()
            && *before == self.sent
        {
            *dropped += bytes;
        } else {
            self.refused.push_back((self.sent, bytes));
        }
    }

    /// Whether this answers a request from here.
    pub fn answers(&mut self, id: &str) -> bool {
        let place = self.waiting.iter().position(|sent| sent.id == id);
        place.and_then(|place| self.waiting.remove(place)).is_some()
    }

    /// The host did not take the keys of this request, nor any after them.
    /// Tells whether it came from here.
    pub fn turned_away(&mut self, id: &str) -> bool {
        let Some(place) = self.waiting.iter().position(|sent| sent.id == id) else {
            return false;
        };
        let Some(keys) = self.waiting[place].keys.as_ref() else {
            return true;
        };
        let (first, before) = (keys.number, keys.before);
        let dropped = self.sent - before + self.typed.len() as u64;
        self.waiting
            .retain(|sent| sent.keys.as_ref().is_none_or(|keys| keys.number < first));
        self.sequence = first - 1;
        match &mut self.attempt {
            Some(attempt) => *attempt += 1,
            None => self.over = true,
        }
        self.sent = before;
        self.discarded(dropped);
        self.typed.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CHANGES, Sent, rows::tests as rows};
    use togle_session::INPUT_BYTES;

    fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    fn all(live: &mut LiveTerminal, now: Instant) -> Vec<LiveRequest> {
        std::iter::from_fn(|| live.due(now).unwrap()).collect()
    }

    #[test]
    fn keys_go_out_at_once_and_do_not_wait_for_each_other() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 5, true, start);
        assert!(all(&mut live, start).is_empty() && !live.typing());
        for (at, key) in ["l", "s", "\r"].into_iter().enumerate() {
            assert!(live.type_keys(key));
            assert!(live.wait(start).is_zero());
            let sent = all(&mut live, start);
            assert_eq!(sent.len(), 1);
            let request = &sent[0].request;
            assert_eq!(request["op"], "sync");
            assert_eq!(request["input"], key);
            assert_eq!(request["sequence"], at + 1);
            assert_eq!(request["from"], 5);
        }
        // The next screen says which of them the program has.
        live.came(Some(6), Some(2), start);
        assert!(live.typing());
        live.came(Some(7), Some(3), start);
        assert!(!live.typing());
        live.check(start + ANSWERS).unwrap();
    }

    #[test]
    fn partial_receipts_release_only_a_contiguous_prefix_and_count_unsent_bytes() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, true, start);
        let mut ids = Vec::new();
        for key in ["a", "é", "xyz"] {
            assert!(live.type_keys(key));
            ids.push(live.due(start).unwrap().unwrap().id);
        }
        assert!(live.type_keys("!"));
        assert_eq!(live.pending_bytes(), 7);
        // A later request can answer first, leaving a gap.
        assert!(live.answers(&ids[1]));
        assert_eq!(live.pending_bytes(), 7);
        live.came(None, Some(1), start);
        assert_eq!(live.pending_bytes(), 4);
        live.came(None, Some(3), start);
        assert_eq!(live.pending_bytes(), 1);
        live.came(None, Some(2), start);
        assert_eq!(live.pending_bytes(), 1);
        let last = live.due(start).unwrap().unwrap();
        assert!(live.answers(&last.id));
        assert_eq!(live.pending_bytes(), 0);
    }

    /// A view of a host that sends changes, at its first screen.
    fn building(now: Instant) -> LiveTerminal {
        let first = rows::shown(1, 0, &["one", "two", "$ "]);
        let mut open = rows::frame(&mut Sent::default(), &first);
        open["changes"] = json!(CHANGES);
        let screens = Screens::opened(&open).unwrap().1;
        LiveTerminal::new("a".into(), 1, true, now).with_screens(screens)
    }

    /// A later screen with a mistake in it.
    fn wrong(number: u64, whole: bool) -> Value {
        let mut host = Sent::default();
        rows::frame(&mut host, &rows::shown(1, 0, &["one", "two", "$ "]));
        if !whole {
            host.confirmed(1);
        }
        let next = rows::shown(number, 0, &["one", "two", "$ l"]);
        let mut frame = rows::frame(&mut host, &next);
        assert_eq!(frame["rows"]["base"].is_null(), whole);
        frame["data"] = json!(format!("{}x", frame["data"].as_str().unwrap()));
        frame["sequence"] = json!(number);
        frame["taken"] = json!(1);
        frame
    }

    #[test]
    fn a_screen_that_does_not_fit_is_asked_for_at_most_once_a_second() {
        let start = Instant::now();
        let mut live = building(start);
        assert_eq!(live.wait(start), BEAT);
        let mut asked = Vec::new();
        for step in 0..50 {
            let now = start + ms(100 * step);
            let frame = wrong(2 + step, false);
            let rest = live.rebuilt(&frame, now).unwrap();
            // All that it says beside its picture still counts.
            assert_eq!((&rest["reset"], &rest["data"]), (&json!(false), &json!("")));
            assert_eq!(rest["sequence"], 2 + step);
            assert!(rest["taken"].is_null() && rest["rows"].is_null());
            for sent in all(&mut live, now) {
                assert_eq!(sent.request["from"], 1, "only a complete screen");
                if sent.request["whole"] == true {
                    asked.push(100 * step);
                }
                assert!(live.answers(&sent.id));
            }
        }
        assert_eq!(asked, [0, 1_000, 2_000, 3_000, 4_000]);
        // The next keys take the question with them.
        let now = start + ms(4_950);
        assert_eq!(live.wait(now), ms(50));
        assert!(live.type_keys("l"));
        assert!(live.due(now).unwrap().unwrap().request["whole"].is_null());
        assert!(live.type_keys("s"));
        let sent = live.due(start + ms(5_000)).unwrap().unwrap();
        assert_eq!(
            (&sent.request["op"], &sent.request["whole"]),
            (&json!("sync"), &json!(true))
        );

        // The whole one ends it.
        let last = rows::shown(60, 0, &["one", "two", "$ ls"]);
        let frame = rows::frame(&mut Sent::default(), &last);
        let shows = live.rebuilt(&frame, now).unwrap();
        assert_eq!(shows["data"], last.rows.text());
        live.came(Some(60), Some(2), now);
        assert!(live.check(start + ms(14_000)).is_ok());
        // One from before it says nothing.
        assert!(live.rebuilt(&wrong(59, true), now).is_none());
    }

    #[test]
    fn a_whole_screen_that_does_not_fit_is_never_asked_for_again() {
        let start = Instant::now();
        let mut live = building(start);
        // The host sends the same one again after three seconds.
        for at in [0, 3_000, 6_000, 9_000] {
            let now = start + ms(at);
            let frame = wrong(2, true);
            assert_eq!(live.rebuilt(&frame, now).unwrap()["reset"], false);
            for sent in all(&mut live, now) {
                assert_eq!(sent.request["op"], "keep");
                assert!(sent.request["whole"].is_null());
                assert!(live.answers(&sent.id));
            }
            assert!(live.check(now).is_ok());
        }
        // Nobody types on into a terminal without its screen.
        assert!(live.check(start + ANSWERS).is_err());
    }

    #[test]
    fn a_change_that_nobody_agreed_on_stays_for_its_reader_to_refuse() {
        let now = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 1, true, now);
        let frame = wrong(2, true);
        assert_eq!(*live.rebuilt(&frame, now).unwrap(), frame);
        // So does one of a different view.
        let mut live = building(now);
        let mut other = wrong(2, false);
        other["lease"] = json!("b");
        assert_eq!(*live.rebuilt(&other, now).unwrap(), other);
        assert_eq!(live.wait(now), BEAT);
    }

    #[test]
    fn long_words_go_in_pieces_and_keep_key_sequences_whole() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, true, start);
        let words = format!("{}\x1b[A{}", "x".repeat(INPUT_BYTES - 1), "y".repeat(9));
        assert!(live.type_keys(&words));
        assert!(!live.type_keys(&"z".repeat(WORDS)));
        let sent = all(&mut live, start);
        let input = |at: usize| sent[at].request["input"].as_str().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(input(0).len(), INPUT_BYTES - 1);
        assert!(input(1).starts_with("\x1b[A"));
    }

    #[test]
    fn coalescing_a_paste_and_a_click_keeps_the_click_in_one_request() {
        let now = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, true, now);
        let click = togle_session::Wheel::Mouse.click((237, 151)).unwrap();
        let prefix = "p".repeat(INPUT_BYTES - click.len() + 1);
        assert!(live.type_keys(&prefix) && live.type_keys(&click));
        let sent = all(&mut live, now);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].request["input"], prefix);
        assert_eq!(sent[1].request["input"], click);
    }

    #[test]
    fn the_host_hears_of_screens_in_groups_and_now_and_then_without() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, true, start);
        live.came(Some(1), None, start);
        assert_eq!(live.wait(start), CONFIRMS);
        assert!(all(&mut live, start).is_empty());
        for screen in 2..=TOGETHER as u64 {
            live.came(Some(screen), None, start);
        }
        let sent = all(&mut live, start);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].request["op"], "keep");
        assert_eq!(sent[0].request["from"], TOGETHER);
        assert!(live.answers(&sent[0].id) && !live.answers(&sent[0].id));

        assert_eq!(live.wait(start), BEAT);
        for keeps in [true, false] {
            live.keep_yolo(keeps);
            let sent = all(&mut live, start);
            assert_eq!(sent[0].request["keepYolo"], keeps);
            assert!(live.answers(&sent[0].id));
            assert_eq!(live.wait(start), if keeps { YOLO_BEAT } else { BEAT });
        }
        assert!(all(&mut live, start + BEAT - ms(1)).is_empty());
        assert_eq!(all(&mut live, start + BEAT).len(), 1);
        // No answer to that one.
        live.check(start + BEAT + ANSWERS - ms(1)).unwrap();
        assert!(live.check(start + BEAT + ANSWERS).is_err());
    }

    #[test]
    fn only_typing_carries_the_latest_size_even_to_an_older_host() {
        let start = Instant::now();
        for attempts in [false, true] {
            let mut live = LiveTerminal::new("a".into(), 0, attempts, start);
            live.resize(Some((90, 30)));
            assert!(all(&mut live, start).is_empty());
            let now = start + BEAT;
            let keep = live.due(now).unwrap().unwrap();
            assert_eq!(keep.request["op"], "keep");
            assert!(keep.request.get("size").is_none());
            for wheel in [
                Wheel::Mouse,
                Wheel::MouseBytes,
                Wheel::Arrows,
                Wheel::Keypad,
            ] {
                assert!(live.type_keys(&wheel.keys(-3, (0, 0)).unwrap()));
                let scroll = live.due(now).unwrap().unwrap();
                assert_eq!(scroll.request["op"], "sync");
                assert!(scroll.request.get("size").is_none());
            }
            live.resize(Some((100, 31)));
            for key in ["a", "b"] {
                assert!(live.type_keys(key));
                let sync = live.due(now).unwrap().unwrap();
                assert_eq!(sync.request["size"], json!({"cols": 100, "rows": 31}));
            }
            live.keep_yolo(true);
            assert!(
                live.due(now)
                    .unwrap()
                    .unwrap()
                    .request
                    .get("size")
                    .is_none()
            );
        }
    }

    #[test]
    fn a_view_with_another_size_tells_it_once_and_never_to_an_older_host() {
        let start = Instant::now();
        let mut old = LiveTerminal::new("a".into(), 0, true, start).with_size(false, (52, 32));
        old.shows((46, 28));
        assert!(all(&mut old, start).is_empty());
        assert!(old.due(start + BEAT).unwrap().unwrap().request["size"].is_null());

        let mut live = LiveTerminal::new("a".into(), 0, true, start).with_size(true, (52, 32));
        live.shows((52, 32));
        assert!(all(&mut live, start).is_empty(), "the host has it already");
        live.shows((46, 28));
        assert_eq!(live.wait(start), Duration::ZERO);
        let sent = all(&mut live, start);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].request["op"], "keep");
        assert_eq!(sent[0].request["size"], json!({"cols": 46, "rows": 28}));
        live.shows((46, 28));
        assert!(all(&mut live, start).is_empty());

        // A swipe says nothing about the size, so the word goes out after it.
        live.shows((90, 14));
        assert!(live.type_keys(&Wheel::Mouse.keys(-3, (0, 0)).unwrap()));
        let sent = all(&mut live, start);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].request["op"], "sync");
        assert!(sent[0].request["size"].is_null());
        assert_eq!(sent[1].request["size"], json!({"cols": 90, "rows": 14}));
    }

    #[test]
    fn discarded_local_bytes_wait_for_the_accepted_prefix_and_stay_on_this_lease() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("first".into(), 0, true, start);
        assert!(live.type_keys("ok"));
        let _prefix = live.due(start).unwrap().unwrap();
        assert!(live.type_keys("bad"));
        let refused = live.due(start).unwrap().unwrap();
        assert!(live.type_keys("more"));
        assert!(live.turned_away(&refused.id));
        live.discarded("tail\r".len() as u64);
        assert_eq!(live.pending_bytes(), 2);
        assert_eq!(live.read(1), 1);
        live.came(None, Some(1), start);
        assert_eq!(live.read(2), 14);
        assert_eq!(live.read(2), 14);
        assert!(all(&mut live, start).is_empty());
        assert!(live.type_keys("x"));
        let sent = all(&mut live, start);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].request["input"], "x");
        assert_eq!(sent[0].request["sequence"], 2);
        assert_eq!(live.read(3), 15);
        let mut other = LiveTerminal::new("second".into(), 0, true, start);
        assert_eq!(other.read(1), 1);
    }

    #[test]
    fn keys_that_the_host_turned_away_are_gone_and_later_ones_count_on() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, true, start);
        let mut ids = Vec::new();
        for key in ["a", "b", "c"] {
            live.type_keys(key);
            ids.extend(all(&mut live, start).into_iter().map(|sent| sent.id));
        }
        live.type_keys("d");
        assert!(!live.turned_away("other") && live.unsent());
        assert!(live.turned_away(&ids[1]) && !live.unsent());
        assert_eq!(live.pending_bytes(), 1);
        // The host took the first one. Its next screen says so.
        assert!(live.typing() && live.read(0) == 0);
        live.came(None, Some(1), start);
        assert!(!live.typing() && all(&mut live, start).is_empty());
        assert_eq!(live.pending_bytes(), 0);
        // The three others are done with as soon as the first one is.
        assert_eq!(live.read(1), 4);
        live.type_keys("e");
        let sent = all(&mut live, start);
        assert_eq!(sent[0].request["sequence"], 2);
        assert_eq!(sent[0].request["input"], "e");
        assert_eq!((live.read(1), live.read(2)), (4, 5));
    }

    #[test]
    fn keys_after_a_refusal_say_that_they_are_another_attempt() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, true, start);
        for attempt in 0..3 {
            live.type_keys("a");
            live.type_keys("b");
            let sent = all(&mut live, start);
            assert_eq!(sent[0].request["attempt"], attempt);
            assert_eq!(sent[0].request["sequence"], 1);
            assert!(live.turned_away(&sent[0].id));
            // A second refusal of the same keys starts nothing new.
            assert!(!live.turned_away(&sent[0].id));
        }
        live.check(start).unwrap();
        assert!(live.goes_on());
    }

    #[test]
    fn a_host_that_does_not_count_refusals_gets_no_keys_after_one() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, false, start);
        live.type_keys("a");
        let sent = all(&mut live, start);
        assert!(sent[0].request.get("attempt").is_none());
        live.check(start).unwrap();
        assert!(live.turned_away(&sent[0].id));
        assert!(!live.goes_on() && !live.type_keys("b"));
        assert!(all(&mut live, start).is_empty());
        let error = live.check(start).unwrap_err().to_string();
        assert!(error.contains("Update Togle there"), "{error}");
    }
}
