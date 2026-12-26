//! What a page and the window around it tell each other: how a page lies under
//! another one, that someone chose an entry of its list, and that someone wants
//! to go back to that list.
use egui::{Context, Id};

/// How the pages that follow in this frame lie in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lies {
    #[default]
    Alone,
    /// Another page lies over it and leaves this much in view, from the left
    /// edge. The page keeps its whole room, so nothing in it moves.
    Under(f32),
    Over,
}

pub fn lies(ctx: &Context, how: Lies) {
    ctx.data_mut(|data| data.insert_temp(Id::new("page-lies"), how));
}

pub(super) fn how_it_lies(ctx: &Context) -> Lies {
    let how = ctx.data(|data| data.get_temp(Id::new("page-lies")));
    how.unwrap_or_default()
}

/// Another page lies over the one that is drawn now. A terminal does not show
/// then, because its agent can be in the page above.
pub fn covered(ctx: &Context) -> bool {
    matches!(how_it_lies(ctx), Lies::Under(_))
}

/// A page calls this when someone chooses an entry of its list, also when that
/// entry was open before. What lies over the page closes then.
pub fn chosen(ctx: &Context) {
    tell(ctx, "page-entry-chosen");
}

/// The window asks for this after it has drawn the page.
pub fn take_chosen(ctx: &Context) -> bool {
    told(ctx, "page-entry-chosen")
}

/// Someone wants to leave the open entry. The window tells the page in view in
/// the next frame, because it draws a page before it knows what a key means.
pub fn go_back(ctx: &Context) {
    tell(ctx, "page-goes-back");
    ctx.request_repaint();
}

/// A page that shows an entry in the place of its list goes back to the list
/// when this holds.
pub fn goes_back(ctx: &Context) -> bool {
    told(ctx, "page-goes-back")
}

/// Notes something for this pass and the next one.
fn tell(ctx: &Context, what: &str) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(Id::new(what), now));
}

fn told(ctx: &Context, what: &str) -> bool {
    let now = ctx.cumulative_pass_nr();
    let when = ctx.data_mut(|data| data.remove_temp::<u64>(Id::new(what)));
    when.is_some_and(|when| when + 1 >= now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_between_page_and_window_counts_once_and_not_later() {
        let ctx = Context::default();
        let pass = |add: &mut dyn FnMut(&Context)| {
            let _ = ctx.run(Default::default(), |ctx| add(ctx));
        };
        pass(&mut |ctx| {
            chosen(ctx);
            assert!(take_chosen(ctx));
            assert!(!take_chosen(ctx));
            go_back(ctx);
        });
        pass(&mut |ctx| {
            assert!(goes_back(ctx));
            assert!(!goes_back(ctx));
            go_back(ctx);
        });
        // This page has no list to go back to.
        pass(&mut |_| {});
        pass(&mut |ctx| assert!(!goes_back(ctx)));
    }
}
