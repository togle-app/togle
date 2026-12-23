//! How the cursor looks that a program chose.
use super::{Terminal, read};
use anyhow::Result;
use std::ffi::c_int;
use togle_session::CursorShape;

const STATE_SHAPE: c_int = 10;
const BAR: c_int = 0;
const UNDERLINE: c_int = 2;

impl Terminal {
    /// As it was when the frame was last read.
    pub(super) fn cursor_shape(&self) -> Result<CursorShape> {
        let get = self.api.ghostty_render_state_get;
        let shape = unsafe { read::<c_int>(get, self.state.0, STATE_SHAPE, None)? };
        Ok(match shape {
            BAR => CursorShape::Bar,
            UNDERLINE => CursorShape::Underline,
            _ => CursorShape::Block,
        })
    }
}
