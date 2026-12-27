//! A saved layout can only arrange shells in a fresh report. It contains no
//! terminal text, tokens, input, leases or commands to start processes.
use super::Terminals;
use crate::terminal_layout::{MAX_PANES, PaneId, Tree};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(in crate::devices) struct PaneLayout {
    tree: Tree,
    current: PaneId,
    zoom: Option<PaneId>,
    numbers: BTreeMap<String, u64>,
}

impl PaneLayout {
    pub(in crate::devices) fn focus_master(&mut self) {
        self.current = PaneId::Primary;
        self.zoom = None;
    }
}

impl Terminals {
    /// Reveal the agent on an explicit task link, keeping every split and
    /// input lease intact. The first frame may still be on its way.
    pub(in crate::devices) fn focus_master(&mut self) {
        if let Some(view) = &mut self.restore {
            view.focus_master();
        }
        self.layout.current = PaneId::Primary;
        self.layout.zoom = None;
    }

    /// The terminal in front, also when its layout still has to come back.
    pub(super) fn front(&self) -> PaneId {
        let view = self.restore.as_ref();
        view.map_or(self.layout.current, |view| view.current)
    }

    pub(in crate::devices) fn layout_view(&self) -> Option<PaneLayout> {
        if let Some(view) = &self.restore {
            return Some(view.clone());
        }
        let numbers: BTreeMap<_, _> = self
            .panes
            .iter()
            .filter_map(|(key, pane)| Some((key.clone()?, pane.number?)))
            .collect();
        (!numbers.is_empty()).then(|| PaneLayout {
            tree: self.layout.tree.clone(),
            current: self.layout.current,
            zoom: self.layout.zoom,
            numbers,
        })
    }

    pub(in crate::devices) fn restore_layout(&mut self, view: Option<PaneLayout>) {
        self.restore = view;
    }

    pub(super) fn restore_shells(&mut self) {
        let Some(view) = self.restore.take() else {
            return;
        };
        if !view
            .numbers
            .keys()
            .any(|key| self.panes.contains_key(&Some(key.clone())))
        {
            return;
        }
        let mut seen = BTreeSet::new();
        if view.numbers.len() >= MAX_PANES
            || !view
                .numbers
                .values()
                .all(|id| (1..=u64::from(u32::MAX)).contains(id) && seen.insert(*id))
        {
            return;
        }
        // Reserve missing numbers too. A new shell must never inherit the
        // saved selection or zoom of a closed shell.
        self.layout.next = seen.last().copied().unwrap_or_default();
        for (key, number) in view.numbers {
            if let Some(pane) = self.panes.get_mut(&Some(key)) {
                pane.number = Some(number);
            }
        }
        self.layout.tree = view.tree;
        self.layout.current = view.current;
        self.layout.zoom = view.zoom;
    }
}

#[cfg(test)]
mod tests {
    use super::super::Pane;
    use super::*;
    use crate::terminal_layout::Axis;

    fn group(keys: &[&str]) -> Terminals {
        let mut group = Terminals::default();
        group.panes.insert(
            None,
            Pane {
                token: Some("secret".into()),
                ..Default::default()
            },
        );
        for key in keys {
            group.panes.insert(Some((*key).into()), Pane::default());
        }
        group
    }

    #[test]
    fn opening_an_agent_reveals_the_primary_without_removing_a_split() {
        let mut group = group(&["shell"]);
        group.arrange(None);
        group.layout.current = PaneId::Shell(1);
        group.layout.zoom = Some(PaneId::Shell(1));
        group.restore_layout(group.layout_view());
        group.focus_master();
        group.arrange(None);
        assert_eq!(group.layout.current, PaneId::Primary);
        assert_eq!(group.layout.zoom, None);
        assert_eq!(group.panes.len(), 2);
        assert!(!group.input_pending());
    }

    #[test]
    fn restores_dividers_and_zoom_only_on_the_same_shell() {
        let mut original = group(&["left", "right"]);
        original.arrange(None);
        original.layout.tree = Tree::default();
        original.layout.tree.split(PaneId::Primary, 1, Axis::Rows);
        original
            .layout
            .tree
            .split(PaneId::Shell(1), 2, Axis::Columns);
        original.layout.current = PaneId::Shell(1);
        original.layout.zoom = Some(PaneId::Shell(1));
        let encoded = serde_json::to_string(&original.layout_view()).unwrap();
        assert!(!encoded.contains("secret"));
        let mut reopened = group(&["right", "left"]);
        reopened.restore_layout(serde_json::from_str(&encoded).unwrap());
        reopened.arrange(None);
        assert_eq!(reopened.layout.tree, original.layout.tree);
        assert_eq!(reopened.layout.current, PaneId::Shell(1));
        assert_eq!(reopened.layout.zoom, Some(PaneId::Shell(1)));
        let mut changed = group(&["earlier", "right"]);
        changed.restore_layout(original.layout_view());
        changed.arrange(None);
        assert_eq!(changed.layout.current, PaneId::Primary);
        assert_eq!(changed.layout.zoom, None);
        assert_eq!(changed.panes[&Some("right".into())].number, Some(2));
        assert_eq!(changed.panes[&Some("earlier".into())].number, Some(3));
        assert!(!changed.input_pending());
    }
}
