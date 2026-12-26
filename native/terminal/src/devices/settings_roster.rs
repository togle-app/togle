//! The switches of a paired device on this computer, and the question that some
//! of them ask first.
use super::setup::{Ask, Press};
use togle_native_terminal::{
    pages::settings::{
        Button, Line, More, Row,
        rights::{Peer, Right, Switch},
    },
    view::Look,
};

/// What someone can change about the rights now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lock {
    Open,
    /// The access through Togle is paused, so a right can only end.
    Paused,
    /// Nobody is signed in.
    Shut,
}

/// Whether the switch of a right does something now.
fn changes(switch: &Switch, lock: Lock) -> bool {
    match lock {
        Lock::Open => switch.usable,
        Lock::Paused => switch.usable && switch.on,
        Lock::Shut => false,
    }
}

pub(super) fn switches(
    peer: &Peer<'_>,
    computer: &str,
    lock: Lock,
    ask: Option<&Ask>,
) -> Vec<Line<'static, Press>> {
    let line = |switch: Switch| {
        let (device, right) = (peer.id().to_owned(), switch.right);
        let press = if switch.on || peer.review(right).is_none() {
            Press::Allow(device, right, !switch.on)
        } else {
            Press::Ask(Some(Ask::Right(device, right)))
        };
        let usable = changes(&switch, lock);
        let row = Row::new(switch.title).note(switch.note);
        Line::from(row.switch_as(switch.label, switch.on, usable.then_some(press)))
    };
    let [usual, finer] = peer.switches(computer);
    let mut lines = Vec::new();
    for switch in usual {
        let right = switch.right;
        lines.push(line(switch));
        if lock == Lock::Open && ask == Some(&Ask::Right(peer.id().to_owned(), right)) {
            lines.extend(question(peer, right));
        }
    }
    let finer: Vec<_> = finer.into_iter().map(line).collect();
    if !finer.is_empty() {
        let key = format!("permissions of {}", peer.id());
        lines.push(More::new("More permissions", finer).key(key).into());
    }
    lines
}

fn question(peer: &Peer<'_>, right: Right) -> Option<Line<'static, Press>> {
    let (words, allow) = peer.review(right)?;
    let press = Press::Allow(peer.id().to_owned(), right, true);
    Some(Line::Review(vec![
        Line::Text(words),
        Line::Buttons(vec![
            Button::new(Look::Outline, "Cancel", Press::Ask(None)),
            Button::new(Look::Primary, allow, press),
        ]),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_can_only_end_while_access_is_paused() {
        let switch = |on, usable| Switch {
            right: Right::Geni,
            title: "Allow Geni on phone",
            label: "Allow Geni on phone",
            note: String::new(),
            on,
            usable,
        };
        let (on, off) = (switch(true, true), switch(false, true));
        assert!(changes(&on, Lock::Open) && changes(&off, Lock::Open));
        assert!(changes(&on, Lock::Paused) && !changes(&off, Lock::Paused));
        assert!(!changes(&on, Lock::Shut));
        // One that comes with another right has no change of its own.
        let included = switch(true, false);
        assert!(!changes(&included, Lock::Open) && !changes(&included, Lock::Paused));
    }
}
