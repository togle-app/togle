//! What the phone's own bars cover of the screen. The desktop has none.
use egui::{Context, Id};

/// In points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub top: f32,
    /// Nothing while the keyboard stands there.
    pub bottom: f32,
    /// The keyboard is open.
    pub typing: bool,
}

impl Edges {
    /// The on-screen keyboard can be dismissed while its field keeps focus.
    pub fn keyboard_open(ctx: &Context) -> bool {
        edges(ctx).typing
    }
}

fn id() -> Id {
    Id::new("phone-edges")
}

/// The app says it before it draws a frame.
pub fn set_edges(ctx: &Context, edges: Edges) {
    ctx.data_mut(|data| data.insert_temp(id(), edges));
}

pub(crate) fn edges(ctx: &Context) -> Edges {
    ctx.data(|data| data.get_temp(id())).unwrap_or_default()
}
