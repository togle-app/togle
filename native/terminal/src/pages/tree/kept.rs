//! The tree in the sidebar from one frame to the next. It is long, and most
//! frames come from the terminal beside it or from a sign that moves.
use super::{Tree, TreeAction, sidebar};
use crate::{
    theme::Palette,
    view::{Seen, Stay},
};
use egui::{Rect, Ui};
use std::rc::Rc;

/// The tree in the sidebar of one window.
#[derive(Default)]
pub struct Kept(Stay<Shows, TreeAction>);

/// All that the page is made of.
struct Shows {
    colors: &'static Palette,
    tree: Rc<Tree>,
}

impl PartialEq for Shows {
    fn eq(&self, other: &Self) -> bool {
        // Nobody can change a tree that two have, so it needs no look inside.
        let same = Rc::ptr_eq(&self.tree, &other.tree) || self.tree == other.tree;
        same && self.colors == other.colors
    }
}

impl Kept {
    /// The same as to show [`sidebar`] in this place.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        colors: &'static Palette,
        tree: &Rc<Tree>,
    ) -> Seen<TreeAction> {
        let tree = tree.clone();
        let shows = Shows { colors, tree };
        self.0
            .show(ui, rect, shows, |now| sidebar(now.colors, &now.tree))
    }
}

#[cfg(test)]
mod tests;
