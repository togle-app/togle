//! Local phone drafts. Preserve the existing three-column records for older
//! installations, with optional excerpts stored under the same exact key.
use super::{
    DRAFT_LIMIT,
    inbox::Papers,
    vault::{Record, Vault},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_reach::{ChatLine, DeviceAction, DeviceChat, DeviceReplyState};
use togle_session::{Quote, quote};

/// How many replies can wait on this phone for their computers.
pub(super) const QUEUED: usize = 60;
/// They stand with the ones that wait for a word from their computer.
const OUTGOING: usize = QUEUED + DRAFT_LIMIT;
/// How many finished messages stay hidden by their id. A computer keeps as
/// many receipts.
const DISMISSED: usize = 48;
const NOT_SENT_BEFORE: &str = "Not sent before this phone was paired again.";
const UNSURE_BEFORE: &str = "This may have arrived before this phone was paired again. Check the conversation before you send it again.";
/// A computer without receipts shows a message that it took within this time.
const PLACED: Duration = Duration::from_secs(30);

pub(super) type DraftMap = BTreeMap<(String, String), ChatDraft>;

/// Whom the drafts of a phone are for: its account, the computer that manages
/// its group, and its own key, which is a new one after every pairing.
pub(super) type Scope = [String; 3];

/// Whether both stand for one phone, maybe from before it was paired again.
pub(super) fn same_group(one: &Scope, other: &Scope) -> bool {
    one[..2] == other[..2]
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct ChatDraft {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quote>,
}

impl ChatDraft {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.quote.is_none()
    }

    pub fn words(&self) -> String {
        quote::reply_words(self.quote.as_ref(), &self.text)
    }
}

/// A message from this phone, until the conversation on its computer has it.
#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct OutgoingReply {
    pub host: String,
    pub task: String,
    pub id: String,
    /// When it first went out. With the same time and ID it can go out again
    /// without a second copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// `at` belongs to a try that left nothing at the computer so far. Only
    /// then it can get another time.
    #[serde(skip)]
    pub first_try: bool,
    /// Its session, as the computer calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// It waits on this phone until its computer is back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
    /// Why it waits no longer and still did not go out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// This phone was paired again since. Only a person sends it now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(flatten)]
    pub draft: ChatDraft,
    pub acknowledged: bool,
    /// Why its computer does not have it.
    #[serde(skip)]
    pub problem: Option<String>,
    /// When a computer without receipts took it.
    #[serde(skip)]
    pub taken: Option<Instant>,
    /// The lines with the same words from before.
    #[serde(skip)]
    pub known: Vec<String>,
}

impl OutgoingReply {
    pub fn belongs_to(&self, host: &str, task: &str) -> bool {
        self.host == host && self.task == task
    }

    /// It still goes out by itself.
    pub fn waits(&self) -> bool {
        self.queued && self.failed.is_none()
    }

    /// Its computer knows this phone by a new key now, and says nothing about
    /// what the old one sent.
    fn hold(&mut self) {
        self.held = true;
        self.queued = false;
        self.failed = None;
        self.acknowledged = false;
    }

    /// Why a reply that is held needs a person.
    pub fn held_note(&self) -> Option<&'static str> {
        let note = match self.at {
            None => NOT_SENT_BEFORE,
            Some(_) => UNSURE_BEFORE,
        };
        self.held.then_some(note)
    }

    /// The same message once more. With the same time and ID its computer
    /// takes it only once. One that was held is a new message for it.
    pub fn again(&mut self, chat: &DeviceChat) -> Option<DeviceAction> {
        let ChatDraft { text, quote } = self.draft.clone();
        if self.held {
            let action = DeviceAction::reply_with_quote(text, quote).ok()?;
            let DeviceAction::Send { id, at, .. } = &action else {
                return None;
            };
            self.id.clone_from(id);
            self.at = Some(*at);
            self.first_try = true;
            self.session = Some(chat.task.clone());
            self.known = same_words(&chat.activity, &self.draft.words()).collect();
            self.held = false;
            return Some(action);
        }
        let at = self.at?;
        self.problem = None;
        let id = self.id.clone();
        Some(DeviceAction::Send {
            id,
            at,
            text,
            quote,
        })
    }

    /// Compares it with a new report. Returns whether the conversation shows
    /// it without this copy.
    pub fn settled(&mut self, chat: &DeviceChat) -> bool {
        if self.held {
            return false;
        }
        let Some(receipts) = &chat.receipts else {
            // Someone may have said the same before, and a reply that waits
            // goes out once more under its own ID.
            return !self.queued && self.placed(chat);
        };
        let receipt = receipts.iter().find(|receipt| receipt.id == self.id);
        let state = receipt.map(|receipt| receipt.state);
        self.acknowledged = state == Some(DeviceReplyState::Queued);
        if state.is_some() {
            self.problem = None;
            self.queued = false;
            self.failed = None;
        }
        // The report that says so has the message in it.
        state == Some(DeviceReplyState::Delivered)
    }

    /// Without receipts, only its words tell that it is there.
    fn placed(&self, chat: &DeviceChat) -> bool {
        let words = plain(&self.draft.words());
        let queue = chat.queue.iter().flat_map(|queue| &queue.messages);
        let mut queue = queue.map(|text| plain(text));
        let waits = queue.any(|text| match text.strip_suffix('…') {
            Some(start) => words.starts_with(start.trim_end()),
            None => text == words,
        });
        waits
            || same_words(&chat.activity, &words).any(|line| !self.known.contains(&line))
            || self.acknowledged && self.taken.is_none_or(|at| at.elapsed() >= PLACED)
    }
}

/// One space stands for every run of spaces and new lines.
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Names the lines in which a person already said this.
pub(super) fn same_words(lines: &[ChatLine], words: &str) -> impl Iterator<Item = String> {
    let words = plain(words);
    let said = lines
        .iter()
        .filter(move |line| line.kind == "you" && plain(&line.text) == words);
    said.map(|line| match &line.cursor {
        Some(cursor) => cursor.clone(),
        None => line.meta.at.unwrap_or_default().to_string(),
    })
}

/// Hides a message for good that its computer still lists.
pub(super) fn dismiss(dismissed: &mut Vec<String>, id: &str) {
    dismissed.retain(|known| known != id);
    dismissed.push(id.to_owned());
    let over = dismissed.len().saturating_sub(DISMISSED);
    dismissed.drain(..over);
}

fn reply_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Deserialize, Serialize)]
pub(super) struct Drafts {
    pub scope: Scope,
    drafts: Vec<(String, String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    quotes: Vec<(String, String, Quote)>,
    #[serde(default)]
    outgoing: Vec<OutgoingReply>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dismissed: Vec<String>,
    /// The replies to letters that their computers do not have yet.
    #[serde(default, skip_serializing_if = "Papers::is_empty")]
    pub letters: Papers,
    /// The phone had some, and nobody could read them.
    #[serde(skip)]
    pub lost: bool,
}

/// What a phone kept from the last time.
#[derive(Default)]
pub(super) struct Restored {
    pub drafts: DraftMap,
    pub outgoing: Vec<OutgoingReply>,
    pub dismissed: Vec<String>,
    pub letters: Papers,
}

impl Drafts {
    /// What this phone kept for its group. After a new pairing with the same
    /// computer, no reply goes out by itself. Another account and another
    /// managing computer get nothing.
    pub fn open(vault: &Vault, scope: Scope) -> Self {
        let saved = vault.read(Record::Drafts).and_then(|data| {
            let saved = data.map(|data| serde_json::from_str::<Self>(&data));
            Ok(saved.transpose()?)
        });
        let Ok(saved) = saved else {
            // The app starts without them.
            vault.set_aside(Record::Drafts);
            return Self {
                lost: true,
                ..Self::empty(scope)
            };
        };
        let Some(mut saved) = saved.filter(|saved| same_group(&saved.scope, &scope)) else {
            return Self::empty(scope);
        };
        if saved.scope != scope {
            saved.scope = scope;
            saved.outgoing.iter_mut().for_each(OutgoingReply::hold);
            // Another permission never shows the words again.
            saved.letters.clear();
        }
        saved
    }

    fn empty(scope: Scope) -> Self {
        Self {
            scope,
            drafts: Vec::new(),
            quotes: Vec::new(),
            outgoing: Vec::new(),
            dismissed: Vec::new(),
            letters: Papers::new(),
            lost: false,
        }
    }

    pub fn capture(
        scope: Scope,
        drafts: &DraftMap,
        outgoing: &[OutgoingReply],
        dismissed: &[String],
    ) -> anyhow::Result<Self> {
        let mut saved = Self::empty(scope);
        for ((host, task), draft) in drafts.iter().filter(|(_, draft)| !draft.is_empty()) {
            saved
                .drafts
                .push((host.clone(), task.clone(), draft.text.clone()));
            if let Some(quote) = &draft.quote {
                saved
                    .quotes
                    .push((host.clone(), task.clone(), quote.clone()));
            }
        }
        anyhow::ensure!(
            saved.drafts.len() <= DRAFT_LIMIT && outgoing.len() <= OUTGOING,
            "Send or clear a saved draft to make space."
        );
        saved.outgoing = outgoing.to_owned();
        saved.dismissed = dismissed.to_owned();
        Ok(saved)
    }

    pub fn restore(self, devices: &[(String, String)]) -> Restored {
        let known = |host: &str, task: &str| {
            (1..=200).contains(&task.len()) && devices.iter().any(|(id, _)| id == host)
        };
        let mut quotes: BTreeMap<_, _> = self
            .quotes
            .into_iter()
            .take(DRAFT_LIMIT)
            .map(|(host, task, quote)| ((host, task), quote))
            .collect();
        let drafts = self
            .drafts
            .into_iter()
            .take(DRAFT_LIMIT)
            .filter(|(host, task, text)| {
                known(host, task) && text.chars().count() <= quote::REPLY_LIMIT
            })
            .filter_map(|(host, task, text)| {
                let key = (host, task);
                let draft = ChatDraft {
                    text,
                    quote: quotes.remove(&key),
                };
                (!draft.is_empty()).then_some((key, draft))
            })
            .collect();
        let outgoing = self
            .outgoing
            .into_iter()
            .take(OUTGOING)
            .filter(|reply| {
                known(&reply.host, &reply.task)
                    && !reply.draft.text.trim().is_empty()
                    && quote::fits_reply(&reply.draft.text)
                    && reply_id(&reply.id)
            })
            .collect();
        let dismissed = self.dismissed.into_iter().filter(|id| reply_id(id));
        Restored {
            drafts,
            outgoing,
            dismissed: dismissed.take(DISMISSED).collect(),
            letters: self.letters,
        }
    }
}

/// The draft of a conversation. A phone keeps [`DRAFT_LIMIT`] of them, and the
/// empty ones make room first.
pub(super) fn open<'a>(
    drafts: &'a mut DraftMap,
    host: &str,
    task: &str,
) -> Option<&'a mut ChatDraft> {
    let key = (host.to_owned(), task.to_owned());
    if !drafts.contains_key(&key) && drafts.len() >= DRAFT_LIMIT {
        drafts.retain(|_, draft| !draft.is_empty());
        if drafts.len() >= DRAFT_LIMIT {
            return None;
        }
    }
    Some(drafts.entry(key).or_default())
}

/// Re-key pre-upgrade drafts once, after a writable session has been
/// verified. Existing drafts for the new key always win.
pub(super) fn bind_legacy(
    drafts: &mut DraftMap,
    outgoing: &mut [OutgoingReply],
    host: &str,
    task: &str,
    key: &str,
) -> bool {
    if key == task {
        return false;
    }
    let from = (host.to_owned(), task.to_owned());
    let to = (host.to_owned(), key.to_owned());
    let mut changed = false;
    if !drafts.contains_key(&to)
        && let Some(draft) = drafts.remove(&from)
    {
        drafts.insert(to, draft);
        changed = true;
    }
    for reply in outgoing
        .iter_mut()
        .filter(|reply| reply.belongs_to(host, task))
    {
        reply.task = key.to_owned();
        changed = true;
    }
    changed
}

/// A failed save must still block development reloads. Delay the retry
/// so a full disk or unavailable vault cannot trigger a write every frame.
pub(super) fn retry_after_save(saved: bool) -> Option<Instant> {
    (!saved).then(|| Instant::now() + Duration::from_secs(5))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn devices() -> Vec<(String, String)> {
        vec![("a".into(), "host".into()), ("b".into(), "host".into())]
    }
    #[test]
    fn read_old_text_drafts_with_no_quote_and_bind_once() {
        let saved:Drafts=serde_json::from_value(json!({"scope":["a","b","c"],
            "drafts":[["a","1","first"],["b","1","other host"],["x","1","gone"]],
            "outgoing":[{"host":"a","task":"1","id":"000000000000000000000001","text":"sent","acknowledged":false}]})).unwrap();
        let Restored {
            mut drafts,
            mut outgoing,
            dismissed,
            ..
        } = saved.restore(&devices());
        assert_eq!(drafts.len(), 2);
        assert!(dismissed.is_empty() && outgoing[0].at.is_none());
        assert!(!outgoing[0].queued && outgoing[0].session.is_none());
        assert!(bind_legacy(
            &mut drafts,
            &mut outgoing,
            "a",
            "1",
            "thread/first"
        ));
        assert!(!bind_legacy(
            &mut drafts,
            &mut outgoing,
            "a",
            "1",
            "thread/other"
        ));
        assert!(outgoing[0].belongs_to("a", "thread/first"));
        assert!(outgoing[0].draft.quote.is_none());
        assert_eq!(drafts[&("b".into(), "1".into())].text, "other host");
        assert_eq!(drafts[&("a".into(), "thread/first".into())].text, "first");
    }

    #[test]
    fn restart_keeps_quote_only_and_queued_reply_with_their_own_sessions() {
        let draft = ChatDraft {
            text: String::new(),
            quote: Quote::from_visible_text("one\nline"),
        };
        let mut drafts = DraftMap::new();
        let key = ("a".into(), "thread/one".into());
        drafts.insert(key.clone(), draft.clone());
        let queued = OutgoingReply {
            host: "b".into(),
            task: "thread/two".into(),
            id: "f".repeat(24),
            at: Some(1_700_000_000_000),
            session: Some("2".into()),
            queued: true,
            failed: Some("The message queue is full.".into()),
            draft: ChatDraft {
                text: "界".repeat(4000),
                ..draft
            },
            problem: Some("Not sent.".into()),
            ..OutgoingReply::default()
        };
        let sent = std::slice::from_ref(&queued);
        let hidden = ["a".repeat(24), "not an ID".to_owned()];
        let saved = Drafts::capture(Default::default(), &drafts, sent, &hidden).unwrap();
        let saved: Drafts = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        let Restored {
            drafts: restored,
            outgoing,
            dismissed,
            ..
        } = saved.restore(&devices());
        assert_eq!(restored, drafts);
        assert_eq!(dismissed, hidden[..1]);
        assert_eq!(outgoing[0].draft, queued.draft);
        assert_eq!(outgoing[0].at, queued.at);
        assert_eq!(outgoing[0].session, queued.session);
        assert!(outgoing[0].queued && !outgoing[0].waits());
        assert_eq!(outgoing[0].failed, queued.failed);
        assert!(outgoing[0].problem.is_none());
        assert!(
            outgoing[0]
                .draft
                .words()
                .starts_with("Replying to “one line”: 界")
        );
        assert!(!outgoing[0].belongs_to("a", "thread/one"));
    }

    #[test]
    fn a_failed_checkpoint_does_not_lose_dirty_drafts_or_enable_reload() {
        let mut drafts = DraftMap::new();
        for i in 0..=DRAFT_LIMIT {
            drafts.insert(
                ("a".into(), i.to_string()),
                ChatDraft {
                    text: "draft".into(),
                    quote: None,
                },
            );
        }
        let saved = Drafts::capture(Default::default(), &drafts, &[], &[]);
        assert!(saved.is_err());
        assert!(retry_after_save(saved.is_ok()).is_some_and(|retry| retry > Instant::now()));
        assert_eq!(drafts.len(), DRAFT_LIMIT + 1);
        assert!(retry_after_save(true).is_none());
    }
    fn report(value: serde_json::Value) -> DeviceChat {
        let mut report = json!({"task": "1", "activity": []});
        let fields = report.as_object_mut().unwrap();
        fields.extend(value.as_object().unwrap().clone());
        serde_json::from_value(report).unwrap()
    }

    #[test]
    fn a_receipt_decides_what_becomes_of_a_message() {
        let mut sent = OutgoingReply {
            id: "a".repeat(24),
            problem: Some("The computer did not confirm the message.".into()),
            ..OutgoingReply::default()
        };
        let receipt = |state: &str| {
            let id = "a".repeat(24);
            report(json!({"receipts": [{"id": id, "state": state}]}))
        };
        assert!(!sent.settled(&report(json!({"receipts": []}))));
        assert!(sent.problem.is_some());
        assert!(!sent.settled(&receipt("queued")));
        assert!(sent.acknowledged && sent.problem.is_none());
        assert!(!sent.settled(&receipt("unconfirmed")));
        assert!(!sent.acknowledged);
        assert!(sent.settled(&receipt("delivered")));
        // The computer took it once and does not know it any more.
        sent.acknowledged = true;
        assert!(!sent.settled(&report(json!({"receipts": []}))));
        assert!(!sent.acknowledged);
    }

    #[test]
    fn a_reply_that_waits_here_goes_once_its_computer_has_it() {
        let id = "a".repeat(24);
        let mut waits = OutgoingReply {
            id: id.clone(),
            queued: true,
            draft: ChatDraft {
                text: "Go on".into(),
                quote: None,
            },
            ..OutgoingReply::default()
        };
        // Someone said the same before.
        let said = json!([{"kind": "you", "text": "Go on", "cursor": "1"}]);
        assert!(!waits.settled(&report(json!({"activity": said}))));
        assert!(!waits.settled(&report(json!({"activity": said, "receipts": []}))));
        assert!(waits.waits());
        // The answer to the first try got lost on its way here.
        let receipt = |state: &str| report(json!({"receipts": [{"id": id, "state": state}]}));
        waits.failed = Some("Delivery could not be confirmed.".into());
        assert!(!waits.waits());
        assert!(!waits.settled(&receipt("queued")));
        assert!(!waits.queued && waits.acknowledged && waits.failed.is_none());
        waits.queued = true;
        assert!(waits.settled(&receipt("delivered")));
    }

    #[test]
    fn without_receipts_a_message_goes_once_its_words_show() {
        let row = |cursor: &str, text: &str| json!({"kind": "you", "text": text, "cursor": cursor});
        let before = report(json!({"activity": [row("1", "Try again")]}));
        let mut sent = OutgoingReply {
            draft: ChatDraft {
                text: "Try  again".into(),
                quote: None,
            },
            acknowledged: true,
            taken: Some(Instant::now()),
            known: same_words(&before.activity, "Try  again").collect(),
            ..OutgoingReply::default()
        };
        assert_eq!(sent.known, ["1"]);
        assert!(!sent.settled(&before));
        let after = json!({"activity": [row("1", "Try again"), row("2", "Try\nagain")]});
        assert!(sent.settled(&report(after)));
        let revision = "r".repeat(43);
        for (text, there) in [("Try again", true), ("Try…", true), ("Other", false)] {
            let queue = json!({"revision": revision, "messages": [text], "canSend": false});
            assert_eq!(
                sent.settled(&report(json!({"queue": queue}))),
                there,
                "{text}"
            );
        }
        sent.taken = Instant::now().checked_sub(PLACED);
        assert!(sent.settled(&before));
        // One that never got there stays until its words show.
        sent.acknowledged = false;
        assert!(!sent.settled(&before));
    }

    #[test]
    fn a_reply_from_before_a_new_pairing_goes_out_as_a_new_message() {
        let old = "a".repeat(24);
        let mut reply = OutgoingReply {
            id: old.clone(),
            queued: true,
            draft: ChatDraft {
                text: "Go on".into(),
                quote: None,
            },
            ..OutgoingReply::default()
        };
        reply.hold();
        assert!(!reply.waits());
        assert_eq!(reply.held_note(), Some(NOT_SENT_BEFORE));
        let said = json!([{"kind": "you", "text": "Go on", "cursor": "1"}]);
        let chat = report(json!({"activity": said, "receipts": []}));
        // Words that someone said before are no proof that it arrived.
        assert!(!reply.settled(&chat) && !reply.settled(&report(json!({"activity": said}))));
        let Some(DeviceAction::Send { id, at, text, .. }) = reply.again(&chat) else {
            panic!("nothing to send");
        };
        assert!(id != old && reply_id(&id) && text == "Go on");
        assert_eq!((&reply.id, reply.at), (&id, Some(at)));
        assert_eq!(reply.held_note(), None);
        assert_eq!(reply.known, ["1"]);
        // From now on it is a message as every other one.
        let Some(DeviceAction::Send {
            id: next, at: then, ..
        }) = reply.again(&chat)
        else {
            panic!("nothing to send");
        };
        assert_eq!((next, then), (id, at));
        reply.hold();
        assert_eq!(reply.held_note(), Some(UNSURE_BEFORE));
    }

    #[test]
    fn only_the_last_dismissed_messages_stay() {
        let mut dismissed = Vec::new();
        for index in 0..60 {
            dismiss(&mut dismissed, &index.to_string());
        }
        dismiss(&mut dismissed, "20");
        assert_eq!(dismissed.len(), DISMISSED);
        assert_eq!(dismissed.last().map(String::as_str), Some("20"));
        assert_eq!(dismissed.iter().filter(|id| *id == "20").count(), 1);
    }
}
