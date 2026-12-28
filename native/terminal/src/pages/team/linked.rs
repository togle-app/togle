//! The sessions that a Geni session leads.
use super::{Chat, Member, Part, Room, TeamAction, agent};
use crate::{theme::Palette, ui::Symbol, view::*};
use taffy::prelude::{AlignItems, JustifyContent};

pub(super) fn column<'a>(p: &'static Palette, chat: &Chat, room: Room) -> Part<'a> {
    let manage = btn_with(p, Look::Text, Symbol::Plus, "Manage")
        .px(12.5)
        .gap(3.)
        .pad((5., 3.))
        .disabled(!chat.manages)
        .on(TeamAction::Manage);
    let count = flex()
        .center()
        .square(20.)
        .fixed()
        .radius(7.)
        .fill(p.strong)
        .kid(
            text(chat.members.len().to_string())
                .ink(p.muted)
                .font(12., 565)
                .line(1.45)
                .spacing(-0.18),
        );
    let title = row().gap(4.).grow().kids([
        h3(p, "Linked sessions").px(14.).spacing(-0.18).nowrap(),
        count,
    ]);
    let members = chat
        .members
        .iter()
        .map(|one| member(p, one, chat.read_button));
    let link = || {
        flex().kid(
            btn_with(p, Look::Soft, Symbol::Plus, "Link sessions")
                .px(12.5)
                .on(TeamAction::Manage),
        )
    };
    let policy = flex()
        .gap(8.)
        .m((17., 4.))
        .ink(p.muted)
        .px(12.)
        .line(1.55)
        .align(AlignItems::START)
        .kids([
            icon(Symbol::Shield, 17.).mt(2.),
            text("Review Geni assignments here. Agents can message each other directly.").grow(),
        ]);
    // The margins of the parts below each other overlap.
    block()
        .pad((16., clamp(14., room.part(1.5), 21.)))
        .kid(row().gap(3.).mb(14.).kids([title, manage]))
        .kids(members)
        .kid_if(chat.members.is_empty() && chat.manages, link)
        .kid(policy)
}

fn member<'a>(p: &'static Palette, one: &Member, reads: bool) -> Part<'a> {
    let key = || one.key.clone();
    let arrow = if one.open {
        Symbol::Up
    } else {
        Symbol::Chevron
    };
    let head = press(p)
        .css(|css| css.justify_self = None)
        .gap(9.)
        .justify(JustifyContent::FLEX_START)
        .text_align(egui::Align::Min)
        .hover(|skin| skin.ink = Some(p.accent))
        .kids(agent(p, one.mark, &one.title, &one.detail))
        .kid(icon(arrow, 15.).ink(p.muted))
        .label(format!("Inspect {}", one.title))
        .selected(one.open)
        .id(("team-inspect", &one.key))
        .on(TeamAction::Inspect(key()));
    let state = row()
        .m((13., 0., 12.))
        .kid(status(p, one.state, one.phase))
        .kid(small(p, &one.project).ellipsis().to_end());
    let terminal = member_btn(btn_of(
        p,
        Look::Text,
        [text("Terminal"), icon(Symbol::ArrowNe, 13.)],
    ))
    .label(format!("Open {} terminal", one.title))
    .on(TeamAction::Terminal(key()));
    let message = match &one.closed {
        None => member_btn(btn(p, Look::Outline, "Message"))
            .label(format!("Message {}", one.title))
            .on(TeamAction::Message(key())),
        Some(reason) => inline()
            .font(12., 450)
            .ink(p.muted)
            .kids([icon(Symbol::Lock, 13.), text(reason)]),
    };
    block()
        .mb(12.)
        .pad((15., 13., 12.))
        .border(1., p.line)
        .fill(p.paper)
        .radius(13.)
        .id(("team-member", &one.key))
        .kids([head, state])
        .kid_if(one.open, || more(p, one, reads))
        .kid(
            row()
                .wrap()
                .gap(5.)
                .justify(JustifyContent::SPACE_BETWEEN)
                .kids([message, terminal]),
        )
}

fn member_btn<'a>(el: Part<'a>) -> Part<'a> {
    el.px(12.5).pad((5., 9.)).min_h(30.)
}

/// What a linked agent did last, and what to do about it.
fn more<'a>(p: &'static Palette, one: &Member, reads: bool) -> Part<'a> {
    let press = |words: &str| btn(p, Look::Text, words).px(12.5).ml(-6.);
    col()
        .align(AlignItems::STRETCH)
        .m((6., 0., 12.))
        .pad((10., 0., 6.))
        .border_t(1., p.line)
        .border_b(1., p.line)
        .kid(text(&one.summary).px(13.).line(1.55).selectable())
        .kid(
            flex()
                .wrap()
                .kid_if(one.task, || {
                    press("Open task")
                        .label(format!("Open {} task", one.title))
                        .on(TeamAction::MemberTask(one.key.clone()))
                })
                .kid_if(reads, || {
                    press("Read latest")
                        .label(format!("Read the latest from {}", one.title))
                        .disabled(!one.reads)
                        .on(TeamAction::Read(one.key.clone()))
                }),
        )
}
