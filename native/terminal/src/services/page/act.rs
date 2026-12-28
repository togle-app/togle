//! What each press on the page does.
use super::{
    Kept, LetterKey, Mail, Mailbox, Note, Offer, ServicePanel, Sheet,
    list::{Shown, Trouble},
};
use crate::services::{ServiceDestination, found::Place};
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::pages::{
    accounts::account,
    inbox::{Card, CardAction, Detail, InboxAction, TaskLink, write_reply},
};
use togle_session::{Service, group_reports::Page};

impl ServicePanel {
    pub(super) fn act(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        shown: &Shown,
        action: InboxAction,
    ) -> Option<ServiceDestination> {
        let kept = self.desk.open.clone();
        let message = match &shown.page.detail {
            Detail::Message(message) => Some(message),
            _ => None,
        };
        let desk = &mut self.desk;
        match action {
            InboxAction::Search(on) => {
                desk.search = on.then(String::new);
                self.relist();
            }
            InboxAction::CheckStatus => {
                let account = desk.account.clone();
                self.open_status(false, account);
            }
            InboxAction::Manage => return Some(ServiceDestination::Manage),
            InboxAction::Thread => return Some(ServiceDestination::AskAbout(kept?.key)),
            InboxAction::Account(at) => {
                let account = at.checked_sub(1).and_then(|at| shown.accounts.get(at));
                desk.account = account.cloned();
                desk.source = None;
                desk.search = None;
                desk.leave();
                desk.reading = false;
            }
            InboxAction::Source(at) => {
                let source = at.checked_sub(1).and_then(|at| shown.sources.get(at));
                desk.source = source.copied();
                desk.leave();
                desk.reading = false;
            }
            InboxAction::Connections => return Some(ServiceDestination::Tools),
            InboxAction::Mailbox(mailbox) => desk.turn(mailbox),
            InboxAction::ShowAll => {
                desk.search = None;
                desk.turn(Mailbox::All);
                desk.reading = false;
            }
            InboxAction::ShowMatches => {
                desk.turn(Mailbox::All);
                desk.reading = false;
            }
            InboxAction::Open(key) => {
                let mut order = shown.order.iter();
                let kept = order.find(|kept| kept.key.0 == key)?;
                desk.choose(kept.clone());
                desk.reading = true;
            }
            InboxAction::Step(by) => {
                let kept = kept?;
                let at = shown.order.iter().position(|one| one.key == kept.key)?;
                let next = shown.order.get(at.checked_add_signed(by)?)?;
                desk.choose(next.clone());
            }
            InboxAction::Back => desk.reading = false,
            InboxAction::Details => desk.details = !desk.details,
            InboxAction::Trouble(at) => {
                return Some(match shown.troubles.get(at)? {
                    Trouble::Device(device) => ServiceDestination::Device(device.clone()),
                    Trouble::Ask(words) => ServiceDestination::Ask(words.clone()),
                });
            }
            InboxAction::Connect => {
                self.error = None;
                desk.connect(Service::Email);
            }
            InboxAction::Agents => return Some(ServiceDestination::Profiles),
            InboxAction::Find => return Some(ServiceDestination::AskGeni(Page::Inbox.into())),
            InboxAction::Summarize => {
                let source = desk.source.map_or("my inbox", Service::label);
                return Some(ServiceDestination::Ask(format!("Summarize {source}")));
            }
            InboxAction::Compose => self.compose(),
            InboxAction::Snooze => {
                let kept = kept?;
                if message?.snoozed? {
                    self.snooze(ctx, kept.key, None, String::new());
                } else {
                    desk.sheet = Some(Sheet::Snooze(kept));
                }
            }
            InboxAction::Handle => {
                let handled = message?.handled?;
                self.handle(ctx, kept?.key, !handled);
            }
            InboxAction::Task => {
                let message = message?;
                let card = match &message.card {
                    Some(Card::Said(said)) => said.task.clone(),
                    _ => None,
                };
                match card.or_else(|| message.task.clone())? {
                    TaskLink::Open(_) => {
                        let task = self.linked_task(&kept?.key)?;
                        return Some(ServiceDestination::Task(task));
                    }
                    TaskLink::Making => {}
                    TaskLink::Make => {
                        let kept = kept?;
                        let title = kept.title.clone();
                        desk.sheet = Some(Sheet::Task(kept, title));
                    }
                }
            }
            InboxAction::Reply => {
                desk.paper()?.writing = true;
                write_reply(ctx);
            }
            InboxAction::Fold => desk.paper()?.writing = false,
            InboxAction::Discard => {
                let key = kept?.key;
                let paper = desk.paper()?;
                let old = std::mem::take(&mut paper.reply);
                (paper.writing, paper.drafting) = (false, None);
                // A wording for a draft that is gone has no use.
                paper.suggested = None;
                if !old.trim().is_empty() {
                    let undo = Offer::Write(key, old);
                    desk.note = Some(Note::new("Draft discarded").offer("Undo", undo));
                }
            }
            InboxAction::Suggestion(replace) => self.suggestion(kept?.key, replace),
            InboxAction::Keep(mine) => {
                let key = kept?.key;
                if let Some(old) = desk.paper()?.settle(!mine) {
                    let undo = Offer::Write(key, old);
                    desk.note = Some(Note::new("Draft replaced").offer("Undo", undo));
                }
            }
            InboxAction::CopyDraft => {
                let paper = desk.papers.get(&kept?.key)?;
                ctx.copy_text(paper.reply.trim().to_owned());
                desk.note = Some(Note::new("Draft copied"));
            }
            InboxAction::Draft => self.draft(ctx, client),
            InboxAction::Review => {
                let kept = kept?;
                self.write_reply_now(client, &kept.key);
                self.desk.sheet = Some(Sheet::Review(kept));
            }
            InboxAction::Retry => {
                if let Some(kept) = kept {
                    self.talks.again(&kept.key);
                }
            }
            InboxAction::Recover(step, failure) => self.recover(client, step, failure),
            InboxAction::Card(CardAction::Times(action)) => return self.times_action(action),
            // The page offers these only for data that this window lacks.
            InboxAction::Geni | InboxAction::Card(_) => {}
        }
        None
    }

    /// The task of a letter, as its conversation or its report names it.
    fn linked_task(&self, key: &LetterKey) -> Option<u64> {
        let view = self.talks.view(key).and_then(|view| view.task);
        view.or_else(|| {
            let found = self.found();
            found.iter().find(|one| one.key == *key)?.task
        })
    }

    /// Starts a new email from an account that has one, or connects one first.
    fn compose(&mut self) {
        let mut accounts: Vec<String> = Vec::new();
        for job in self.sources() {
            if job.schedule.service == Some(Service::Email) {
                accounts.push(account(&job.schedule.title, job.schedule.service));
            }
        }
        for one in self.found() {
            if one.service == Some(Service::Email) && matches!(one.place, Place::Paired(..)) {
                accounts.push(one.account);
            }
        }
        accounts.sort();
        accounts.dedup();
        if accounts.is_empty() {
            self.error = None;
            self.desk.connect(Service::Email);
            return;
        }
        let chosen = self.desk.account.as_ref();
        let chosen = accounts.iter().position(|name| Some(name) == chosen);
        self.desk.sheet = Some(Sheet::Compose(Mail {
            chosen: chosen.unwrap_or(0),
            accounts,
            ..Mail::default()
        }));
    }

    /// Shows a letter from another page, in the view that lists it.
    pub(in crate::services) fn reveal(&mut self, key: &LetterKey) {
        let (kept, listed) = {
            let found = self.found();
            let Some(one) = found.iter().find(|one| one.key == *key) else {
                return;
            };
            let rows = self.rows(&found);
            (Kept::of(one), rows.iter().any(|row| row.key == *key))
        };
        let desk = &mut self.desk;
        if !listed {
            desk.mailbox = Mailbox::All;
            (desk.account, desk.source, desk.search) = (None, None, None);
        }
        desk.choose(kept);
        desk.reading = true;
        desk.sheet = None;
    }
}
