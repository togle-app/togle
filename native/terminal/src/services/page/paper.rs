//! The reply that someone writes. The computer of the letter keeps it too, so
//! every device that may open the letter has the same one.
use super::{LetterKey, Note, Offer, ServicePanel};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{InboxCommand, InboxNote, InboxRole, REPLY_LIMIT};

/// Someone who types gets this much time before their reply is kept.
const REST: Duration = Duration::from_millis(1200);

/// What someone writes about one letter.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Paper {
    pub reply: String,
    /// The box for the reply is open.
    pub writing: bool,
    /// The last text that an agent wrote into the box.
    pub given: String,
    /// The agent writes a reply. This many drafts were there before.
    pub drafting: Option<usize>,
    /// The computer of the letter holds a reply that this device may not see
    /// whole.
    pub locked: bool,
    /// What another device made of the reply while someone wrote here.
    pub other: Option<String>,
    /// What the agent wrote while the box had words. Only a press puts it
    /// there.
    pub suggested: Option<String>,
    /// The version and the text that the computer of the letter has. None
    /// while it said nothing, or when it keeps no replies.
    known: Option<(u64, String)>,
    /// The last text that went to it and did not come back with a new version,
    /// and whether it is still on its way.
    sent: Option<String>,
    out: bool,
    /// When someone typed last.
    typed: Option<Instant>,
    /// It did not take the text, so the next try waits.
    later: Option<Instant>,
}

impl Paper {
    /// Nothing here needs to stay.
    pub(super) fn is_blank(&self) -> bool {
        let text = self.reply.trim().is_empty();
        let kept = self
            .known
            .as_ref()
            .is_some_and(|(_, text)| !text.is_empty());
        let idle = !self.writing && self.drafting.is_none() && !self.locked;
        text && !kept && !self.out && idle && self.suggested.is_none()
    }

    /// Someone typed something that nothing else has.
    pub(super) fn has_input(&self) -> bool {
        let reply = self.reply.trim();
        match &self.known {
            Some((_, text)) => reply != text.trim(),
            None => !reply.is_empty() && reply != self.given.trim(),
        }
    }

    /// Puts a text of the agent into the box and returns the one before.
    pub(super) fn take(&mut self, words: &str) -> String {
        self.writing = true;
        self.given = words.to_owned();
        self.typed = None;
        std::mem::replace(&mut self.reply, words.to_owned())
    }

    /// Someone changed the text in the box.
    pub(super) fn typed(&mut self) {
        self.typed = Some(Instant::now());
        self.later = None;
    }

    /// Takes what the computer of the letter has. Words that only this window
    /// has never make room for others by themselves.
    pub(super) fn receive(&mut self, note: &InboxNote) {
        self.locked = note.locked;
        let arrived = self.sent.take_if(|sent| *sent == note.reply).is_some();
        if arrived {
            self.out = false;
        }
        let known = self.known.as_ref();
        if known.is_some_and(|(version, _)| *version == note.version) {
            return;
        }
        let known = self.known.replace((note.version, note.reply.clone()));
        let before = known.map(|(_, text)| text).unwrap_or_default();
        if arrived || note.reply == before || note.reply == self.reply {
            self.other = None;
        } else if self.reply.trim() == before.trim() {
            self.writing &= !note.reply.is_empty();
            self.reply.clone_from(&note.reply);
            self.other = None;
        } else {
            self.other = Some(note.reply.clone());
        }
    }

    /// What its computer should keep now, and the version that this replaces.
    /// Without `hurry` it waits until someone rests.
    fn due(&self, hurry: bool) -> Option<(u64, String)> {
        let (version, kept) = self.known.as_ref()?;
        let text = match self.reply.trim() {
            "" => "",
            _ => &self.reply,
        };
        let rests = self.typed.is_none_or(|typed| typed.elapsed() >= REST);
        let again = self.later.is_none_or(|later| later <= Instant::now());
        let free = !self.out && self.other.is_none() && !self.locked;
        let fits = text != kept && text.chars().count() <= REPLY_LIMIT;
        (free && fits && again && (rests || hurry)).then(|| (*version, text.to_owned()))
    }

    /// Its computer still has to get the text.
    pub(super) fn waits(&self) -> bool {
        self.out || self.due(true).is_some()
    }

    fn told(&mut self, text: String) {
        self.sent = Some(text);
        self.out = true;
    }

    pub(super) fn refused(&mut self) {
        self.out = false;
        self.later = Some(Instant::now() + 4 * REST);
    }

    /// Only this window has the text, because it is too long to share.
    pub(super) fn too_long(&self) -> bool {
        self.known.is_some() && self.reply.chars().count() > REPLY_LIMIT
    }

    /// Someone chose between the two texts that two devices wrote.
    pub(super) fn settle(&mut self, theirs: bool) -> Option<String> {
        let other = self.other.take()?;
        self.typed = None;
        theirs.then(|| {
            self.writing = !other.is_empty();
            std::mem::replace(&mut self.reply, other)
        })
    }
}

impl ServicePanel {
    /// Puts the reply that someone writes in line with the one that its
    /// computer has.
    pub(super) fn settle_replies(&mut self, client: &mut Client, followed: &[LetterKey]) {
        for key in followed {
            let view = self.talks.view(key);
            let Some(note) = view.and_then(|view| view.note.as_ref()) else {
                continue;
            };
            let blank = note.reply.is_empty() && !note.locked;
            if !blank || self.desk.papers.contains_key(key) {
                let paper = self.desk.papers.entry(key.clone()).or_default();
                paper.receive(note);
            }
        }
        let open = self.desk.open.as_ref().map(|kept| kept.key.clone());
        self.write_replies(client, |key| open.as_ref() != Some(key));
        self.desk.papers.retain(|_, paper| !paper.is_blank());
    }

    /// Lets the computers keep what someone wrote. For the letters that are in
    /// a hurry, that happens at once.
    fn write_replies(&mut self, client: &mut Client, hurry: impl Fn(&LetterKey) -> bool) {
        let papers = self.desk.papers.iter();
        let due = papers.filter_map(|(key, paper)| Some((key.clone(), paper.due(hurry(key))?)));
        for (key, (version, text)) in due.collect::<Vec<_>>() {
            let command = InboxCommand::Write {
                version,
                text: text.clone(),
            };
            if self.talks.get(&key).is_none() {
                continue;
            }
            let told = self.talks.tell(client, &key, command);
            let Some(paper) = self.desk.papers.get_mut(&key) else {
                continue;
            };
            match told {
                Ok(()) => {
                    paper.told(text);
                    if let Some(note) = self.talks.view(&key).and_then(|view| view.note.as_ref()) {
                        paper.receive(note);
                    }
                }
                Err(_) => paper.refused(),
            }
        }
    }

    /// The same for one letter, before someone looks its reply over or asks an
    /// agent about it.
    pub(super) fn write_reply_now(&mut self, client: &mut Client, key: &LetterKey) {
        self.write_replies(client, |one| one == key);
    }

    /// Puts a draft that the agent finished into the box.
    pub(super) fn settle_drafts(&mut self) {
        let papers = self.desk.papers.iter();
        let writes = papers.filter(|(_, paper)| paper.drafting.is_some());
        let writes: Vec<_> = writes.map(|(key, _)| key.clone()).collect();
        for key in writes {
            let talk = self.talks.get(&key).filter(|talk| !talk.busy());
            let Some(view) = talk.and_then(|talk| talk.view()) else {
                continue;
            };
            let mut drafts = view
                .turns
                .iter()
                .filter(|turn| turn.role == InboxRole::Draft);
            let count = drafts.clone().count();
            let words = drafts.next_back().map(|turn| turn.text.clone());
            let Some(paper) = self.desk.papers.get_mut(&key) else {
                continue;
            };
            let before = paper.drafting.take().unwrap_or(count);
            let Some(words) = words.filter(|_| count > before) else {
                continue;
            };
            if paper.reply.trim().is_empty() {
                let old = paper.take(&words);
                self.filled(key, old, &words);
            } else if paper.reply.trim() != words.trim() {
                paper.suggested = Some(words);
                self.events.push((key, "Suggested a reply"));
            }
        }
    }

    /// Puts the agent's other wording into the box, or drops it.
    pub(super) fn suggestion(&mut self, key: LetterKey, replace: bool) {
        let Some(paper) = self.desk.paper() else {
            return;
        };
        if let Some(words) = paper.suggested.take().filter(|_| replace) {
            let old = paper.take(&words);
            self.filled(key, old, &words);
        }
    }

    /// Someone has words in the box of this letter.
    pub(in crate::services) fn drafted(&self, key: &LetterKey) -> bool {
        let paper = self.desk.papers.get(key);
        paper.is_some_and(|paper| !paper.reply.trim().is_empty())
    }

    /// Opens a letter and puts a reply into its box that Geni wrote in the
    /// conversation about it.
    pub(crate) fn use_reply(&mut self, key: &LetterKey, words: &str) {
        self.reveal(key);
        let open = self.desk.open.as_ref().map(|kept| &kept.key);
        if open != Some(key) {
            self.desk.note = Some(Note::new("This message left the Inbox"));
            return;
        }
        let Some(paper) = self.desk.paper().filter(|paper| !paper.locked) else {
            return;
        };
        paper.suggested = None;
        let old = paper.take(words);
        self.filled(key.clone(), old, words);
    }

    /// Notes that a draft came into the box, and offers the text back that was
    /// there before.
    pub(super) fn filled(&mut self, key: LetterKey, old: String, new: &str) {
        if old.trim() == new.trim() {
            return;
        }
        if old.trim().is_empty() {
            self.events.push((key.clone(), "Drafted a reply"));
        }
        let undo = Offer::Write(key, old);
        self.desk.note = Some(Note::new("Draft added").offer("Undo", undo));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(version: u64, reply: &str) -> InboxNote {
        InboxNote {
            version,
            reply: reply.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_reply_of_another_device_arrives_while_nobody_types_here() {
        let mut paper = Paper::default();
        paper.receive(&note(1, "Hi Maya"));
        assert_eq!(paper.reply, "Hi Maya");
        assert!(!paper.has_input());
        paper.receive(&note(2, "Hi Maya, yes"));
        assert_eq!(paper.reply, "Hi Maya, yes");
        assert!(paper.other.is_none());
    }

    #[test]
    fn words_typed_here_never_make_room_by_themselves() {
        let mut paper = Paper::default();
        paper.receive(&note(1, ""));
        paper.reply = "Mine".into();
        paper.typed();
        paper.receive(&note(2, "Theirs"));
        assert_eq!(paper.reply, "Mine");
        assert_eq!(paper.other.as_deref(), Some("Theirs"));
        assert_eq!(
            paper.due(true),
            None,
            "nothing goes out before someone chooses"
        );
        assert_eq!(paper.settle(true).as_deref(), Some("Mine"));
        assert_eq!(paper.reply, "Theirs");
    }

    #[test]
    fn a_reply_goes_out_when_someone_rests_and_counts_once_it_arrived() {
        let mut paper = Paper::default();
        paper.receive(&note(1, ""));
        paper.reply = "Yes".into();
        paper.typed();
        assert_eq!(paper.due(false), None);
        assert_eq!(paper.due(true), Some((1, "Yes".into())));
        paper.told("Yes".into());
        assert_eq!(paper.due(true), None);
        paper.receive(&note(2, "Yes"));
        assert!(!paper.has_input() && paper.other.is_none());
    }

    #[test]
    fn a_host_without_notes_gets_no_reply() {
        let paper = Paper {
            reply: "Only here".into(),
            ..Paper::default()
        };
        assert_eq!(paper.due(true), None);
        assert!(paper.has_input());
        assert!(!paper.too_long());
    }
}
