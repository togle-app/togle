//! What opens over the Inbox of a phone: the times for Snooze, the look over a
//! reply and a new email.
use super::{Inbox, data};
use eframe::egui::{Context, Id};
use togle_native_terminal::{
    lend,
    pages::{
        accounts::account,
        inbox::{self as page, Here, ReviewAction, SnoozeAction, review, snooze},
    },
    theme::{Palette, palette},
    ui::Symbol,
    view,
};
use togle_session::InboxCommand;

const SNOOZE: &str =
    "Move this conversation to Later on both devices. You can bring it back anytime.";

pub(super) enum Sheet {
    Snooze,
    Review,
    /// A new email.
    Compose(Mail),
    /// The new email before someone copies it.
    Sending(Mail),
}

impl Sheet {
    /// The new email that this is about.
    pub fn mail(&self) -> Option<&Mail> {
        match self {
            Self::Compose(mail) | Self::Sending(mail) => Some(mail),
            Self::Snooze | Self::Review => None,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Mail {
    /// The accounts that have email.
    pub accounts: Vec<String>,
    pub chosen: usize,
    pub to: String,
    pub subject: String,
    pub words: String,
}

impl Mail {
    /// Someone wrote something that only this phone has.
    pub fn written(&self) -> bool {
        let fields = [&self.to, &self.subject, &self.words];
        fields.iter().any(|words| !words.trim().is_empty())
    }

    /// The account that it goes out from.
    pub fn from(&self) -> Option<&str> {
        self.accounts.get(self.chosen).map(String::as_str)
    }
}

/// Draws the open sheet. Each of them says what is open after it.
pub(super) fn show(inbox: &mut Inbox, ctx: &Context, shown: &data::Shown<'_>) {
    let Some(open) = inbox.sheet.take() else {
        return;
    };
    let p = palette(&ctx.style().visuals);
    let next = lend::taken(
        inbox,
        open,
        |inbox, sheet| match sheet {
            Sheet::Snooze => show_snooze(inbox, ctx, p, shown),
            Sheet::Review => show_review(inbox, ctx, p, shown),
            Sheet::Compose(mail) => show_compose(inbox, ctx, p, mail),
            Sheet::Sending(mail) => show_sending(inbox, ctx, p, mail),
        },
        |inbox, sheet| inbox.sheet = Some(sheet),
    );
    inbox.sheet = next;
}

fn show_snooze(
    inbox: &mut Inbox,
    ctx: &Context,
    p: &'static Palette,
    shown: &data::Shown<'_>,
) -> Option<Sheet> {
    let times = Here::now().snoozes();
    let page = page::Snooze {
        words: SNOOZE.to_owned(),
        options: times.iter().map(|(words, _)| words.clone()).collect(),
    };
    let seen = view::dialog(ctx, Id::new("phone-snooze"), true, snooze(p, &page));
    let mut next = Some(Sheet::Snooze);
    for action in seen.actions {
        next = None;
        ctx.request_repaint();
        if let SnoozeAction::Until(at) = action
            && let Some((words, until)) = times.get(at)
            && let Some(row) = shown.open
            && let Some(view) = inbox.talk.view()
        {
            let revision = view.revision.clone();
            let until = Some(*until);
            inbox.moves(row.data, false, format!("Snoozed until {words}"));
            inbox.tell(InboxCommand::Snooze { revision, until });
        }
    }
    next
}

fn show_review(
    inbox: &mut Inbox,
    ctx: &Context,
    p: &'static Palette,
    shown: &data::Shown<'_>,
) -> Option<Sheet> {
    let row = shown.open?;
    let words = inbox.paper().map(|paper| paper.reply.trim().to_owned());
    let words = words.filter(|words| !words.is_empty())?;
    let item = row.data;
    let service = data::service(row, &[]);
    let account = account(&item.source, service);
    let content = page::copy_review(
        service,
        &account,
        &item.title,
        item.sender.as_deref(),
        item.channel.as_deref(),
        None,
    );
    let width = ctx.content_rect().width();
    let dialog = review(p, &content, &words, width);
    let seen = view::dialog(ctx, Id::new("phone-review"), true, dialog);
    let mut next = Some(Sheet::Review);
    for action in seen.actions {
        next = None;
        ctx.request_repaint();
        match action {
            ReviewAction::Confirm => {
                ctx.copy_text(words.clone());
                inbox.note = Some(page::copied(service));
            }
            ReviewAction::Edit => page::write_reply(ctx),
            ReviewAction::Close => {}
        }
    }
    next
}

/// Closes a new email. What someone wrote is there again the next time.
fn close(inbox: &mut Inbox, mail: &Mail) -> Option<Sheet> {
    if mail.written() {
        inbox.note = Some("Draft kept on this phone.".to_owned());
    }
    inbox.put_away(mail.clone());
    None
}

fn show_compose(
    inbox: &mut Inbox,
    ctx: &Context,
    p: &'static Palette,
    mail: &mut Mail,
) -> Option<Sheet> {
    let ready = page::valid_address(&mail.to)
        && !mail.subject.trim().is_empty()
        && !mail.words.trim().is_empty();
    let from: Vec<String> = mail
        .accounts
        .iter()
        .map(|account| format!("{account} account"))
        .collect();
    let content = page::Compose {
        title: "New email".to_owned(),
        from: from.clone(),
        chosen: mail.chosen,
        answer: false,
        ready,
        problem: None,
    };
    let width = ctx.content_rect().width();
    let focused = ctx.memory(|memory| memory.focused());
    let fields = page::ComposeFields {
        to: &mut mail.to,
        subject: &mut mail.subject,
        words: &mut mail.words,
    };
    let id = Id::new("phone-compose");
    let dialog = page::compose(p, &content, fields, width, focused);
    let seen = view::dialog(ctx, id, true, dialog);
    view::starts_in(ctx, id, page::compose_start(false));
    if let Some(chosen) = view::pick(seen.answer("mail-from"), &from, Some(mail.chosen)) {
        mail.chosen = chosen;
        ctx.request_repaint();
    }
    let mut next = Some(Sheet::Compose(mail.clone()));
    for action in seen.actions {
        ctx.request_repaint();
        next = match action {
            page::ComposeAction::Review => Some(Sheet::Sending(mail.clone())),
            page::ComposeAction::Close => close(inbox, mail),
        };
    }
    next
}

fn show_sending(
    inbox: &mut Inbox,
    ctx: &Context,
    p: &'static Palette,
    mail: &Mail,
) -> Option<Sheet> {
    let account = mail.from().unwrap_or_default().to_owned();
    let content = page::Review {
        title: "Review email".to_owned(),
        from: format!("Sending from {account}"),
        address: format!("{account} account"),
        route: None,
        confirm: false,
        to: Some((mail.to.trim().to_owned(), mail.subject.trim().to_owned())),
        note: "Togle can’t send it yet. Copy the email and paste it in your mail.".to_owned(),
        problem: None,
        changed: false,
        act: ("Copy email".to_owned(), Some(Symbol::Copy)),
    };
    let words = mail.words.trim().to_owned();
    let width = ctx.content_rect().width();
    let dialog = review(p, &content, &words, width);
    let seen = view::dialog(ctx, Id::new("phone-sending"), true, dialog);
    let mut next = Some(Sheet::Sending(mail.clone()));
    for action in seen.actions {
        ctx.request_repaint();
        next = match action {
            ReviewAction::Confirm => {
                ctx.copy_text(format!(
                    "To: {}\nSubject: {}\n\n{words}",
                    mail.to.trim(),
                    mail.subject.trim()
                ));
                inbox.note = Some("Email copied. Paste it in your mail.".to_owned());
                None
            }
            ReviewAction::Edit => Some(Sheet::Compose(mail.clone())),
            ReviewAction::Close => close(inbox, mail),
        };
    }
    next
}
