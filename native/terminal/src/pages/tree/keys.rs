//! The arrow keys in the tree of sessions.
use super::{Branch, Tree, TreeAction};
use crate::view::Seen;
use egui::{EventFilter, Key, Modifiers, Ui};

/// A row that shows, with how deep it stands and whether it is open.
struct Row<'a> {
    key: &'a str,
    depth: usize,
    open: Option<bool>,
}

/// Up and down go through the rows, right opens a branch or enters it, and
/// left closes it or goes to the row around it.
pub fn keys(ui: &Ui, seen: &Seen<TreeAction>, tree: &Tree) -> Option<TreeAction> {
    let focus = ui.memory(|memory| memory.focused())?;
    let rows = rows(tree);
    let id = |row: &Row<'_>| seen.answer(row.key).map(|answer| answer.id);
    let at = rows.iter().position(|row| id(row) == Some(focus))?;
    let arrows = EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(focus, arrows));
    let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let go = |to: Option<usize>| {
        if let Some(id) = to.and_then(|to| rows.get(to)).and_then(id) {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    };
    let row = &rows[at];
    if pressed(Key::ArrowDown) {
        go(Some(at + 1));
    } else if pressed(Key::ArrowUp) {
        go(at.checked_sub(1));
    } else if pressed(Key::Home) {
        go(Some(0));
    } else if pressed(Key::End) {
        go(rows.len().checked_sub(1));
    } else if pressed(Key::ArrowRight) {
        if row.open == Some(false) {
            return Some(TreeAction::Fold(row.key.to_owned()));
        }
        go(rows
            .get(at + 1)
            .filter(|next| next.depth > row.depth)
            .map(|_| at + 1));
    } else if pressed(Key::ArrowLeft) {
        if row.open == Some(true) {
            return Some(TreeAction::Fold(row.key.to_owned()));
        }
        go(rows[..at].iter().rposition(|other| other.depth < row.depth));
    }
    None
}

fn rows(tree: &Tree) -> Vec<Row<'_>> {
    let mut rows = Vec::new();
    for one in &tree.computers {
        rows.push(Row {
            key: &one.key,
            depth: 0,
            open: Some(one.open),
        });
        if one.open {
            add(&mut rows, &one.branches, 1);
        }
    }
    rows
}

fn add<'a>(rows: &mut Vec<Row<'a>>, branches: &'a [Branch], depth: usize) {
    for branch in branches {
        match branch {
            Branch::Folder(one) => {
                rows.push(Row {
                    key: &one.key,
                    depth,
                    open: (!one.bare).then_some(one.open),
                });
                if one.open {
                    add(rows, &one.branches, depth + 1);
                }
            }
            Branch::Session(one) => rows.push(Row {
                key: &one.key,
                depth,
                open: None,
            }),
            Branch::Line(one) if one.press => rows.push(Row {
                key: &one.key,
                depth,
                open: None,
            }),
            Branch::Line(_) => {}
        }
    }
}
