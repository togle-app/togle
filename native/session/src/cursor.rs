//! How the cursor of a program looks.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    Bar,
    Underline,
    /// The usual one. Also for a host that says nothing, or something newer.
    #[default]
    #[serde(other)]
    Block,
}

impl CursorShape {
    pub fn is_block(&self) -> bool {
        *self == Self::Block
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScreenView;

    #[test]
    fn a_screen_says_only_what_differs_from_a_block() {
        for cursor in [CursorShape::Bar, CursorShape::Underline, CursorShape::Block] {
            let view = ScreenView {
                cursor,
                ..Default::default()
            };
            let sent = serde_json::to_string(&view).unwrap();
            assert_eq!(sent.contains("cursor"), !cursor.is_block(), "{sent}");
            let view: ScreenView = serde_json::from_str(&sent).unwrap();
            assert_eq!(view.cursor, cursor);
        }
        let newer: ScreenView = serde_json::from_str(r#"{"cursor":"newer"}"#).unwrap();
        assert!(newer.cursor.is_block());
    }
}
