//! What Togle offers beside a shell: its last output as a draft for the agent
//! of the session, and a free port when a server found its own taken.
use super::route::warning;
use crate::{
    theme::{Palette, on_phone, palette},
    ui::{AgentMark, Symbol},
    view::{Look, *},
};
use egui::{Context, Id, Rect, Ui, vec2};
use taffy::prelude::AlignItems;
use togle_session::quote;

/// Togle recognizes no secrets, so the person has to look for them.
const EXACT: &str =
    "exactly these words when you press Send. Togle doesn’t check them for passwords or keys.";

/// The last output of a shell, before the person sends or keeps it.
pub struct Draft<'a> {
    /// Another one for each time that the dialog opens. The keyboard starts
    /// at the end of the words, and the first of them show.
    pub number: u64,
    /// The agent of the same session, on the same computer.
    pub agent: &'a str,
    pub text: &'a mut String,
    /// Earlier lines are missing.
    pub cut: bool,
    /// What the draft of the agent already holds and goes along.
    pub pictures: usize,
    pub quote: Option<&'a str>,
    /// The agent works on, and gets the message after that.
    pub waits: bool,
    pub problem: Option<&'a str>,
    /// Why it can't go to the agent at the moment.
    pub refused: Option<&'a str>,
    /// The words can wait in the draft of the agent.
    pub keeps: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Clear,
    Keep,
    Send,
    Close,
}

fn id(number: u64) -> Id {
    Id::new("shell-output").with(number)
}

/// Where the words stand.
pub fn field(number: u64) -> Id {
    id(number).with("words")
}

/// The words as a terminal shows them, with a scroll bar when there are many.
fn words<'a, A>(p: &'static Palette, field: Id, text: &'a mut String, tall: f32) -> El<'a, A> {
    let area = widget(move |ui: &mut Ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
        let room = ui.max_rect();
        egui::ScrollArea::vertical()
            .id_salt(field.with("scroll"))
            .auto_shrink(false)
            .show(ui, |ui| {
                let edit = egui::TextEdit::multiline(text)
                    .id(field)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .font(egui::FontId::monospace(12.5))
                    .text_color(p.ink)
                    .desired_width(f32::INFINITY)
                    .min_size(vec2(0., room.height()));
                let answer = ui.add(edit);
                field_info(&answer, "Words for the agent", text, "");
            });
    });
    col()
        .align(AlignItems::STRETCH)
        .h(tall)
        .pad((10., 11.))
        .fill(p.paper)
        .border(1., p.border)
        .radius(9.)
        .kid(area.grow())
}

pub fn draft<'a>(p: &'static Palette, tall: f32, page: Draft<'a>) -> Dialog<'a, Press> {
    let agent = page.agent;
    let empty = page.text.trim().is_empty();
    let long = !quote::fits_reply(page.text);
    let fits = !empty && !long;
    let ready = fits && page.refused.is_none();
    let send = if page.waits {
        format!("Send when {agent} is ready")
    } else {
        format!("Send to {agent}")
    };
    let along = match (page.pictures, page.quote) {
        (0, None) => None,
        (0, Some(quote)) => Some(format!(
            "Your draft also quotes “{quote}”. The quote goes along."
        )),
        (1, _) => Some("The picture in your draft goes along.".to_owned()),
        (count, _) => Some(format!("The {count} pictures in your draft go along.")),
    };
    let problem = page.problem.map(str::to_owned).or_else(|| {
        long.then(|| {
            format!(
                "Shorten it. A message has room for {} characters.",
                quote::REPLY_LIMIT
            )
        })
    });
    let problem = problem.or_else(|| page.refused.map(str::to_owned));
    let body = col()
        .align(AlignItems::STRETCH)
        .gap(11.)
        .kid(para(format!("{agent} gets {EXACT}")).m(0.))
        .kid(words(p, field(page.number), page.text, tall))
        .kid_if(page.cut, || {
            small(p, "This output is long. Only its end is here, and a mark shows where lines are missing.")
        })
        .maybe(along.map(|words| small(p, words)))
        .maybe(problem.map(|words| warning(p, &words).m(0.)));
    Dialog {
        title: format!("Ask {agent} about this output"),
        width: 640.,
        body,
        footer: vec![
            btn(p, Look::Text, "Clear")
                .disabled(empty)
                .on(Press::Clear)
                .css(|css| css.margin.right = taffy::prelude::auto()),
            btn(p, Look::Plain, "Cancel").on(Press::Close),
            btn(p, Look::Soft, "Keep as draft")
                .disabled(!fits || !page.keeps)
                .on(Press::Keep),
            btn(p, Look::Primary, send).disabled(!ready).on(Press::Send),
        ],
        close: Press::Close,
    }
}

/// Shows the dialog. It opens with the keyboard in the words.
pub fn show_draft(ctx: &Context, page: Draft<'_>) -> Vec<Press> {
    let p = palette(&ctx.style().visuals);
    let height = ctx.content_rect().height();
    let tall = (height - 380.).clamp(120., 300.);
    let number = page.number;
    let seen = dialog(ctx, id(number), narrow(ctx), draft(p, tall, page));
    starts_in(ctx, id(number), field(number));
    seen.actions
}

/// `.ask-master`: takes the last output of this shell to the agent.
pub fn ask<'a>(p: &'static Palette, agent: &str, mark: Option<AgentMark>) -> El<'a, ()> {
    press(p)
        .id("ask-agent")
        .px(12.)
        .weight(580)
        .ink(p.accent)
        .min_h(21.)
        .pad((1., 4.))
        .nowrap()
        .maybe(mark.map(|mark| tool_mark(p, mark, 14.)))
        .kid(text(format!("Ask {agent}")))
        .tip("Add the last command and its output to a draft for the agent")
        .on(())
}

/// A command found its port taken.
pub struct Port<'a> {
    pub port: u16,
    pub computer: &'a str,
    /// Who listens there, in one sentence.
    pub holder: &'a str,
    pub offer: PortOffer<'a>,
    /// The terminal that holds the port, when Togle can show it.
    pub go: Option<&'a str>,
    /// Why the command didn't get into the prompt.
    pub problem: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortOffer<'a> {
    Command {
        port: u16,
        command: &'a str,
        busy: bool,
    },
    /// Togle doesn't know how this command takes a port.
    Unknown {
        free: Option<u16>,
    },
    Full,
    /// The command stands in the prompt.
    Typed {
        port: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortPress {
    Use,
    Go,
    Close,
}

/// `.port-help`, on a card of its own because it lies over a real terminal.
/// `tall` is the height of its buttons.
fn port<'a>(p: &'static Palette, tall: f32, page: &Port<'_>) -> El<'a, PortPress> {
    let title = match page.offer {
        PortOffer::Typed { port } => format!("The command with port {port} is in the prompt."),
        _ => format!("Port {} is already in use on {}.", page.port, page.computer),
    };
    let mut lines = col().align(AlignItems::STRETCH).gap(3.).grow();
    lines = lines.kid(strong(p, title).px(12.5).line(1.4));
    let line = |words: String| text(words).px(12.).line(1.45).ink(p.muted);
    lines = match page.offer {
        PortOffer::Typed { .. } => lines.kid(line("Press Enter to start it.".into())),
        PortOffer::Command { command, .. } => lines.kid(line(page.holder.to_owned())).kid(
            text(command.to_owned())
                .face(Face::Mono)
                .px(12.)
                .line(1.45)
                .ink(p.body),
        ),
        PortOffer::Unknown { free } => {
            let known = "Togle doesn’t know how to give this command another port.";
            let free = free.map(|port| format!(" Port {port} is free."));
            lines
                .kid(line(page.holder.to_owned()))
                .kid(line(known.to_owned() + free.as_deref().unwrap_or_default()))
        }
        PortOffer::Full => lines
            .kid(line(page.holder.to_owned()))
            .kid(line("Togle found no free port after it.".into())),
    };
    let mut lines = lines.maybe(page.problem.map(|words| line(words.to_owned()).ink(p.warn)));
    let small = |look, words: String| {
        btn(p, look, words)
            .font(12., 500)
            .min_h(tall)
            .pad((5., 10.))
    };
    let mut buttons = Vec::new();
    if let PortOffer::Command { port, busy, .. } = page.offer {
        let press = small(Look::Soft, format!("Use port {port}"));
        buttons.push(
            press
                .tip("Puts the command into the prompt. You start it with Enter.")
                .disabled(busy)
                .on(PortPress::Use),
        );
    }
    let go = page
        .go
        .filter(|_| !matches!(page.offer, PortOffer::Typed { .. }));
    if let Some(name) = go {
        buttons.push(small(Look::Text, format!("Go to {name}")).on(PortPress::Go));
    }
    if !buttons.is_empty() {
        lines = lines.kid(row().wrap().gap(6.).m((6., 0., 2., 0.)).kids(buttons));
    }
    row()
        .id("port-help")
        .align(AlignItems::START)
        .gap(10.)
        .pad((9., 8., 9., 12.))
        .fill(p.float)
        .border(1., p.border)
        .radius(10.)
        .floating(p)
        .sense(egui::Sense::click())
        .kid(lines)
        .kid(
            btn_icon(p, Look::Quiet, Symbol::SmallX, 15., "Close this note")
                .fixed()
                .on(PortPress::Close),
        )
}

/// Shows the card under the prompt, which ends at `prompt`. Without room there
/// it stands over the oldest lines.
pub fn show_port(ui: &mut Ui, room: Rect, prompt: f32, page: &Port<'_>) -> Vec<PortPress> {
    let p = palette(ui.visuals());
    let tall = if on_phone(ui.ctx()) { 40. } else { 30. };
    let laid = lay(ui, port(p, tall, page), Some(room.width().min(560.)), None);
    let mut at = room.min;
    let under = at.y.max(prompt + 8.);
    if under + laid.size().y <= room.max.y {
        at.y = under;
    }
    laid.show(ui, at).actions
}

#[cfg(test)]
mod tests;
