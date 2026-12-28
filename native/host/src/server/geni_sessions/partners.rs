//! Sessions that work together. An agent asks through its tools, and a person
//! decides in the window. This is the one place that says what a session may
//! do with another one, also for Geni sessions and for paired computers. The
//! rules that need no running agent are in `geni::collab`.
use super::{Host, Known, now_millis, team, token};
use crate::{
    cli::partner::{Place, state_words},
    geni::collab::{Book, Earlier, Kept},
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};
use togle_session::{
    AgentGroups, PairedReply, Provider, SecretText,
    collab::{
        ANSWERED, ANSWERS, Answer, BAD_ID, Browse, Call, FULL, Got, HELD, HELD_FULL, Hold, Letter,
        NO_KEY, Partner, Party, READ_ONLY, Receipt, Request, Response, Right, SELF, SENDER, Seen,
        Sent, UNKNOWN, UNKNOWN_MESSAGE, USED, View, check, clean, only_confirms, own_id,
        with_header,
    },
    team::{Key, Receipt as Handed},
};

#[cfg(feature = "reach-setup")]
mod far;
#[cfg(feature = "reach-setup")]
pub(in crate::server) use far::Visitor;

#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "reach-setup"))]
mod wire;

/// Messages in one answer of `check_messages`, and in the window.
const RECENT: usize = 20;
const SHOWN: usize = 40;
const STOPPED: &str = "That session is not running. The person can open it in Togle. Use the same id when you send the message again.";
const NOT_SENT: &str = "The person did not send this message.";
const NO_ANSWER: &str = "That message only confirmed something. It needs no answer.";
const BY_LEAD: &str = "Change the linked sessions in the settings of the Geni session.";
const GONE: &str = "That session is no longer available.";
const DECIDED: &str = "This message no longer waits for you.";

pub(super) struct Desk {
    book: Book,
    #[cfg(feature = "reach-setup")]
    far: far::Far,
}

impl Desk {
    pub(super) fn new(root: &Path) -> Self {
        let mut book = Book::new(root);
        // Without a readable choice no agent gets the tools.
        crate::cli::tools::turn(!book.off().unwrap_or(true));
        Self {
            book,
            #[cfg(feature = "reach-setup")]
            far: far::Far::default(),
        }
    }
}

/// Another session that a session may use now.
#[derive(Clone, Debug)]
struct Reach {
    party: Party,
    project: String,
    right: Right,
    /// It follows from a Geni session.
    by_lead: bool,
}

/// The name of a session in the tools. It says nothing about sessions that
/// are not shared.
fn name(key: &Key) -> String {
    let host = key.host.as_deref().unwrap_or_default();
    let digest = Sha256::digest(format!("togle-session\n{host}\n{}", key.session));
    let digest: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("s-{digest}")
}

fn new_id() -> Result<String> {
    Ok(format!("m-{}", &token()?[..16]))
}

fn origin(letter: &str) -> PairedReply {
    PairedReply {
        device: SENDER.into(),
        membership: 0,
        request: letter.to_owned(),
    }
}

fn line(text: &str) -> String {
    team::cut(&crate::credentials::redacted(text, 240), 240)
}

fn sent(kept: &Kept) -> Sent {
    let note = match &kept.letter.receipt {
        Receipt::Held { why } => Some(why.for_agent().to_owned()),
        Receipt::Sending => {
            Some("Its computer has not answered yet. Call check_messages later.".into())
        }
        Receipt::Unknown => {
            Some("Nobody can say whether it arrived. Togle does not send it again.".into())
        }
        _ => None,
    };
    Sent {
        message: kept.letter.id.clone(),
        id: kept.own.clone(),
        to: name(&kept.letter.to.key),
        receipt: kept.letter.receipt.clone(),
        note,
        no_answer: kept.no_answer.clone(),
    }
}

/// Nobody sends while worker access is read only.
fn within(right: Right, read_only: bool) -> Right {
    if read_only { Right::Read } else { right }
}

fn of_link(read_only: bool) -> Right {
    if read_only { Right::Read } else { Right::Send }
}

fn named(known: Known) -> (Party, String) {
    let agent = known.agent;
    let party = Party {
        key: agent.key,
        title: agent.title,
        provider: agent.provider,
        computer: agent.computer,
    };
    (party, agent.project)
}

fn linked(link: &team::Linked) -> Party {
    Party {
        key: link.key.clone(),
        title: link.title.clone(),
        provider: link.provider,
        computer: link.computer.clone(),
    }
}

/// The row of this session, made when it is the first time.
fn row_of(rows: &mut Vec<Partner>, party: &Party, project: &str, by_lead: bool) -> usize {
    let at = rows.iter().position(|row| row.party.key == party.key);
    at.unwrap_or_else(|| {
        rows.push(Partner {
            party: party.clone(),
            project: project.to_owned(),
            account: None,
            may: None,
            lets: None,
            by_lead,
            pending: false,
        });
        rows.len() - 1
    })
}

impl Host {
    /// One call of a tool. The key says which session asks.
    pub(in crate::server) fn session_tool(&mut self, key: &SecretText, call: Call) -> Answer {
        let mut journals = self.cli.iter();
        let me = journals.find(|(_, journal)| journal.holds(&key.0));
        let Some(me) = me.map(|(id, _)| *id) else {
            return Answer::Refused {
                text: NO_KEY.into(),
            };
        };
        self.tool(me, call).unwrap_or_else(|error| Answer::Refused {
            text: line(&error.to_string()),
        })
    }

    fn tool(&mut self, me: u64, call: Call) -> Result<Answer> {
        match call {
            Call::ListSessions {} => self.list_partners(me),
            Call::ReadProgress { session, cursor } => {
                let key = self.reach(me, &session)?.party.key;
                match &key.host {
                    None => {
                        let journal = self.cli.get(&key.session).context(STOPPED)?;
                        Ok(Answer::Progress(journal.progress(cursor.as_deref())?))
                    }
                    Some(host) => self.progress_far(me, host, key.session, cursor),
                }
            }
            Call::SendMessage { session, text, id } => self.send_message(me, &session, &text, &id),
            Call::Reply {
                message,
                text,
                id,
                only_receipt,
            } => self.reply_message(me, &message, &text, &id, only_receipt),
            Call::CheckMessages { cursor } => self.check_mail(me, cursor),
            Call::Wait { ticket } => self.far_answer(me, &ticket),
        }
    }

    #[cfg(not(feature = "reach-setup"))]
    fn writes_here(&mut self, _from: &Key) -> Result<Option<bool>> {
        Ok(Some(true))
    }

    #[cfg(not(feature = "reach-setup"))]
    fn computer_of(&mut self, _from: &Key) -> Result<Option<togle_session::FromDevice>> {
        Ok(None)
    }

    #[cfg(not(feature = "reach-setup"))]
    fn no_answer_from(&mut self, _from: &Party) -> Result<Option<String>> {
        Ok(None)
    }

    #[cfg(not(feature = "reach-setup"))]
    fn progress_far(&mut self, _: u64, _: &str, _: u64, _: Option<String>) -> Result<Answer> {
        bail!("That computer is unavailable.")
    }

    #[cfg(not(feature = "reach-setup"))]
    fn far_answer(&mut self, _me: u64, _ticket: &str) -> Result<Answer> {
        bail!("That computer is unavailable.")
    }

    #[cfg(not(feature = "reach-setup"))]
    fn list_partners(&mut self, me: u64) -> Result<Answer> {
        Ok(Answer::Sessions {
            sessions: self.partners_seen(me)?,
            missing: Vec::new(),
        })
    }

    /// A session of this computer that still counts, running or not. It never
    /// waits for an agent that takes something in.
    fn stands(&self, groups: &AgentGroups, id: u64) -> bool {
        let row = match self.cli.get(&id) {
            Some(journal) => Some(&journal.session),
            None => self.saved.iter().find(|row| row.id == id),
        };
        !groups.archived.contains(&id) && row.is_some_and(|row| row.agent_item())
    }

    fn party(&self, groups: &AgentGroups, id: u64) -> Option<(Party, String)> {
        self.known_here(groups, id).map(named)
    }

    /// Whether this Geni session leads anyone now.
    fn leads_now(&self, lead: u64, team: &team::Team) -> bool {
        !team.paused && self.control.rests().is_none() && !self.profile_hidden(lead)
    }

    /// Everything that a session may use now, with the names of now.
    fn reaches(&mut self, me: u64) -> Result<Vec<Reach>> {
        let mut found = self.rights_of(me)?;
        let groups = self.groups.read()?.clone();
        for reach in &mut found {
            let key = &reach.party.key;
            if key.host.is_none()
                && let Some(now) = self.party(&groups, key.session)
            {
                (reach.party, reach.project) = now;
            }
        }
        Ok(found)
    }

    /// The same with the names of the time when a person allowed it. A Geni
    /// session has the rights of its links and no others.
    fn rights_of(&mut self, me: u64) -> Result<Vec<Reach>> {
        let groups = self.groups.read()?.clone();
        if !self.stands(&groups, me) {
            return Ok(Vec::new());
        }
        let mut found: Vec<Reach> = match self.leading.book.lead(me)?.cloned() {
            Some(team) if !self.leads_now(me, &team) => return Ok(Vec::new()),
            Some(team) => {
                let links = team.links.iter();
                links
                    .map(|link| Reach {
                        party: linked(link),
                        project: link.project.clone(),
                        right: of_link(link.read_only),
                        by_lead: true,
                    })
                    .collect()
            }
            None => {
                let grants = self.leading.partners.book.grants()?.iter();
                grants
                    .filter(|grant| grant.from.key == Key::here(me))
                    .map(|grant| Reach {
                        party: grant.to.clone(),
                        project: "Project".into(),
                        right: grant.right,
                        by_lead: false,
                    })
                    .collect()
            }
        };
        #[cfg(feature = "reach-setup")]
        self.reaches_far(me, &mut found)?;
        let read_only = self.workers_read_only();
        found.retain_mut(|reach| {
            reach.right = within(reach.right, read_only);
            let key = &reach.party.key;
            key.host.is_some() || key.session != me && self.stands(&groups, key.session)
        });
        Ok(found)
    }

    /// The session behind a name. One that is not there and one that is not
    /// shared get the same answer.
    fn reach(&mut self, me: u64, wanted: &str) -> Result<Reach> {
        ensure!(wanted != name(&Key::here(me)), SELF);
        let mut reaches = self.reaches(me)?.into_iter();
        reaches
            .find(|reach| name(&reach.party.key) == wanted)
            .context(UNKNOWN)
    }

    /// What one session may do with another one now. One of them runs here.
    fn right_between(&mut self, from: &Key, to: &Key) -> Result<Option<Right>> {
        if from.host.is_none() {
            let reaches = self.rights_of(from.session)?;
            let found = reaches.iter().find(|reach| reach.party.key == *to);
            return Ok(found.map(|reach| reach.right));
        }
        let groups = self.groups.read()?.clone();
        if to.host.is_some() || !self.stands(&groups, to.session) {
            return Ok(None);
        }
        let right = self.leading.partners.book.right(from, to)?;
        Ok(right.map(|right| within(right, self.workers_read_only())))
    }

    /// An answer follows the right of the first message that it goes back to.
    fn still_allowed(&mut self, letter: &Letter) -> Result<bool> {
        // A reply must not give a coordinator a way to contact an unlinked
        // session. Recheck the link before releasing a message from review.
        if letter.answers.is_some()
            && letter.from.key.host.is_none()
            && self.leading.book.lead(letter.from.key.session)?.is_some()
            && self.right_between(&letter.from.key, &letter.to.key)? != Some(Right::Send)
        {
            return Ok(false);
        }
        let mut first = letter.clone();
        for _ in 0..64 {
            let Some(before) = &first.answers else {
                let right = self.right_between(&first.from.key, &first.to.key)?;
                return Ok(right == Some(Right::Send));
            };
            let Some(kept) = self.leading.partners.book.letter(before)? else {
                return Ok(false);
            };
            first = kept.letter.clone();
        }
        Ok(false)
    }

    fn partners_seen(&mut self, me: u64) -> Result<Vec<Seen>> {
        let reaches = self.reaches(me)?;
        let seen = |reach: Reach| {
            let key = &reach.party.key;
            let (state, can_reply) = match &key.host {
                None => {
                    let row = self.record(key.session).map(|(row, _)| row);
                    let ended = row.as_ref().is_none_or(|row| row.ended);
                    let status = row.and_then(|row| row.agent_status);
                    let journal = self.cli.get(&key.session);
                    (
                        state_words(ended, status).to_owned(),
                        journal.is_some_and(|journal| journal.has_tools()),
                    )
                }
                Some(_) => self.far_state(me, key),
            };
            Seen {
                id: name(key),
                name: reach.party.title,
                cli: reach.party.provider.label().into(),
                computer: reach.party.computer,
                project: reach.project,
                state,
                may: reach.right,
                can_reply,
            }
        };
        Ok(reaches.into_iter().map(seen).collect())
    }

    #[cfg(not(feature = "reach-setup"))]
    fn far_state(&self, _me: u64, _key: &Key) -> (String, bool) {
        ("offline".into(), false)
    }

    fn send_message(&mut self, me: u64, session: &str, text: &str, own: &str) -> Result<Answer> {
        ensure!(own_id(own), BAD_ID);
        let text = clean(text);
        let reach = self.reach(me, session)?;
        self.settle_letters()?;
        let book = &mut self.leading.partners.book;
        match book.earlier(me, own, Some(&reach.party.key), None, &text)? {
            Earlier::Same(kept) => return Ok(Answer::Sent(sent(&kept))),
            Earlier::Other => bail!(USED),
            Earlier::New => {}
        }
        check(&text).map_err(anyhow::Error::msg)?;
        ensure!(reach.right == Right::Send, READ_ONLY);
        // The agent would wait for an answer that this computer turns away.
        if let Some(why) = self.no_answer_from(&reach.party)? {
            bail!(why);
        }
        let letter = Letter {
            id: new_id()?,
            from: self.own_party(me)?,
            to: reach.party,
            text,
            at: now_millis(),
            answers: None,
            step: 0,
            since: 0,
            only_receipt: false,
            receipt: Receipt::Sending,
        };
        self.post(letter, own, reach.by_lead)
    }

    pub(in crate::server) fn own_party(&mut self, me: u64) -> Result<Party> {
        let groups = self.groups.read()?.clone();
        let (party, _) = self.party(&groups, me).context(NO_KEY)?;
        Ok(party)
    }

    fn reply_message(
        &mut self,
        me: u64,
        message: &str,
        text: &str,
        own: &str,
        only_receipt: bool,
    ) -> Result<Answer> {
        ensure!(own_id(own), BAD_ID);
        let text = clean(text);
        self.settle_letters()?;
        let book = &mut self.leading.partners.book;
        match book.earlier(me, own, None, Some(message), &text)? {
            Earlier::Same(kept) => return Ok(Answer::Sent(sent(&kept))),
            Earlier::Other => bail!(USED),
            Earlier::New => {}
        }
        let kept = book.letter(message)?.cloned();
        let first = kept
            .filter(|kept| kept.sent_to(me) && kept.letter.receipt == Receipt::Received)
            .context(UNKNOWN_MESSAGE)?
            .letter;
        ensure!(!first.only_receipt, NO_ANSWER);
        check(&text).map_err(anyhow::Error::msg)?;
        ensure!(self.still_allowed(&first)?, UNKNOWN_MESSAGE);
        let by_lead = self.leading.book.lead(me)?.is_some();
        if by_lead {
            let right = self.right_between(&Key::here(me), &first.from.key)?;
            ensure!(right == Some(Right::Send), UNKNOWN_MESSAGE);
        }
        let book = &mut self.leading.partners.book;
        let given = book.answers(&Key::here(me), message)?;
        ensure!(given < ANSWERS, ANSWERED);
        let letter = Letter {
            id: new_id()?,
            from: self.own_party(me)?,
            to: first.from,
            only_receipt: only_receipt || only_confirms(&text),
            text,
            at: now_millis(),
            answers: Some(message.to_owned()),
            step: 0,
            since: 0,
            receipt: Receipt::Sending,
        };
        self.post(letter, own, by_lead)
    }

    /// Keeps a message and sends it, unless a person has to look first.
    fn post(&mut self, mut letter: Letter, own: &str, by_lead: bool) -> Result<Answer> {
        let from = letter.from.key.clone();
        ensure!(from != letter.to.key, SELF);
        let book = &mut self.leading.partners.book;
        (letter.step, letter.since) = book.next_step(&from, &letter.to.key)?;
        let hold = if by_lead {
            Some(Hold::Review)
        } else if letter.only_receipt {
            None
        } else {
            book.limit(&letter)?
        };
        if let Some(why) = hold {
            ensure!(book.held(from.session)? < HELD, HELD_FULL);
            letter.receipt = Receipt::Held { why };
        } else {
            self.takes_letter(&letter)?;
        }
        self.leading.partners.book.add(letter.clone(), own)?;
        if hold.is_none() {
            self.send_letter(&letter)?;
        }
        let kept = self.leading.partners.book.letter(&letter.id)?;
        Ok(Answer::Sent(sent(kept.context(UNKNOWN_MESSAGE)?)))
    }

    /// Why a message cannot go now. Nothing is kept of it, so the same id can
    /// be used again.
    fn takes_letter(&mut self, letter: &Letter) -> Result<()> {
        let (from, to) = (&letter.from.key, &letter.to.key);
        ensure!(!self.leading.partners.book.full(from, to)?, FULL);
        if to.host.is_none() && !letter.only_receipt {
            let runs = self.record(to.session).is_some_and(|(_, runs)| runs);
            ensure!(runs, STOPPED);
        }
        Ok(())
    }

    /// Sends a message that is already kept.
    fn send_letter(&mut self, letter: &Letter) -> Result<()> {
        let receipt = match &letter.to.key.host {
            Some(_) => self.send_far(letter),
            None => self.put_in_queue(letter),
        };
        self.leading.partners.book.settle(&letter.id, receipt)?;
        Ok(())
    }

    #[cfg(not(feature = "reach-setup"))]
    fn send_far(&mut self, _letter: &Letter) -> Receipt {
        Receipt::Refused {
            text: "That computer is unavailable.".into(),
        }
    }

    fn put_in_queue(&mut self, letter: &Letter) -> Receipt {
        if letter.only_receipt {
            // It wakes nobody. `check_messages` shows it.
            return Receipt::Waiting;
        }
        let to = letter.to.key.session;
        let journal = self.cli.get(&to);
        let can_reply = journal.is_some_and(|journal| journal.has_tools());
        let words = with_header(letter, can_reply);
        let devices = match self.computer_of(&letter.from.key) {
            Ok(computer) => computer.into_iter().collect(),
            Err(error) => {
                return Receipt::Refused {
                    text: line(&error.to_string()),
                };
            }
        };
        let sender = Some(letter.from.clone());
        match self.hand_over(devices, to, origin(&letter.id), words, sender) {
            Handed::Received => Receipt::Received,
            Handed::Refused { text } => Receipt::Refused { text },
            Handed::Unconfirmed { .. } => Receipt::Unknown,
            Handed::Sending | Handed::Queued => Receipt::Waiting,
        }
    }

    /// Looks at every message that can still change. One whose right ended
    /// leaves the queue before anyone reads it.
    pub(in crate::server) fn settle_letters(&mut self) -> Result<()> {
        for (id, journal) in &self.cli {
            if journal.person_acted() {
                self.leading.partners.book.person(*id, now_millis())?;
            }
        }
        for kept in self.leading.partners.book.open()? {
            let id = &kept.letter.id;
            let to = kept.letter.to.key.session;
            if kept.left {
                let Some(journal) = self.cli.get(&to) else {
                    continue;
                };
                let taken = journal.take_back(&origin(id));
                let gone = !matches!(
                    journal.place(&origin(id)),
                    Place::Busy | Place::Waits | Place::Withheld
                );
                if taken || gone {
                    let book = &mut self.leading.partners.book;
                    book.edit(id, |kept| kept.left = false)?;
                }
                continue;
            }
            // While nobody can read the group, nothing changes.
            let allowed = self.still_allowed(&kept.letter)?
                && self.writes_here(&kept.letter.from.key)? != Some(false);
            let held = matches!(kept.letter.receipt, Receipt::Held { .. });
            if held || kept.letter.only_receipt {
                if !allowed {
                    let book = &mut self.leading.partners.book;
                    book.settle(id, Receipt::Withdrawn)?;
                }
                continue;
            }
            if kept.letter.to.key.host.is_some() {
                // A pending remote send can outlive a computer going offline.
                // It must never be sent when that permission is granted again.
                if !allowed && kept.letter.receipt == Receipt::Sending {
                    self.leading.partners.book.settle(id, Receipt::Withdrawn)?;
                }
                continue;
            }
            let Some(journal) = self.cli.get(&to) else {
                if !allowed {
                    self.leading.partners.book.edit(id, |kept| {
                        kept.letter.receipt = Receipt::Withdrawn;
                        kept.left = true;
                    })?;
                }
                continue;
            };
            let origin = origin(id);
            if !allowed {
                journal.keep_back(&origin);
            }
            let allowed = allowed && !journal.keeps_back(&origin);
            let receipt = match journal.place(&origin) {
                Place::Busy => continue,
                Place::Waits if allowed => Receipt::Waiting,
                // What was kept back once stays out, also when the access is
                // there again.
                Place::Waits | Place::Withheld if journal.take_back(&origin) => Receipt::Withdrawn,
                Place::Waits | Place::Withheld => continue,
                Place::Received => Receipt::Received,
                Place::Unknown => Receipt::Unknown,
            };
            if receipt != Receipt::Waiting {
                journal.settled(&origin);
            }
            self.leading.partners.book.settle(id, receipt)?;
        }
        Ok(())
    }

    /// Once a second.
    pub(in crate::server) fn tick_partners(&mut self) {
        let archived = self.groups.read().map(|groups| groups.archived.clone());
        if let Ok(archived) = archived {
            let _ = self.leading.partners.book.forget(&archived);
        }
        // A record that cannot be read now is tried again a second later.
        let _ = self.settle_letters();
        #[cfg(feature = "reach-setup")]
        let _ = self.tick_far();
    }

    /// The receipts of a session's messages, and what others wrote to it.
    fn check_mail(&mut self, me: u64, cursor: Option<u64>) -> Result<Answer> {
        self.settle_letters()?;
        #[cfg(feature = "reach-setup")]
        self.check_answers()?;
        let after = cursor.unwrap_or(0);
        let letters = self.leading.partners.book.letters()?;
        let mine: Vec<Kept> = letters
            .iter()
            .filter(|kept| kept.sent_by(me) || kept.sent_to(me))
            .cloned()
            .collect();
        let mut received = Vec::new();
        for kept in mine.iter().filter(|kept| kept.sent_to(me)) {
            let id = &kept.letter.id;
            let new = match kept.letter.receipt {
                // It is read here and now, so it does not come into the chat
                // a second time.
                Receipt::Waiting | Receipt::Sending => {
                    // The first pass skips a busy queue. Check access again
                    // before removing a letter for display through the tool.
                    if !self.still_allowed(&kept.letter)?
                        || self.writes_here(&kept.letter.from.key)? != Some(true)
                    {
                        continue;
                    }
                    let journal = self.cli.get(&me);
                    let taken = kept.letter.only_receipt
                        || journal.is_some_and(|journal| journal.take_back(&origin(id)));
                    if !taken {
                        continue;
                    }
                    let book = &mut self.leading.partners.book;
                    book.settle(id, Receipt::Received)?;
                    true
                }
                Receipt::Received if kept.change > after => false,
                _ => continue,
            };
            let answers = kept.letter.answers.as_ref().and_then(|answered| {
                let mut own = mine.iter().filter(|other| other.sent_by(me));
                let first = own.find(|other| other.letter.id == *answered)?;
                Some(first.own.clone())
            });
            received.push(Got {
                message: id.clone(),
                from: kept.letter.from.place(),
                text: kept.letter.text.clone(),
                answers,
                only_receipt: kept.letter.only_receipt,
                new,
            });
        }
        let mut sends: Vec<Sent> = mine
            .iter()
            .filter(|kept| kept.sent_by(me) && kept.change > after)
            .map(sent)
            .collect();
        sends.drain(..sends.len().saturating_sub(RECENT));
        // New ones always come along.
        while received.len() > RECENT {
            let Some(at) = received.iter().position(|got| !got.new) else {
                break;
            };
            received.remove(at);
        }
        Ok(Answer::Messages {
            sent: sends,
            received,
            cursor: self.leading.partners.book.change()?,
        })
    }

    /// The window asks or decides.
    pub(in crate::server) fn session_partners(&mut self, request: Request) -> Response {
        self.partner_request(request)
            .unwrap_or_else(|error| Response::Refused {
                text: line(&error.to_string()),
            })
    }

    fn partner_request(&mut self, request: Request) -> Result<Response> {
        self.settle_letters()?;
        match request {
            Request::Held => {
                let letters = self.leading.partners.book.letters()?.iter().rev();
                let held = letters
                    .map(|kept| &kept.letter)
                    .filter(|letter| matches!(letter.receipt, Receipt::Held { .. }));
                Ok(Response::Held {
                    letters: held.take(SHOWN).cloned().collect(),
                })
            }
            Request::Open { session, browse } => Ok(Response::Open {
                view: Box::new(self.partner_view(session, &browse.unwrap_or_default())?),
            }),
            Request::Allow { from, to, right } => {
                self.allow_partner(&from, &to, right)?;
                self.settle_letters()?;
                Ok(Response::Done)
            }
            Request::Decide { message, send } => self.decide(&message, send),
            Request::Tools { on } => {
                let book = &mut self.leading.partners.book;
                if let Some(on) = on {
                    book.turn(on)?;
                    crate::cli::tools::turn(on);
                }
                Ok(Response::Tools { on: !book.off()? })
            }
        }
    }

    /// A person lets a message go on that waited for them, or drops it.
    fn decide(&mut self, message: &str, send: bool) -> Result<Response> {
        let kept = self.leading.partners.book.letter(message)?.cloned();
        let letter = kept.context(DECIDED)?.letter;
        ensure!(matches!(letter.receipt, Receipt::Held { .. }), DECIDED);
        if !send {
            let text = NOT_SENT.into();
            let book = &mut self.leading.partners.book;
            book.settle(message, Receipt::Refused { text })?;
            return Ok(Response::Done);
        }
        ensure!(self.still_allowed(&letter)?, DECIDED);
        if !letter.only_receipt
            && letter.answers.is_none()
            && let Some(why) = self.no_answer_from(&letter.to)?
        {
            bail!(why);
        }
        self.takes_letter(&letter)
            .map_err(|_| anyhow::anyhow!("That session takes no message now. Try again later."))?;
        let book = &mut self.leading.partners.book;
        let kept = book.let_go(message, now_millis())?.context(DECIDED)?;
        self.send_letter(&kept.letter)?;
        Ok(Response::Done)
    }

    /// A session with the names that it has now.
    fn party_now(&mut self, key: &Key) -> Result<Party> {
        if key.host.is_none() {
            let groups = self.groups.read()?.clone();
            ensure!(self.stands(&groups, key.session), GONE);
            return Ok(self.party(&groups, key.session).context(GONE)?.0);
        }
        if let Some(known) = self.known_paired(key) {
            return Ok(named(known).0);
        }
        let grants = self.leading.partners.book.grants()?.iter();
        let mut parties = grants.flat_map(|grant| [&grant.from, &grant.to]);
        let known = parties.find(|party| party.key == *key);
        known.cloned().context(GONE)
    }

    fn allow_partner(&mut self, from: &Key, to: &Key, right: Option<Right>) -> Result<()> {
        ensure!(
            from.host.is_none() || to.host.is_none(),
            "One of the two sessions has to run on this computer."
        );
        let Some(right) = right else {
            // An end needs nobody else, so it always works.
            return self.leading.partners.book.end(from, to);
        };
        if from.host.is_none() {
            ensure!(self.leading.book.lead(from.session)?.is_none(), BY_LEAD);
        }
        let (from, to) = (self.party_now(from)?, self.party_now(to)?);
        let book = &mut self.leading.partners.book;
        let (one, two) = (from.key.clone(), to.key.clone());
        book.allow(from, to, right)?;
        book.begin_again(&one, &two, now_millis())
    }

    /// Everyone who may do something with a session, or the other way.
    fn partner_rows(&mut self, groups: &AgentGroups, session: u64) -> Result<Vec<Partner>> {
        let own = Key::here(session);
        let mut rows: Vec<Partner> = Vec::new();
        let team = self.leading.book.lead(session)?.cloned();
        // Its links also show while the Geni session rests.
        for link in team.iter().flat_map(|team| &team.links) {
            let at = row_of(&mut rows, &linked(link), &link.project, true);
            rows[at].may = Some(of_link(link.read_only));
        }
        let leads = self.leading.book.leads()?;
        let parents: Vec<(u64, Right)> = leads
            .filter_map(|(lead, team)| Some((lead, of_link(team.link(&own)?.read_only))))
            .collect();
        for (lead, right) in parents {
            if let Some((party, project)) = self.party(groups, lead) {
                let at = row_of(&mut rows, &party, &project, true);
                rows[at].lets = Some(right);
            }
        }
        for grant in self.leading.partners.book.grants()? {
            if grant.from.key == own && team.is_none() {
                let at = row_of(&mut rows, &grant.to, "", false);
                rows[at].may = Some(grant.right);
            } else if grant.to.key == own
                && (grant.from.key.host.is_some()
                    || self.leading.book.lead(grant.from.key.session)?.is_none())
            {
                // While a former ordinary agent coordinates a team, only
                // its links count. An old grant must not mask a read-only
                // link when its child opens the same relationship.
                let at = row_of(&mut rows, &grant.from, "", false);
                rows[at].lets = Some(grant.right);
            }
        }
        Ok(rows)
    }

    fn partner_view(&mut self, session: u64, browse: &Browse) -> Result<View> {
        self.ask_paired();
        let groups = self.groups.read()?.clone();
        ensure!(self.stands(&groups, session), GONE);
        let mut partners = self.partner_rows(&groups, session)?;
        let mut names = Vec::new();
        for row in &mut partners {
            let key = row.party.key.clone();
            let now = match &key.host {
                None => self.known_here(&groups, key.session),
                Some(_) => self.known_paired(&key),
            };
            if let Some(known) = now {
                row.account = known.agent.account.clone();
                let (party, project) = named(known);
                names.push(party.clone());
                (row.party, row.project) = (party, project);
            }
            row.pending = self.unconfirmed(session, &key, row.may)?;
        }
        self.leading.partners.book.rename(&names)?;
        let (others, more) = self.other_sessions(&groups, session, &partners, browse)?;
        let letters = self.leading.partners.book.visible(session, SHOWN)?;
        let journal = self.cli.get(&session);
        let cli = self.record(session).and_then(|(row, _)| row.cli);
        Ok(View {
            session,
            tools: journal.is_some_and(|journal| journal.has_tools()),
            no_tools: cli
                .is_none_or(|cli| !matches!(cli.provider, Provider::Claude | Provider::Codex)),
            leads: self.leading.book.lead(session)?.is_some(),
            read_only: self.workers_read_only(),
            partners,
            others,
            more,
            letters,
        })
    }

    #[cfg(not(feature = "reach-setup"))]
    fn unconfirmed(&mut self, _: u64, _: &Key, _: Option<Right>) -> Result<bool> {
        Ok(false)
    }

    /// Sessions that a person could add.
    fn other_sessions(
        &mut self,
        groups: &AgentGroups,
        session: u64,
        partners: &[Partner],
        browse: &Browse,
    ) -> Result<(Vec<Partner>, bool)> {
        let jobs = crate::server::active_sessions(&self.jobs);
        let ids = self.cli.keys().copied();
        let mut found: Vec<Known> = ids
            .filter(|id| *id != session && !jobs.contains(id) && self.stands(groups, *id))
            .filter_map(|id| self.known_here(groups, id))
            .filter(|known| known.running)
            .collect();
        found.extend(self.paired_candidates());
        // The person sees when two sessions belong to different accounts.
        let account = |known: &Known| Some((known.agent.key.clone(), known.agent.account.clone()?));
        let accounts: BTreeMap<Key, String> = found.iter().filter_map(account).collect();
        let found = found.into_iter().map(named).collect();
        let (mut rows, more) = candidates(found, partners, browse);
        for row in &mut rows {
            row.account = accounts.get(&row.party.key).cloned();
        }
        Ok((rows, more))
    }
}

fn candidates(
    mut found: Vec<(Party, String)>,
    partners: &[Partner],
    browse: &Browse,
) -> (Vec<Partner>, bool) {
    let mut seen: std::collections::BTreeSet<_> =
        partners.iter().map(|row| row.party.key.clone()).collect();
    found.retain(|(party, project)| {
        seen.insert(party.key.clone()) && browse.matches(party, project)
    });
    found.sort_by_cached_key(|(party, _)| {
        (
            party.key.host.clone(),
            party.title.to_lowercase(),
            party.key.session,
        )
    });
    let offset = if browse.selected.is_some() {
        0
    } else {
        (browse.page as usize).saturating_mul(Browse::SIZE)
    };
    let more = found.len().saturating_sub(offset) > Browse::SIZE;
    let mut rows = Vec::new();
    for (party, project) in found.iter().skip(offset).take(Browse::SIZE) {
        row_of(&mut rows, party, project, false);
    }
    (rows, more)
}
