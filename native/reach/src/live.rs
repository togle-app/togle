//! The viewer's side of a terminal on another device whose host sends each
//! new screen by itself. Keys go out without waiting for the ones before
//! them. No clock, socket or thread lives here.
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_session::terminal_chunk_len;

/// A host lets go of a viewer that says nothing for 24 seconds.
const BEAT: Duration = Duration::from_secs(8);
/// YOLO that was switched on from here ends after 5 seconds of silence.
const YOLO_BEAT: Duration = Duration::from_secs(2);
/// The host sends ten screens before it waits. It hears of them earlier.
const TOGETHER: usize = 4;
const CONFIRMS: Duration = Duration::from_millis(400);
/// A host that has not answered by now is gone.
const ANSWERS: Duration = Duration::from_secs(10);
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
    keeps_yolo: bool,
    /// The two above, as the host knows them.
    told: (Option<(u16, u16)>, bool),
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
            keeps_yolo: false,
            told: (None, false),
        }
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

    /// The columns and rows that this viewer has room for.
    pub fn resize(&mut self, size: Option<(u16, u16)>) {
        self.size = size;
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
            None
        } else {
            return Ok(None);
        };
        if let Some((cols, rows)) = self.size {
            request["size"] = json!({"cols": cols, "rows": rows});
        }
        self.told = (self.size, self.keeps_yolo);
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
        if !self.typed.is_empty() || self.told != (self.size, self.keeps_yolo) {
            return Duration::ZERO;
        }
        let beat = self.spoke + if self.keeps_yolo { YOLO_BEAT } else { BEAT };
        let next = match self.fresh {
            Some((count, _)) if count >= TOGETHER => now,
            Some((_, since)) => beat.min(since + CONFIRMS),
            None => beat,
        };
        next.saturating_duration_since(now)
    }

    /// Whether keys can still go out after the host turned some away.
    pub fn goes_on(&self) -> bool {
        !self.over
    }

    /// Fails once the host answers no more, or cannot take keys any more.
    pub fn check(&self, now: Instant) -> Result<()> {
        ensure!(self.goes_on(), OLD_HOST);
        let late = |sent: &Waiting| now.saturating_duration_since(sent.at) >= ANSWERS;
        ensure!(
            !self.waiting.front().is_some_and(late),
            "The other computer did not reply"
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
    fn a_new_size_is_told_once_and_goes_along_with_keys() {
        let start = Instant::now();
        let mut live = LiveTerminal::new("a".into(), 0, true, start);
        live.resize(Some((90, 30)));
        let sent = all(&mut live, start);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].request["size"], json!({"cols": 90, "rows": 30}));
        live.type_keys("a");
        let sent = all(&mut live, start);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].request["size"]["cols"], 90);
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
