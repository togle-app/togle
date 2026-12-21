//! The pinned egui tree and the UIKit adapter use different AccessKit schemas.

use accesskit_uikit_schema as ios;
use egui::accesskit as egui_kit;

macro_rules! same_enum {
    ($value:expr, $source:ident::$name:ident => $target:ident; $($item:ident),+ $(,)?) => {
        match $value {
            $($source::$name::$item => $target::$name::$item,)+
        }
    };
}

macro_rules! action_pairs {
    ($($item:ident),+ $(,)?) => {
        &[$((egui_kit::Action::$item, ios::Action::$item)),+]
    };
}

const ACTIONS: &[(egui_kit::Action, ios::Action)] = action_pairs![
    Click,
    Focus,
    Blur,
    Collapse,
    Expand,
    CustomAction,
    Decrement,
    Increment,
    HideTooltip,
    ShowTooltip,
    ReplaceSelectedText,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
    ScrollUp,
    ScrollIntoView,
    ScrollToPoint,
    SetScrollOffset,
    SetTextSelection,
    SetSequentialFocusNavigationStartingPoint,
    SetValue,
    ShowContextMenu,
];

pub(super) fn tree_update(update: egui_kit::TreeUpdate) -> ios::TreeUpdate {
    ios::TreeUpdate {
        nodes: update
            .nodes
            .into_iter()
            .map(|(id, node)| (ios::NodeId(id.0), convert_node(&node)))
            .collect(),
        tree: update.tree.map(|tree| ios::TreeInfo {
            root: ios::NodeId(tree.root.0),
            toolkit_name: tree.toolkit_name,
            toolkit_version: tree.toolkit_version,
        }),
        tree_id: ios::TreeId::ROOT,
        focus: ios::NodeId(update.focus.0),
    }
}

macro_rules! egui_roles {
    ($role:expr; $($role_name:ident),+ $(,)?) => {
        match $role {
            $(egui_kit::Role::$role_name => ios::Role::$role_name,)+
            _ => ios::Role::Unknown,
        }
    };
}

fn convert_node(node: &egui_kit::Node) -> ios::Node {
    let role = egui_roles!(node.role();
        TextRun, Label, Image, Link, GenericContainer, CheckBox, RadioButton, TextInput, Button,
        Pane, MultilineTextInput, PasswordInput, ColorWell, ComboBox, ProgressIndicator, RadioGroup,
        Slider, SpinButton, Window, Terminal,
    );
    let mut native = ios::Node::new(role);
    for &(source, target) in ACTIONS {
        if node.supports_action(source) {
            native.add_action(target);
        }
    }

    macro_rules! copy_optional {
        ($($read:ident => $write:ident),+ $(,)?) => {
            $(if let Some(value) = node.$read() { native.$write(value); })+
        };
    }
    copy_optional![
        label => set_label, value => set_value, description => set_description,
        placeholder => set_placeholder, numeric_value => set_numeric_value,
        min_numeric_value => set_min_numeric_value, max_numeric_value => set_max_numeric_value,
        numeric_value_step => set_numeric_value_step, is_selected => set_selected,
        is_expanded => set_expanded,
    ];
    if node.is_disabled() {
        native.set_disabled();
    }
    if node.is_hidden() {
        native.set_hidden();
    }
    if node.is_read_only() {
        native.set_read_only();
    }
    if node.clips_children() {
        native.set_clips_children();
    }
    if let Some(toggled) = node.toggled() {
        native.set_toggled(same_enum!(toggled, egui_kit::Toggled => ios;
            False, True, Mixed));
    }
    if !node.children().is_empty() {
        native.set_children(
            node.children()
                .iter()
                .map(|id| ios::NodeId(id.0))
                .collect::<Vec<_>>(),
        );
    }
    if !node.labelled_by().is_empty() {
        native.set_labelled_by(
            node.labelled_by()
                .iter()
                .map(|id| ios::NodeId(id.0))
                .collect::<Vec<_>>(),
        );
    }
    if let Some(bounds) = node.bounds() {
        native.set_bounds(ios::Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1));
    }
    if let Some(transform) = node.transform() {
        native.set_transform(ios::Affine::new(transform.as_coeffs()));
    }
    if let Some(selection) = node.text_selection() {
        let position = |pos: egui_kit::TextPosition| ios::TextPosition {
            node: ios::NodeId(pos.node.0),
            character_index: pos.character_index,
        };
        native.set_text_selection(ios::TextSelection {
            anchor: position(selection.anchor),
            focus: position(selection.focus),
        });
    }
    if role == ios::Role::TextRun {
        convert_text_run(node, &mut native);
    }
    native
}

fn convert_text_run(node: &egui_kit::Node, native: &mut ios::Node) {
    let character_lengths = node.character_lengths();
    native.set_character_lengths(character_lengths.to_vec());
    // The old schema stored lengths; the UIKit adapter uses character offsets.
    let mut offset = 0usize;
    let word_starts: Vec<_> = node
        .word_lengths()
        .iter()
        .filter_map(|&len| {
            let start = offset;
            offset += usize::from(len);
            (len != 0 && start < character_lengths.len())
                .then_some(start)
                .and_then(|index| u8::try_from(index).ok())
        })
        .collect();
    native.set_word_starts(word_starts);
    if let Some(positions) = node.character_positions() {
        native.set_character_positions(positions.to_vec());
    }
    if let Some(widths) = node.character_widths() {
        native.set_character_widths(widths.to_vec());
    }
    if let Some(direction) = node.text_direction() {
        native.set_text_direction(same_enum!(direction, egui_kit::TextDirection => ios;
            LeftToRight, RightToLeft, TopToBottom, BottomToTop));
    }
}

pub(super) fn action_request(request: ios::ActionRequest) -> Option<egui_kit::ActionRequest> {
    if request.target_tree != ios::TreeId::ROOT {
        return None;
    }
    let action = ACTIONS
        .iter()
        .find_map(|&(source, target)| (target == request.action).then_some(source))?;
    Some(egui_kit::ActionRequest {
        action,
        target: egui_kit::NodeId(request.target_node.0),
        data: request.data.map(action_data),
    })
}

fn action_data(data: ios::ActionData) -> egui_kit::ActionData {
    use egui_kit::ActionData as Target;
    use ios::ActionData as Source;

    let point = |point: ios::Point| egui_kit::Point::new(point.x, point.y);
    match data {
        Source::CustomAction(action) => Target::CustomAction(action),
        Source::Value(value) => Target::Value(value),
        Source::NumericValue(value) => Target::NumericValue(value),
        Source::ScrollUnit(unit) => {
            Target::ScrollUnit(same_enum!(unit, ios::ScrollUnit => egui_kit;
            Item, Page))
        }
        Source::ScrollHint(hint) => {
            Target::ScrollHint(same_enum!(hint, ios::ScrollHint => egui_kit;
            TopLeft, BottomRight, TopEdge, BottomEdge, LeftEdge, RightEdge))
        }
        Source::ScrollToPoint(pos) => Target::ScrollToPoint(point(pos)),
        Source::SetScrollOffset(pos) => Target::SetScrollOffset(point(pos)),
        Source::SetTextSelection(range) => {
            let position = |pos: ios::TextPosition| egui_kit::TextPosition {
                node: egui_kit::NodeId(pos.node.0),
                character_index: pos.character_index,
            };
            Target::SetTextSelection(egui_kit::TextSelection {
                anchor: position(range.anchor),
                focus: position(range.focus),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_focus_node_relationships_and_unicode_word_boundaries() {
        let root = egui_kit::NodeId(1);
        let terminal = egui_kit::NodeId(2);
        let row = egui_kit::NodeId(3);
        let mut root_node = egui_kit::Node::new(egui_kit::Role::Window);
        root_node.set_children(vec![terminal]);
        let mut terminal_node = egui_kit::Node::new(egui_kit::Role::Terminal);
        terminal_node.set_label("Terminal");
        terminal_node.set_read_only();
        terminal_node.set_children(vec![row]);
        terminal_node.add_action(egui_kit::Action::Focus);
        let mut row_node = egui_kit::Node::new(egui_kit::Role::TextRun);
        row_node.set_value("e\u{301} 中");
        row_node.set_character_lengths(vec![1, 2, 1, 3]);
        row_node.set_word_lengths(vec![3, 1]);

        let update = tree_update(egui_kit::TreeUpdate {
            nodes: vec![
                (root, root_node),
                (terminal, terminal_node),
                (row, row_node),
            ],
            tree: Some(egui_kit::Tree::new(root)),
            focus: terminal,
        });
        assert_eq!(update.tree_id, ios::TreeId::ROOT);
        assert_eq!(update.tree.unwrap().root, ios::NodeId(1));
        assert_eq!(update.focus, ios::NodeId(2));
        let converted_terminal = &update.nodes[1].1;
        assert_eq!(converted_terminal.role(), ios::Role::Terminal);
        assert_eq!(converted_terminal.label(), Some("Terminal"));
        assert!(converted_terminal.is_read_only());
        assert!(converted_terminal.supports_action(ios::Action::Focus));
        assert_eq!(converted_terminal.children(), &[ios::NodeId(3)]);
        let converted_row = &update.nodes[2].1;
        assert_eq!(converted_row.value(), Some("e\u{301} 中"));
        assert_eq!(converted_row.character_lengths(), &[1, 2, 1, 3]);
        assert_eq!(converted_row.word_starts(), &[0, 3]);
    }

    #[test]
    fn preserves_text_selection_actions_and_refuses_another_tree() {
        let mut request = ios::ActionRequest {
            action: ios::Action::SetTextSelection,
            target_tree: ios::TreeId::ROOT,
            target_node: ios::NodeId(6),
            data: Some(ios::ActionData::SetTextSelection(ios::TextSelection {
                anchor: ios::TextPosition {
                    node: ios::NodeId(7),
                    character_index: 2,
                },
                focus: ios::TextPosition {
                    node: ios::NodeId(8),
                    character_index: 4,
                },
            })),
        };
        let converted = action_request(request.clone()).unwrap();
        assert_eq!(converted.target, egui_kit::NodeId(6));
        assert_eq!(converted.action, egui_kit::Action::SetTextSelection);
        assert_eq!(
            converted.data,
            Some(egui_kit::ActionData::SetTextSelection(
                egui_kit::TextSelection {
                    anchor: egui_kit::TextPosition {
                        node: egui_kit::NodeId(7),
                        character_index: 2
                    },
                    focus: egui_kit::TextPosition {
                        node: egui_kit::NodeId(8),
                        character_index: 4
                    },
                }
            ))
        );

        request.target_tree = ios::TreeId(ios::Uuid::from_u128(1));
        assert!(action_request(request).is_none());
    }
}
