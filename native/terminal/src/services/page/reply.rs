//! Replies and new emails: how someone writes one, the look over it before it
//! leaves the page, and until when a letter waits.
use super::{Kept, Mail, Note, ServicePanel, Sheet};
use crate::services::found::{Found, Place};
use chrono::Utc;
use eframe::egui::{self, Id};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::inbox::{
        Compose, ComposeAction, ComposeFields, NewTask, NewTaskAction, Review, ReviewAction,
        Snooze, SnoozeAction, compose, compose_start, copied, copy_review, new_task,
        new_task_start, review, snooze, snooze_times, valid_address,
    },
    theme::palette,
    ui::Symbol,
    view,
};
use togle_session::{AgentProfile, InboxCommand, Service};

const SNOOZE: &str =
    "Move this conversation to Later on both devices. You can bring it back anytime.";

/// The words of a reply before it leaves the page.
struct Ready {
    page: Review,
    words: String,
    done: String,
    mail: bool,
}

impl ServicePanel {
    fn ready(&self, one: &Found<'_>, workers: &[&AgentProfile]) -> Option<Ready> {
        let paper = self.desk.papers.get(&one.key);
        let words = paper.map(|paper| paper.reply.trim().to_owned());
        let words = words.filter(|words| !words.is_empty())?;
        let service = one.service;
        let route = match &one.place {
            Place::Here(job, ..) => Some(self.route(job, workers)),
            Place::Paired(..) => None,
        };
        let page = copy_review(
            service,
            &one.account,
            one.title,
            one.who,
            one.channel,
            route,
        );
        Some(Ready {
            page,
            words,
            done: copied(service),
            mail: matches!(service, Some(Service::Email) | None),
        })
    }

    pub(super) fn show_review(
        &mut self,
        ctx: &egui::Context,
        kept: Kept,
        workers: &[&AgentProfile],
    ) {
        let p = palette(&ctx.style().visuals);
        let shown = {
            let found = self.found();
            kept.find(&found).and_then(|one| self.ready(one, workers))
        };
        let Some(Ready {
            page,
            words,
            done,
            mail,
        }) = shown
        else {
            // Another check took it away, or the box is empty now.
            self.desk.note = Some(Note::new("This message changed. Open it again."));
            ctx.request_repaint();
            return;
        };
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("inbox-review");
        let seen = view::dialog(ctx, id, narrow, review(p, &page, &words, app));
        let mut next = Some(Sheet::Review(kept.clone()));
        for action in seen.actions {
            next = match action {
                ReviewAction::Confirm => {
                    self.desk.note = Some(deliver(ctx, &words, done.clone()));
                    self.events.push((kept.key.clone(), "Copied a reply"));
                    None
                }
                ReviewAction::Edit if mail => Some(Sheet::Edit(kept.clone())),
                ReviewAction::Edit | ReviewAction::Close => None,
            };
            ctx.request_repaint();
        }
        self.desk.sheet = next;
    }

    /// The reply to a mail in a dialog, with its addresses.
    pub(super) fn show_edit(&mut self, ctx: &egui::Context, kept: Kept) {
        let p = palette(&ctx.style().visuals);
        let known = {
            let found = self.found();
            kept.find(&found).map(|one| {
                let to = one.who.unwrap_or_default().to_owned();
                (
                    one.key.clone(),
                    to,
                    one.title.to_owned(),
                    one.account.clone(),
                )
            })
        };
        let Some((key, mut to, title, account)) = known else {
            return;
        };
        let mut subject = format!("Re: {title}");
        let paper = self.desk.papers.entry(key).or_default();
        paper.writing = true;
        let page = Compose {
            title: "Edit reply".into(),
            from: vec![format!("{account} account")],
            chosen: 0,
            answer: true,
            ready: !paper.reply.trim().is_empty(),
            problem: None,
        };
        let before = paper.reply.clone();
        let fields = ComposeFields {
            to: &mut to,
            subject: &mut subject,
            words: &mut paper.reply,
        };
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("inbox-edit");
        let focused = ctx.memory(|memory| memory.focused());
        let seen = view::dialog(ctx, id, narrow, compose(p, &page, fields, app, focused));
        view::starts_in(ctx, id, compose_start(true));
        if paper.reply != before {
            paper.typed();
        }
        let mut next = Some(Sheet::Edit(kept.clone()));
        for action in seen.actions {
            next = match action {
                ComposeAction::Review => Some(Sheet::Review(kept.clone())),
                ComposeAction::Close => None,
            };
            ctx.request_repaint();
        }
        self.desk.sheet = next;
    }

    /// A new email from one of the accounts.
    pub(super) fn show_compose(&mut self, ctx: &egui::Context, mut mail: Mail) {
        let p = palette(&ctx.style().visuals);
        let ready = valid_address(&mail.to)
            && !mail.subject.trim().is_empty()
            && !mail.words.trim().is_empty();
        let from: Vec<String> = mail
            .accounts
            .iter()
            .map(|account| format!("{account} account"))
            .collect();
        let page = Compose {
            title: "New email".into(),
            from: from.clone(),
            chosen: mail.chosen,
            answer: false,
            ready,
            problem: None,
        };
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("inbox-compose");
        let focused = ctx.memory(|memory| memory.focused());
        let fields = ComposeFields {
            to: &mut mail.to,
            subject: &mut mail.subject,
            words: &mut mail.words,
        };
        let seen = view::dialog(ctx, id, narrow, compose(p, &page, fields, app, focused));
        view::starts_in(ctx, id, compose_start(false));
        let chosen = view::pick(seen.answer("mail-from"), &from, Some(mail.chosen));
        if let Some(chosen) = chosen {
            mail.chosen = chosen;
            ctx.request_repaint();
        }
        let mut next = Some(Sheet::Compose(mail.clone()));
        for action in seen.actions {
            next = match action {
                ComposeAction::Review => Some(Sheet::Sending(mail.clone())),
                ComposeAction::Close => None,
            };
            ctx.request_repaint();
        }
        self.desk.sheet = next;
    }

    /// The look over a new email.
    pub(super) fn show_sending(&mut self, ctx: &egui::Context, mail: Mail) {
        let p = palette(&ctx.style().visuals);
        let account = mail.accounts.get(mail.chosen).cloned().unwrap_or_default();
        let page = Review {
            title: "Review email".into(),
            from: format!("Sending from {account}"),
            address: format!("{account} account"),
            route: None,
            confirm: false,
            to: Some((mail.to.trim().to_owned(), mail.subject.trim().to_owned())),
            note: "Togle can’t send it yet. Copy the email and paste it in your mail.".into(),
            problem: None,
            changed: false,
            act: ("Copy email".into(), Some(Symbol::Copy)),
        };
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("inbox-sending");
        let words = mail.words.trim().to_owned();
        let seen = view::dialog(ctx, id, narrow, review(p, &page, &words, app));
        let mut next = Some(Sheet::Sending(mail.clone()));
        for action in seen.actions {
            next = match action {
                ReviewAction::Confirm => {
                    let text = format!(
                        "To: {}\nSubject: {}\n\n{words}",
                        mail.to.trim(),
                        mail.subject.trim()
                    );
                    let done = "Email copied. Paste it in your mail.";
                    self.desk.note = Some(deliver(ctx, &text, done.into()));
                    None
                }
                ReviewAction::Edit => Some(Sheet::Compose(mail.clone())),
                ReviewAction::Close => None,
            };
            ctx.request_repaint();
        }
        self.desk.sheet = next;
    }

    /// Asks until when a letter waits.
    pub(super) fn show_snooze(&mut self, ctx: &egui::Context, kept: Kept) {
        let p = palette(&ctx.style().visuals);
        let key = {
            let found = self.found();
            kept.find(&found).map(|one| one.key.clone())
        };
        let Some(key) = key else {
            return;
        };
        let options = snooze_times(Utc::now().with_timezone(&self.zone()));
        let page = Snooze {
            words: SNOOZE.into(),
            options: options.iter().map(|(words, _)| words.clone()).collect(),
        };
        let narrow = view::narrow(ctx);
        let seen = view::dialog(ctx, Id::new("inbox-snooze"), narrow, snooze(p, &page));
        let mut next = Some(Sheet::Snooze(kept));
        for action in seen.actions {
            if let SnoozeAction::Until(at) = action
                && let Some((words, until)) = options.get(at)
            {
                let words = format!("Snoozed until {words}");
                self.snooze(ctx, key.clone(), Some(*until), words);
            }
            next = None;
            ctx.request_repaint();
        }
        self.desk.sheet = next;
    }

    /// Names the task before the computer of the letter makes it.
    pub(super) fn show_task(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        kept: Kept,
        mut title: String,
    ) {
        let p = palette(&ctx.style().visuals);
        let host = {
            let found = self.found();
            match kept.find(&found).map(|one| &one.place) {
                Some(Place::Paired(host, _)) => Some(host.name.to_owned()),
                Some(Place::Here(..)) => Some(self.here()),
                None => None,
            }
        };
        let Some(host) = host else {
            return;
        };
        let page = NewTask { host };
        let id = Id::new("inbox-new-task");
        let focused = ctx.memory(|memory| memory.focused());
        let dialog = new_task(p, &page, &mut title, focused);
        let seen = view::dialog(ctx, id, view::narrow(ctx), dialog);
        view::starts_in(ctx, id, new_task_start());
        let mut next = Some(Sheet::Task(kept.clone(), title.clone()));
        for action in seen.actions {
            next = None;
            if action == NewTaskAction::Create {
                self.make_task(ctx, client, &kept, title.trim().to_owned());
            }
            ctx.request_repaint();
        }
        self.desk.sheet = next;
    }

    fn make_task(&mut self, ctx: &egui::Context, client: &mut Client, kept: &Kept, title: String) {
        // The request goes to the letter that is open.
        if self.desk.open.as_ref().map(|open| &open.key) != Some(&kept.key) {
            return;
        }
        let view = self.talk().view.map(|view| view.revision.clone());
        let Some(revision) = view else {
            return;
        };
        let title = Some(title).filter(|title| !title.is_empty());
        let told = self.tell(ctx, client, InboxCommand::CreateTask { revision, title });
        if told && !self.talks.is_here(&kept.key) {
            self.events.push((kept.key.clone(), "Created a task"));
        }
        self.made_tasks();
    }
}

/// Everything that happens when someone confirms a reply. This computer
/// reads the accounts and can't write to them, so the text goes to the
/// clipboard.
fn deliver(ctx: &egui::Context, words: &str, done: String) -> Note {
    ctx.copy_text(words.to_owned());
    Note::new(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_email_needs_an_address_that_a_mail_program_takes() {
        assert!(valid_address("maya@northstar.example"));
        for wrong in [
            "",
            "maya",
            "maya@",
            "@host.de",
            "ma ya@host.de",
            "maya@host",
        ] {
            assert!(!valid_address(wrong), "{wrong}");
        }
    }
}
