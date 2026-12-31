//! Agent messaging uses the workspace directory. The optional progress
//! grants below control access to reports and chat history independently.
use super::{Host, Known, now_millis, team, token};
use crate::{
    cli::partner::{Place, state_words},
    geni::collab::{Book, Earlier, Kept, ReplyRoute, Wake},
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};
use togle_session::{
    AgentGroups, PairedReply, SecretText,
    collab::{
        Answer, BAD_ID, Browse, Call, FULL, Got, Letter, Mailbox, NO_KEY, Partner, Party,
        READ_ONLY, Receipt, Request, Response, Right, SELF, SENDER, Seen, Sent, UNKNOWN,
        UNKNOWN_MESSAGE, USED, View, check, clean, only_confirms, own_id,
    },
    team::Key,
};

mod assignments;
mod teams;
use togle_session::teams::Stage;
#[cfg(feature = "reach-setup")]
mod far;
#[cfg(feature = "reach-setup")]
pub(in crate::server) use far::Visitor;

#[cfg(test)]
use crate::cli::partner::WAKE;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "reach-setup"))]
mod wire;

/// Messages in one answer of `check_messages`, and in the window.
const RECENT: usize = 20;
const SHOWN: usize = 40;
const NO_INBOX: &str =
    "This agent has no Togle message tools. Open a supported session with the tools enabled.";
const QUIET: &str = "Queued for check_messages. Without automatic pickup, an idle agent can read this on its next turn. Wait for a receipt before following up.";
const STOPPED: &str = "That session is not running. The person can open it in Togle. Use the same id when you send the message again.";
const NOT_SENT: &str = "The person did not send this message.";
const NO_ANSWER: &str = "That message only confirmed something. It needs no answer.";
const BY_LEAD: &str = "Change the linked sessions in the settings of the Geni session.";
const GONE: &str = "That session is no longer available.";
const DECIDED: &str = "This message no longer waits for you.";

pub(super) struct Desk {
    tasks: BTreeMap<String, assignments::Scope>,
    proposals: BTreeMap<String, assignments::Proposal>,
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
            tasks: BTreeMap::new(),
            proposals: BTreeMap::new(),
            #[cfg(feature = "reach-setup")]
            far: far::Far::default(),
        }
    }
}

/// One address and the independent progress-sharing setting.
#[derive(Clone, Debug)]
struct Reach {
    party: Party,
    project: String,
    right: Right,
    /// A separate, explicit permission for private progress and recent chat.
    can_read_progress: bool,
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

fn sent(kept: &Kept, host: &Host) -> Sent {
    let note = match &kept.letter.receipt {
        Receipt::Held { why } => Some(why.for_agent().to_owned()),
        Receipt::Waiting if kept.letter.to.key.host.is_none() && host.leading.partners.book.reminders_spent(&format!("m:{}", kept.letter.id)) =>
            Some("No receipt after three pickup attempts. The message is saved. Open the receiving session to check it.".into()),
        Receipt::Waiting if kept.offered => Some(
            "Pickup was attempted. The recipient has not confirmed the response. Do not resend.".into(),
        ),
        Receipt::Waiting if kept.letter.only_receipt => Some("Available through check_messages. This receipt does not wake the other session.".into()),
        Receipt::Waiting if kept.signalled => Some("Waiting for the agent to check messages. Only the quiet notification can repeat.".into()),
        Receipt::Waiting if kept.letter.to.key.host.is_none() && host.cli.get(&kept.letter.to.key.session).is_some_and(|j|j.mail_policy_blocked())=>Some("Automatic command approval blocks automatic pickup. Check messages manually.".into()),
        Receipt::Waiting if kept.letter.to.key.host.is_none() && host.cli.get(&kept.letter.to.key.session).is_some_and(|j|j.has_pickup()) => Some("Queued. If pickup is enabled, the agent can read it when idle.".into()),
        Receipt::Waiting if kept.mailbox_only => Some(QUIET.into()),
        Receipt::Waiting if kept.wake == Wake::Prompted => Some("The reminder reached the terminal. The receiving agent can call check_messages to read it.".into()),
        Receipt::Waiting if kept.wake == Wake::Unconfirmed => Some("The reminder was not confirmed. The receiving agent can call check_messages without a resend.".into()),
        Receipt::Waiting if matches!(kept.wake, Wake::Quiet | Wake::Queued) => {
            Some(QUIET.into())
        }
        Receipt::Waiting if kept.letter.to.key.host.is_none() => host.cli
            .get(&kept.letter.to.key.session)
            .and_then(|journal| journal.wait_reason(&origin(&kept.letter.id)))
            .map(str::to_owned),
        Receipt::Waiting if host.far_state(kept.letter.from.key.session, &kept.letter.to.key).1.accepts() => {
            Some(QUIET.into())
        }
        Receipt::Withdrawn if kept.letter.to.key.host.is_some()=>Some("Delivery stopped because the session or pairing changed. The original text is saved here.".into()),
        Receipt::Sending if !kept.ready => {
            Some("Delivery is uncertain. Waiting for the paired computer to reconcile this ID. Do not resend.".into())
        }
        Receipt::Sending => {
            Some("Saved here. Waiting for the paired computer. Do not resend.".into())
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

/// Old Geni and progress grants retain their own control settings.
#[cfg(feature = "reach-setup")]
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
    pub(in crate::server) fn session_tool(
        &mut self,
        key: &SecretText,
        call: Call,
        hints: bool,
    ) -> Answer {
        let mut journals = self.cli.iter();
        let me = journals.find(|(_, journal)| journal.holds(&key.0));
        let Some(me) = me.map(|(id, _)| *id) else {
            return Answer::Refused {
                text: NO_KEY.into(),
            };
        };
        if matches!(call, Call::ClaudeIdle { .. }) {
            return self.tool(me, call).unwrap_or(Answer::Refused {
                text: NO_KEY.into(),
            });
        }
        let checked = matches!(
            call,
            Call::CheckMessages {
                confirm: None,
                recover: None,
                ..
            }
        );
        self.cli[&me].authenticated(false);
        let answer = self.tool(me, call).unwrap_or_else(|error| Answer::Refused {
            text: line(&error.to_string()),
        });
        if checked
            && matches!(answer, Answer::Messages { .. })
            && let Some(journal) = self.cli.get(&me).filter(|j| j.holds(&key.0))
        {
            journal.authenticated(true);
        }
        // An ordinary tool result can alert an active agent. Never start
        // a turn, poll the CLI or change a receipt to produce this hint.
        if hints
            && matches!(
                answer,
                Answer::Sessions { .. } | Answer::Progress(_) | Answer::Sent(_)
            )
            && let Ok(mail) = self.unread_mail(Some(me))
            && let Some((_, first)) = mail.first()
            && self
                .cli
                .get(&me)
                .is_some_and(|j| j.holds(&key.0) && j.hint_mail(first))
        {
            return Answer::WithMail {
                answer: Box::new(answer),
            };
        }
        answer
    }

    fn tool(&mut self, me: u64, call: Call) -> Result<Answer> {
        match call {
            #[cfg(feature = "reach-setup")]
            Call::PairedTask { work, phase, text } => self.paired_task(me, work, phase, text),
            #[cfg(not(feature = "reach-setup"))]
            Call::PairedTask { .. } => bail!("That computer is unavailable."),
            Call::ClaudeIdle { thread, ticket } => {
                // A pause suppresses dispatch, not the verified listener.
                // Otherwise unpausing an idle CLI would require a new turn.
                let first = ticket.is_none();
                let ticket = match ticket {
                    Some(t) => t,
                    None => new_id()?,
                };
                self.cli[&me].claude_listener(&thread, &ticket, first)?;
                let signal = self.leading.partners.book.automatic(me)?
                    && self.pickup_waiting(Some((me, &thread)))?;
                Ok(Answer::ClaudeIdle { ticket, signal })
            }
            Call::MailboxReady {} => Ok(Answer::MailboxReady),
            Call::GoalStatus {
                goal,
                recover,
                confirm,
            } => self.goal_status(me, goal, recover, confirm),
            Call::CompleteTask { message, text } => self.complete_task(me, &message, &text),
            Call::FinishGoal { goal, summary } => self.finish_goal(me, goal, summary),
            Call::StageEdit {
                message,
                find,
                replace,
            } => self.stage_edit(me, &message, &find, &replace),
            Call::AssignTask {
                team,
                sample,
                goal,
                session,
                text,
                id,
                parent,
            } => {
                let direct = parent.is_none() && goal.is_none();
                let result = self.assign_task(me, &session, &text, &id, parent, goal, team, sample);
                if direct && result.is_err() {
                    self.leading.partners.book.discard_unassigned()?;
                }
                result
            }
            Call::EscalateTask { message, text, id } => {
                self.escalate_task(me, &message, &text, &id)
            }
            Call::TaskStatus { message, revoke } => self.task_status(me, &message, revoke),
            Call::ListSessions {} => self.list_partners(me),
            Call::ReadProgress { session, cursor } => {
                let reach = self.reach(me, &session)?;
                ensure!(reach.can_read_progress, UNKNOWN);
                let key = reach.party.key;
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
            Call::CheckMessages {
                cursor,
                confirm,
                recover,
            } => match (cursor, confirm, recover) {
                (cursor, None, None) => self.check_mail(me, cursor),
                (None, Some(id), None) => self.resolve_mail(me, &id, false),
                (None, None, Some(id)) => self.resolve_mail(me, &id, true),
                _ => bail!("Use confirm or recover alone with one message ID."),
            },
            Call::Wait { ticket } => self.far_answer(me, &ticket),
        }
    }

    #[cfg(not(feature = "reach-setup"))]
    fn member_now(&mut self, from: &Key) -> Result<bool> {
        Ok(from.host.is_none())
    }

    #[cfg(not(feature = "reach-setup"))]
    fn writes_here(&mut self, _from: &Key) -> Result<Option<bool>> {
        Ok(Some(true))
    }

    #[cfg(not(feature = "reach-setup"))]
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
            leading: self.teams_led(me)?,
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
        !groups.archived.contains(&id)
            && row.is_some_and(|row| row.agent_item() && !row.account_agent && row.cli.is_some())
            && !self.is_account_agent(id)
    }

    fn party(&self, groups: &AgentGroups, id: u64) -> Option<(Party, String)> {
        self.known_here(groups, id).map(named)
    }

    /// Whether this Geni session leads anyone now.
    fn leads_now(&self, lead: u64, team: &team::Team) -> bool {
        !team.paused && self.control.rests().is_none() && !self.profile_hidden(lead)
    }

    /// Messages can be exchanged between ordinary live CLI roots, even when
    /// their folders, profiles and projects differ. Never infer history access
    /// from a session's presence here.
    fn reaches(&mut self, me: u64) -> Result<Vec<Reach>> {
        let groups = self.groups.read()?.clone();
        if !self.stands(&groups, me) {
            return Ok(Vec::new());
        }
        let jobs = crate::server::active_sessions(&self.jobs);
        if jobs.contains(&me) {
            return Ok(Vec::new());
        }
        let mut found = self.rights_of(me)?;
        for reach in &mut found {
            let key = &reach.party.key;
            if key.host.is_none()
                && let Some(now) = self.party(&groups, key.session)
            {
                (reach.party, reach.project) = now;
            }
            reach.right = Right::Send;
        }
        for &id in self.cli.keys() {
            if id == me
                || jobs.contains(&id)
                || !self.stands(&groups, id)
                || found.iter().any(|row| row.party.key == Key::here(id))
            {
                continue;
            }
            if let Some(known) = self.known_here(&groups, id).filter(|row| row.running) {
                let (party, project) = named(known);
                found.push(Reach {
                    party,
                    project,
                    right: Right::Send,
                    can_read_progress: false,
                });
            }
        }
        #[cfg(feature = "reach-setup")]
        self.reaches_far(me, &mut found)?;
        Ok(found)
    }

    /// Explicit progress grants and Geni links. Discovery never adds grants.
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
                        can_read_progress: true,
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
                        can_read_progress: true,
                    })
                    .collect()
            }
        };
        found.retain(|reach| {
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

    /// The receiving computer rechecks a caller's progress grant separately.
    #[cfg(feature = "reach-setup")]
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

    /// A message is addressed to two immutable session IDs. Revocation is
    /// checked on both hosts. An old progress grant or an arbitrarily long
    /// reply chain has no bearing on whether a message can still arrive.
    fn still_allowed(&mut self, letter: &Letter) -> Result<bool> {
        let kept = self
            .leading
            .partners
            .book
            .letter(&letter.id)?
            .context(UNKNOWN_MESSAGE)?;
        let (joined, origin) = (kept.membership, kept.origin.clone());
        self.endpoints_allowed(&letter.from.key, &letter.to.key, joined, origin.as_deref())
    }

    fn endpoints_allowed(
        &mut self,
        from: &Key,
        to: &Key,
        was: Option<u64>,
        _origin: Option<&str>,
    ) -> Result<bool> {
        let groups = self.groups.read()?.clone();
        for key in [from, to] {
            if let Some(device) = &key.host {
                let book = &mut self.leading.partners.book;
                let joined = book.joined(device)?;
                #[cfg(feature = "reach-setup")]
                if _origin.is_none()
                    || book.origin(device)?.as_deref() != _origin
                    || _origin != Some(self.reach_setup.mail_origin()?.as_str())
                {
                    return Ok(false);
                }
                if joined.is_none() || was != joined {
                    return Ok(false);
                }
            } else if !self.stands(&groups, key.session) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn partners_seen(&mut self, me: u64) -> Result<Vec<Seen>> {
        let reaches = self.reaches(me)?;
        let seen = |reach: Reach| {
            let key = &reach.party.key;
            let (state, mailbox) = match &key.host {
                None => {
                    let row = self.record(key.session).map(|(row, _)| row);
                    let ended = row.as_ref().is_none_or(|row| row.ended);
                    let status = row.and_then(|row| row.agent_status);
                    let mailbox = self
                        .cli
                        .get(&key.session)
                        .filter(|_| !ended)
                        .map(|j| j.mailbox())
                        .unwrap_or_default();
                    (state_words(ended, status).to_owned(), mailbox)
                }
                Some(_) => self.far_state(me, key),
            };
            let can_reply = Mailbox::accepts(mailbox);
            let automatic_pickup = if key.host.is_none() {
                Some(
                    can_reply
                        && self.leading.partners.book.automatic(key.session)?
                        && self
                            .cli
                            .get(&key.session)
                            .is_some_and(|j| j.has_pickup() && !j.mail_policy_blocked()),
                )
            } else {
                None
            };
            Ok(Seen {
                id: name(key),
                name: reach.party.title,
                cli: reach.party.provider.label().into(),
                computer: reach.party.computer,
                project: reach.project,
                state,
                mailbox,
                may: if can_reply {
                    Some(Right::Send)
                } else {
                    reach.can_read_progress.then_some(Right::Read)
                },
                can_read_progress: reach.can_read_progress,
                mailbox_only: can_reply,
                automatic_pickup,
                can_reply,
            })
        };
        reaches.into_iter().map(seen).collect()
    }

    #[cfg(not(feature = "reach-setup"))]
    fn far_state(&self, _me: u64, _key: &Key) -> (String, Mailbox) {
        ("offline".into(), Mailbox::Unavailable)
    }

    fn send_message(&mut self, me: u64, session: &str, text: &str, own: &str) -> Result<Answer> {
        ensure!(own_id(own), BAD_ID);
        let text = clean(text);
        let reach = self.reach(me, session)?;
        self.settle_letters()?;
        let book = &mut self.leading.partners.book;
        match book.earlier(me, own, Some(&reach.party.key), None, &text)? {
            Earlier::Same(kept) => return Ok(Answer::Sent(sent(&kept, self))),
            Earlier::Other => bail!(USED),
            Earlier::New => {}
        }
        check(&text).map_err(anyhow::Error::msg)?;
        if reach.party.key.host.is_some() {
            ensure!(
                self.far_state(me, &reach.party.key).1.accepts(),
                "No current authenticated mailbox on that computer. Refresh list_sessions before sending."
            );
        }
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
        self.post(letter, own)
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
        let only_receipt = only_receipt || only_confirms(&text);
        match book.earlier(me, own, None, Some(message), &text)? {
            Earlier::Same(kept) => {
                ensure!(kept.letter.only_receipt == only_receipt, USED);
                return Ok(Answer::Sent(sent(&kept, self)));
            }
            Earlier::Other => bail!(USED),
            Earlier::New => {}
        }
        let first = if let Some(kept) = book.letter(message)? {
            let offered = kept.offered && kept.letter.receipt == Receipt::Waiting;
            ensure!(
                kept.sent_to(me)
                    && (offered
                        || matches!(kept.letter.receipt, Receipt::Received | Receipt::Unknown)),
                UNKNOWN_MESSAGE
            );
            ensure!(!kept.letter.only_receipt, NO_ANSWER);
            ReplyRoute::from(kept)
        } else {
            book.old_route(message)?
                .filter(|route| route.to.key == Key::here(me))
                .context(UNKNOWN_MESSAGE)?
                .clone()
        };
        check(&text).map_err(anyhow::Error::msg)?;
        ensure!(
            self.endpoints_allowed(
                &first.from.key,
                &first.to.key,
                first.membership,
                first.origin.as_deref()
            )? && self.member_now(&first.from.key)?,
            UNKNOWN_MESSAGE
        );
        // A legacy agent can have the message ID in its authenticated
        // terminal even though the write receipt was lost. Its answer is
        // evidence of delivery. Never replay the original prompt.
        if !first.received {
            if let Some(kept) = self.leading.partners.book.letter(message)?.cloned()
                && kept.offered
            {
                ensure!(self.can_collect(&kept)?, UNKNOWN_MESSAGE);
            }
            self.leading.partners.book.confirm_arrival(message)?;
        }
        let letter = Letter {
            id: new_id()?,
            from: self.own_party(me)?,
            to: first.from,
            only_receipt,
            text,
            at: now_millis(),
            answers: Some(message.to_owned()),
            step: 0,
            since: 0,
            receipt: Receipt::Sending,
        };
        self.post(letter, own)
    }

    /// The mailbox is the only local transport. A receipt or an outgoing
    /// network request has no local notification state.
    fn wake_for(letter: &Letter) -> Wake {
        if letter.only_receipt || letter.to.key.host.is_some() {
            Wake::Legacy
        } else {
            Wake::Quiet
        }
    }

    /// Persist before allowing any delivery.
    fn post(&mut self, mut letter: Letter, own: &str) -> Result<Answer> {
        let from = letter.from.key.clone();
        ensure!(from != letter.to.key, SELF);
        #[cfg(feature = "reach-setup")]
        if letter.to.key.host.is_some() {
            ensure!(self.member_now(&letter.to.key)?, UNKNOWN);
        }
        let book = &mut self.leading.partners.book;
        (letter.step, letter.since) = book.next_step(&from, &letter.to.key)?;
        self.takes_letter(&letter)?;
        let wake = Self::wake_for(&letter);
        if letter.to.key.host.is_none() {
            letter.receipt = Receipt::Waiting;
        }
        if wake == Wake::Legacy {
            self.leading.partners.book.add(letter.clone(), own)?;
        } else {
            self.leading
                .partners
                .book
                .add_for_tool(letter.clone(), own, wake)?;
        }
        if letter.to.key.host.is_some() {
            self.send_letter(&letter)?;
        }
        let kept = self.leading.partners.book.letter(&letter.id)?.cloned();
        Ok(Answer::Sent(sent(&kept.context(UNKNOWN_MESSAGE)?, self)))
    }

    /// Why a message cannot go now. Nothing is kept of it, so the same id can
    /// be used again.
    fn takes_letter(&mut self, letter: &Letter) -> Result<()> {
        let to = &letter.to.key;
        ensure!(
            letter.only_receipt || !self.leading.partners.book.full(to)?,
            FULL
        );
        if to.host.is_none() && !letter.only_receipt {
            let runs = self.record(to.session).is_some_and(|(_, runs)| runs);
            ensure!(runs, STOPPED);
            ensure!(
                self.cli
                    .get(&to.session)
                    .is_some_and(|j| j.accepts_agent_mail()),
                NO_INBOX
            );
        }
        Ok(())
    }

    /// Sends a message that is already kept.
    fn send_letter(&mut self, letter: &Letter) -> Result<()> {
        let receipt = match &letter.to.key.host {
            Some(_) => self.send_far(letter),
            None => Receipt::Waiting,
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
                && (kept.mailbox_only || self.writes_here(&kept.letter.from.key)? != Some(false));
            let held = matches!(kept.letter.receipt, Receipt::Held { .. });
            if held
                || kept.mailbox_only
                || kept.letter.only_receipt
                || matches!(kept.wake, Wake::Quiet | Wake::Prompted | Wake::Unconfirmed)
            {
                if !allowed {
                    let book = &mut self.leading.partners.book;
                    book.settle(id, Receipt::Withdrawn)?;
                } else if kept.wake == Wake::Quiet && kept.letter.receipt == Receipt::Sending {
                    // Restart between the durable save and the local acknowledgement.
                    self.leading.partners.book.settle(id, Receipt::Waiting)?;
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
                Place::Waits if allowed => {
                    if kept.wake == Wake::Queued && kept.letter.receipt == Receipt::Waiting {
                        journal.confirm_reminder(&origin, &kept.letter.from.key);
                    }
                    Receipt::Waiting
                }
                // What was kept back once stays out, also when the access is
                // there again.
                Place::Waits | Place::Withheld if journal.take_back(&origin) => Receipt::Withdrawn,
                Place::Waits | Place::Withheld => continue,
                place @ (Place::Received | Place::Unknown) if kept.wake == Wake::Queued => {
                    let wake = if matches!(place, Place::Received) {
                        Wake::Prompted
                    } else {
                        Wake::Unconfirmed
                    };
                    self.leading.partners.book.edit(id, |item| {
                        item.wake = wake;
                        item.letter.receipt = if allowed {
                            Receipt::Waiting
                        } else {
                            Receipt::Withdrawn
                        };
                    })?;
                    journal.settled(&origin);
                    continue;
                }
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
        let _ = self.pickup_waiting(None);
    }

    fn pickup_waiting(&mut self, hook: Option<(u64, &str)>) -> Result<bool> {
        if crate::server::staged()
            || self.control.rests().is_some()
            || self.leading.partners.book.off()?
        {
            return Ok(false);
        }
        let mut pending: BTreeMap<u64, std::collections::BTreeSet<String>> = BTreeMap::new();
        let now = now_millis();
        let mut reminders: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for kept in self.leading.partners.book.open()? {
            let session = kept.letter.to.key.session;
            if kept.letter.to.key.host.is_some()
                || !self.cli.get(&session).is_some_and(|j| j.has_pickup())
            {
                continue;
            }
            if self.leading.partners.tasks.contains_key(&kept.letter.id)
                && !self.active_task(&kept.letter.id)?
            {
                continue;
            }
            if kept.needs_pickup()
                && self.leading.partners.book.automatic(session)?
                && self.can_collect(&kept)?
                && self.writes_here(&kept.letter.from.key)? == Some(true)
            {
                if kept.can_signal() {
                    pending.entry(session).or_default().insert(kept.letter.id);
                } else {
                    let key = format!("m:{}", kept.letter.id);
                    if self.leading.partners.book.reminder_due(&key, now)? {
                        reminders.entry(session).or_default().push(key);
                    }
                }
            }
        }
        let mut goals: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for (session, goal) in self.goal_wakes()? {
            if matches!(goal.stage, Stage::Signalled | Stage::Offered) {
                let key = format!("t:{}", goal.id);
                if self.leading.partners.book.reminder_due(&key, now)? {
                    reminders.entry(session).or_default().push(key);
                }
                continue;
            }
            pending.entry(session).or_default();
            goals.entry(session).or_default().push(goal.id);
        }
        #[cfg(feature = "reach-setup")]
        let mut remote: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        #[cfg(feature = "reach-setup")]
        for (session, work, _) in self.paired_notices()? {
            if self.cli.get(&session).is_some_and(|j| j.has_pickup())
                && self.leading.partners.book.automatic(session)?
            {
                remote.entry(session).or_default().push(work);
                pending.entry(session).or_default();
            }
        }
        for &session in reminders.keys() {
            pending.entry(session).or_default();
        }
        for (session, ids) in pending {
            if self.profile_hidden(session) {
                continue;
            }
            let ready = if let Some((me, _)) = hook {
                if me != session
                    || !self
                        .cli
                        .get(&session)
                        .is_some_and(|j| j.has_pickup() && j.idle_for_mail())
                {
                    continue;
                }
                None
            } else if let Some(ready) = self.cli.get(&session).and_then(|j| j.ready_for_mail()) {
                Some(ready)
            } else {
                continue;
            };
            // The wake contains no work. Coalesce the outstanding notices
            // into a single, freshly validated provider call. A stale offer
            // cannot absorb later work or re-arm a previously offered body.
            let fresh: Vec<_> = ids
                .iter()
                .map(|id| format!("m:{id}"))
                .chain(
                    goals
                        .get(&session)
                        .into_iter()
                        .flatten()
                        .map(|id| format!("t:{id}")),
                )
                .collect();
            let due = reminders.remove(&session).unwrap_or_default();
            let reserved = self
                .leading
                .partners
                .book
                .reserve_reminders(&fresh, &due, now)?;
            if let Some(batch) = goals.get(&session) {
                self.leading
                    .partners
                    .book
                    .transition(batch, Stage::Signalled)?;
            }
            if !ids.is_empty() {
                self.leading.partners.book.signal_batch(session, &ids)?;
            }
            #[cfg(feature = "reach-setup")]
            if let Some(batch) = remote.get(&session) {
                self.leading.partners.book.mark_edges(batch, true)?;
            }
            let mut attempted = false;
            if !crate::server::staged() {
                if let Some(ready) = ready {
                    let _ = self.cli[&session].signal_mail(ready, &mut attempted);
                } else if let Some((_, thread)) = hook
                    && self.cli[&session]
                        .claude_signal(thread, &mut attempted)
                        .is_ok()
                    && attempted
                {
                    return Ok(true);
                }
            }
            if !attempted {
                #[cfg(feature = "reach-setup")]
                if let Some(batch) = remote.get(&session) {
                    self.leading.partners.book.mark_edges(batch, false)?;
                }
                if !ids.is_empty() {
                    self.leading.partners.book.unwritten_batch(session, &ids)?;
                }
                if let Some(batch) = goals.get(&session) {
                    self.leading
                        .partners
                        .book
                        .transition(batch, Stage::Pending)?;
                }
                self.leading.partners.book.return_reminders(reserved)?;
            }
        }
        Ok(false)
    }

    fn can_collect(&mut self, kept: &Kept) -> Result<bool> {
        let from = &kept.letter.from.key;
        Ok(self.still_allowed(&kept.letter)?
            && (kept.mailbox_only || self.writes_here(from)? == Some(true))
            && self.member_now(from)?)
    }

    fn unread_mail(&mut self, only: Option<u64>) -> Result<Vec<(u64, String)>> {
        let mut mail = Vec::new();
        for kept in self.leading.partners.book.open()? {
            let to = &kept.letter.to.key;
            if to.host.is_none()
                && only.is_none_or(|id| id == to.session)
                && !kept.left
                && !kept.letter.only_receipt
                && (kept.mailbox_only || kept.wake != Wake::Legacy)
                && matches!(kept.letter.receipt, Receipt::Waiting | Receipt::Sending)
                && self.can_collect(&kept).unwrap_or(false)
            {
                mail.push((kept.offered, to.session, kept.letter.id));
            }
        }
        // Prefer fresh mail over a previous unconfirmed attempt. After a
        // restart the latter still deserves a hint on the next real tool call.
        mail.sort_by_key(|(offered, _, _)| *offered);
        Ok(mail
            .into_iter()
            .map(|(_, session, id)| (session, id))
            .collect())
    }

    /// Confirmation and recovery address one prior offer. Neither operation
    /// fetches another assignment or advances the caller's mailbox cursor.
    fn resolve_mail(&mut self, me: u64, id: &str, recover: bool) -> Result<Answer> {
        self.settle_letters()?;
        let kept = self
            .leading
            .partners
            .book
            .letter(id)?
            .cloned()
            .context(UNKNOWN_MESSAGE)?;
        ensure!(
            kept.sent_to(me) && kept.offered && !kept.left,
            UNKNOWN_MESSAGE
        );
        ensure!(self.can_collect(&kept)?, UNKNOWN_MESSAGE);
        if !recover && kept.letter.receipt == Receipt::Received {
            return Ok(Answer::Confirmed { message: id.into() });
        }
        ensure!(kept.letter.receipt == Receipt::Waiting, UNKNOWN_MESSAGE);
        if recover {
            // Recovery discloses the body. A receipt for an existing
            // offer does not. The recipient can acknowledge that offer
            // during a redraw, pause or a pending turn from the person.
            ensure!(
                self.cli.get(&me).context(STOPPED)?.agent_can_read(),
                "The session is paused or busy. Retry recovery when ready."
            );
            return Ok(Answer::Recovered {
                entry: self.mail_entry(me, &kept, false, false)?,
            });
        }
        // A transiently busy journal must leave the original offer retryable.
        // A private or otherwise blocked turn still confirms without edit rights.
        let turn = if self
            .leading
            .partners
            .tasks
            .get(id)
            .is_some_and(|s| s.needs_edit_turn())
        {
            self.cli.get(&me).context(STOPPED)?.edit_turn()?
        } else {
            None
        };
        self.leading.partners.book.confirm_arrival(id)?;
        // Exactly one host turn can own this attempt. Repeating a receipt
        // cannot refresh the scope after a stop, personal turn or restart.
        if let Some(scope) = self.leading.partners.tasks.get_mut(id) {
            scope.turn = turn;
        }
        Ok(Answer::Confirmed { message: id.into() })
    }

    fn mail_entry(&mut self, me: u64, kept: &Kept, new: bool, pending: bool) -> Result<Got> {
        let answers = if let Some(answered) = &kept.letter.answers {
            let book = &mut self.leading.partners.book;
            if let Some(first) = book.letter(answered)? {
                (first.sent_by(me) && first.letter.to.key == kept.letter.from.key)
                    .then(|| first.own.clone())
            } else {
                book.old_route(answered)?
                    .filter(|route| {
                        route.from.key == Key::here(me) && route.to.key == kept.letter.from.key
                    })
                    .map(|route| route.own.clone())
            }
        } else {
            None
        };
        let hidden = pending || kept.letter.receipt == Receipt::Unknown;
        let (assignment, text) = if hidden {
            (None, String::new())
        } else if new || kept.letter.receipt == Receipt::Waiting {
            self.assignment_entry(me, kept)?
        } else {
            (None, kept.letter.text.clone())
        };
        Ok(Got {
            assignment,
            message: kept.letter.id.clone(),
            from: kept.letter.from.place(),
            text,
            unconfirmed: hidden,
            needs_confirmation: new || kept.offered && kept.letter.receipt == Receipt::Waiting,
            answers,
            only_receipt: kept.letter.only_receipt,
            new,
        })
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
        let mut blocked = false;
        for kept in mine.iter().filter(|kept| kept.sent_to(me)) {
            let id = &kept.letter.id;
            let new = match kept.letter.receipt {
                // The previous tool response might have been lost. Always
                // surface its ID, even past the cursor, without replaying work.
                Receipt::Waiting if kept.offered => {
                    if !self.can_collect(kept)? {
                        continue;
                    }
                    false
                }
                Receipt::Waiting | Receipt::Sending => {
                    // The first pass skips a busy queue. Check access again
                    // before removing a letter for display through the tool.
                    if !self.can_collect(kept)? {
                        continue;
                    }
                    let journal = self.cli.get(&me);
                    let taken = kept.letter.only_receipt
                        || (!blocked
                            && journal.is_some_and(|journal| {
                                if kept.mailbox_only
                                    || matches!(
                                        kept.wake,
                                        Wake::Quiet | Wake::Prompted | Wake::Unconfirmed
                                    )
                                {
                                    journal.agent_can_read()
                                } else {
                                    let sender = (kept.wake == Wake::Queued)
                                        .then_some(&kept.letter.from.key);
                                    journal.take_from(&origin(id), sender)
                                }
                            }));
                    if !taken {
                        blocked = true;
                        continue;
                    }
                    true
                }
                // Acknowledgement advances the sender's state. Do not echo
                // the body to the recipient again on the next cursor.
                Receipt::Received if kept.offered && cursor.is_some() => continue,
                Receipt::Received | Receipt::Unknown if kept.change > after => false,
                _ => continue,
            };
            let pending = kept.offered && kept.letter.receipt == Receipt::Waiting;
            received.push(self.mail_entry(me, kept, new, pending)?);
        }
        let ids = received
            .iter()
            .filter(|got| got.new)
            .map(|got| got.message.clone())
            .collect();
        self.leading.partners.book.offer(me, &ids)?;
        if received
            .iter()
            .any(|m| m.new && !m.only_receipt && m.answers.is_none())
            && let Some(j) = self.cli.get(&me)
        {
            j.received_agent_work();
        }
        let mut sends: Vec<Sent> = mine
            .iter()
            .filter(|kept| kept.sent_by(me) && kept.change > after)
            .map(|kept| sent(kept, self))
            .collect();
        // Recent history is bounded. Pending or unconfirmed mail must stay
        // discoverable when a busy session has many newer messages.
        if cursor.is_none() {
            let old = sends.len().saturating_sub(RECENT);
            sends = sends
                .into_iter()
                .enumerate()
                .filter(|(at, sent)| {
                    *at >= old || sent.receipt.open() || sent.receipt == Receipt::Unknown
                })
                .map(|(_, sent)| sent)
                .collect();
        }
        let old = received.len().saturating_sub(RECENT);
        let received = received
            .into_iter()
            .enumerate()
            .filter(|(at, got)| *at >= old || got.new || got.unconfirmed)
            .map(|(_, got)| got)
            .collect();
        Ok(Answer::Messages {
            unconfirmed_goals: self.unconfirmed_goals(me)?,
            #[cfg(feature = "reach-setup")]
            paired_tasks: self.paired_task_ids(me)?,
            #[cfg(feature = "reach-setup")]
            paired_results: self.paired_results(me)?,
            #[cfg(not(feature = "reach-setup"))]
            paired_results: vec![],
            #[cfg(not(feature = "reach-setup"))]
            paired_tasks: vec![],
            goals: self.offer_goals(me)?,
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
                let mut unread = BTreeMap::new();
                for (session, _) in self.unread_mail(None)? {
                    *unread.entry(session).or_default() += 1usize;
                }
                let letters = self.leading.partners.book.letters()?.iter().rev();
                let held = letters
                    .map(|kept| &kept.letter)
                    .filter(|letter| matches!(letter.receipt, Receipt::Held { .. }));
                Ok(Response::Held {
                    letters: held.take(SHOWN).cloned().collect(),
                    unread: unread.into_iter().collect(),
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
            Request::SaveTeam { team, automatic } => self.save_local_team(team, automatic),
            Request::TeamRooms {
                selected,
                lead,
                before,
            } => {
                self.ask_paired();
                self.team_rooms(selected.as_deref(), lead, before.as_deref())
            }
            Request::TeamMessage {
                team,
                revision,
                id,
                text,
            } => self.room_message(team, revision, id, text),
            Request::StartGoal {
                team,
                revision,
                id,
                text,
            } => self.start_local_goal(team, revision, id, text),
            Request::CancelGoal { id } => {
                self.leading
                    .partners
                    .book
                    .transition(&[id], Stage::Cancelled)?;
                Ok(Response::Done)
            }
            Request::Automatic { session, enabled } => {
                let groups = self.groups.read()?.clone();
                ensure!(
                    self.stands(&groups, session)
                        && self.cli.get(&session).is_some_and(|j| j
                            .session
                            .cli
                            .as_ref()
                            .is_some_and(|p| matches!(
                                p.provider,
                                togle_session::Provider::Codex | togle_session::Provider::Claude
                            ))),
                    GONE
                );
                self.leading.partners.book.set_automatic(session, enabled)?;
                Ok(Response::Done)
            }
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
        let wake = Self::wake_for(&kept.letter);
        self.leading
            .partners
            .book
            .edit(message, |item| item.wake = wake)?;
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
        let mut letters = self.leading.partners.book.visible(session, SHOWN)?;
        for letter in &mut letters {
            if let Some(scope) = self.leading.partners.tasks.get(&letter.id) {
                letter.text = scope.description().into();
            }
        }
        let mut waiting = BTreeMap::new();
        for letter in letters.iter().filter(|row| row.receipt == Receipt::Waiting) {
            let item = self.leading.partners.book.letter(&letter.id)?.cloned();
            if let Some(kept) = item
                && let Some(reason) = sent(&kept, self).note
            {
                waiting.insert(letter.id.clone(), reason);
            }
        }
        let cli = self.record(session).and_then(|(row, _)| row.cli);
        let setup = self.setup(session)?;
        let journal = self.cli.get(&session);
        Ok(View {
            setup,
            session,
            automatic: if cli.as_ref().is_some_and(|p| {
                matches!(
                    p.provider,
                    togle_session::Provider::Codex | togle_session::Provider::Claude
                )
            }) {
                Some(self.leading.partners.book.automatic(session)?)
            } else {
                None
            },
            attached: journal.is_some_and(|j| j.has_pickup()),
            mailbox: journal.map(|j| j.mailbox()).unwrap_or_default(),
            tools: journal.is_some_and(|j| j.accepts_agent_mail()),
            no_tools: cli.is_none_or(|cli| crate::cli::tools::adapter(cli.provider).is_none()),
            leads: self.leading.book.lead(session)?.is_some(),
            read_only: false,
            partners,
            others,
            more,
            letters,
            waiting,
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
