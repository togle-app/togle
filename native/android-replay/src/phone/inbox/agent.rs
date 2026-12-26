//! The conversation with the agent of a shared source, in the panel that a
//! computer has for the agents of its accounts. It takes the whole screen.
use super::{Around, Effect, Inbox, follow, talk::ask};
use eframe::egui::{Id, Sense, Ui};
use togle_native_terminal::{
    areas::talk::{self, Talk},
    pages::accounts::panel::{PanelAction, Tab, panel},
    ui::{group::InboxList, take_back},
    view,
};
use togle_session::{InboxAccess, InboxCommand};

/// The agent whose conversation is on the screen.
pub(super) struct Open {
    pub host: String,
    pub access: InboxAccess,
    /// Its list came from "Manage Inbox", and going back leads there.
    pub manage: bool,
    /// Someone wants to see what it said before the first question.
    pub before: bool,
}

/// Draws the conversation, and says what someone or the page needs next.
pub(super) fn show(
    inbox: &mut Inbox,
    ui: &mut Ui,
    report: &InboxList<'_>,
    around: &Around<'_>,
) -> Option<Effect> {
    let ctx = ui.ctx().clone();
    let open = inbox.agent.as_ref()?;
    let (manage, before) = (open.manage, open.before);
    let field = Id::new(("inbox-talk", &open.host, &open.access.grant));
    let held = inbox.talk.selected() == Some((open.host.as_str(), &open.access));
    match around.agent {
        // Its computer refused or could not say, and a note tells that.
        Some(_) if !held => {
            inbox.close();
            ctx.request_repaint();
            return None;
        }
        Some(_) => {}
        // The question stays with the agent as it was, and nothing goes out.
        None => inbox.talk.close(),
    }
    let (name, way_back) = match manage {
        true => ("Back to Manage Inbox", Effect::Agents(true)),
        false => ("Back to Inbox Geni", Effect::Geni),
    };
    if take_back(&ctx) {
        inbox.close();
        ctx.request_repaint();
        return Some(way_back);
    }

    let p = view::colors(ui);
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let busy = inbox.talk.waits();
    let mut none = String::new();
    let (known, draft) = match inbox.talk.talk() {
        Some((known, draft)) => (Some(known), draft),
        None => (None, &mut none),
    };
    // A new turn comes into view. Someone who reads an earlier one stays.
    let last = known.map(|view| {
        let last = view.turns.last().map(|one| one.at);
        (view.channel.clone(), last, view.waiting)
    });
    let reveal = last.is_some() && last != inbox.revealed;
    let hides = known.is_some_and(|view| talk::hides(view, before));
    let page = match around.agent {
        Some(who) => talk::panel(
            ui,
            rect.width(),
            Talk {
                who,
                back: name.to_owned(),
                view: known,
                draft,
                field,
                busy,
                before,
                reveal,
            },
        ),
        None => talk::changed(name.to_owned()),
    };
    let seen = view::show(ui, rect, panel(p, page, true));
    inbox.revealed = last.or(inbox.revealed.take());

    for action in seen.actions {
        ctx.request_repaint();
        match action {
            PanelAction::Close => {
                inbox.close();
                return None;
            }
            PanelAction::Back => {
                inbox.close();
                return Some(way_back);
            }
            PanelAction::Switch => {
                inbox.close();
                return Some(Effect::Agents(manage));
            }
            // The panel of the accounts has the controls of every agent.
            PanelAction::Tab(Tab::Controls) => {
                if let Some(who) = around.agent {
                    inbox.close();
                    return Some(Effect::Controls(who.ticket.clone(), manage));
                }
            }
            PanelAction::Earlier if hides => {
                if let Some(open) = &mut inbox.agent {
                    open.before = true;
                }
            }
            PanelAction::Earlier => {
                let view = inbox.talk.view();
                if let Some(before) = view.and_then(|view| view.earlier.clone()) {
                    inbox.talk.tell(InboxCommand::Earlier { before });
                }
            }
            PanelAction::Suggest(at) => {
                if let Some(words) = talk::suggestion(at) {
                    ask(inbox, words.to_owned(), false);
                }
            }
            PanelAction::Send => {
                let words = inbox.talk.talk().map(|(_, draft)| draft.trim().to_owned());
                ask(inbox, words.unwrap_or_default(), false);
            }
            PanelAction::Stop => inbox.talk.tell(InboxCommand::Stop),
            PanelAction::Copy(words) => ctx.copy_text(words),
            _ => {}
        }
    }
    inbox.show_note(&ctx);
    follow(inbox, &ctx, report, around.ready)
}
