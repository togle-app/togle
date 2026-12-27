//! A page that says the same in most frames keeps its boxes and their places.
//! To make them and to lay them out takes the longest of all.
use super::{El, Laid, Seen, lay};
use crate::theme::on_phone;
use egui::{Id, Rect, Ui, Vec2, ViewportId};

/// One page of one window, which is made again only when it shows something
/// else or has another room. Everything that follows the pointer, the keys and
/// the time still happens in each frame.
///
/// `S` is all that the page is made of. What is missing there stays old on the
/// screen, so it is best to make the page of nothing else.
pub struct Stay<S, A> {
    page: Option<Page<S, A>>,
    #[cfg(test)]
    pub(crate) made: usize,
}

struct Page<S, A> {
    shows: S,
    room: Room,
    laid: Laid<'static, A>,
}

/// What decides about the places of the boxes, apart from the page itself.
/// Where it lies in the window is not in it, because painting adds that.
#[derive(PartialEq)]
struct Room {
    window: ViewportId,
    /// The names of the boxes begin with it.
    around: Id,
    size: Vec2,
    scale: f32,
    phone: bool,
}

impl Room {
    fn of(ui: &Ui, size: Vec2) -> Self {
        let ctx = ui.ctx();
        Self {
            window: ctx.viewport_id(),
            around: ui.id(),
            size,
            scale: ctx.pixels_per_point(),
            phone: on_phone(ctx),
        }
    }
}

impl<S, A> Default for Stay<S, A> {
    fn default() -> Self {
        Self {
            page: None,
            #[cfg(test)]
            made: 0,
        }
    }
}

#[cfg(test)]
impl<S, A> Stay<S, A> {
    /// How often this page had to place the letters of a text.
    pub(crate) fn placed(&self) -> usize {
        self.page.as_ref().map_or(0, |page| page.laid.placed)
    }
}

impl<S: PartialEq, A: Clone> Stay<S, A> {
    /// Shows the page in this place, all of which it fills. `make` says what
    /// the page is when `shows` is not what it was.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        shows: S,
        make: impl FnOnce(&S) -> El<'static, A>,
    ) -> Seen<A> {
        let room = Room::of(ui, rect.size());
        // A frame that fails half way leaves nothing here, so the next one
        // begins with a whole page.
        let known = self
            .page
            .take()
            .filter(|page| page.room == room && page.shows == shows && page.laid.belongs(ui.ctx()));
        let (mut page, stays) = match known {
            Some(page) => (page, true),
            None => {
                #[cfg(test)]
                {
                    self.made += 1;
                }
                let size = (Some(rect.width()), Some(rect.height()));
                let laid = lay(ui, make(&shows), size.0, size.1);
                let stays = laid.stays();
                (Page { shows, room, laid }, stays)
            }
        };
        let again: Option<fn(&A) -> A> = if stays { Some(A::clone) } else { None };
        let seen = page.laid.paint(ui, rect.min, again);
        self.page = stays.then_some(page);
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::super::{block, draw, sign, text};
    use super::*;
    use egui::{Context, RawInput};
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
    };

    /// Whether the page was painted to its end.
    fn frame(ctx: &Context, mut add: impl FnMut(&mut Ui)) -> bool {
        let mut whole = false;
        let _ = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                // The window catches a mistake in the same way and goes on.
                whole = catch_unwind(AssertUnwindSafe(|| add(ui))).is_ok();
            });
        });
        whole
    }

    fn ready() -> Context {
        let ctx = Context::default();
        crate::theme::apply_desktop(&ctx);
        ctx
    }

    thread_local! {
        static BREAKS: Cell<bool> = const { Cell::new(false) };
    }

    #[test]
    fn a_frame_that_fails_leaves_no_part_of_a_page_behind() {
        let ctx = ready();
        let mut stay = Stay::<u8, ()>::default();
        let mut show = |breaks: bool| {
            BREAKS.set(breaks);
            let mut texts = None;
            let whole = frame(&ctx, |ui| {
                let rect = ui.max_rect();
                let seen = stay.show(ui, rect, 1, |_| {
                    let mark = sign(|_| assert!(!BREAKS.get(), "a made-up mistake"));
                    block().kids([text("Above"), mark.square(9.), text("Below").id("below")])
                });
                texts = Some(seen.place("below").is_some());
            });
            (whole, texts, stay.made)
        };
        assert_eq!(show(false), (true, Some(true), 1));
        assert_eq!(show(false), (true, Some(true), 1));
        assert_eq!(show(true), (false, None, 1));
        assert_eq!(show(false), (true, Some(true), 2));
        assert_eq!(show(false), (true, Some(true), 2));
    }

    /// What only knows how to paint itself once would be gone in the second
    /// frame.
    #[test]
    fn a_page_with_a_part_for_one_frame_is_made_in_each_frame() {
        let ctx = ready();
        let mut stay = Stay::<u8, ()>::default();
        let painted = Cell::new(0);
        let painted: &'static Cell<i32> = Box::leak(Box::new(painted));
        for turn in 1..4 {
            frame(&ctx, |ui| {
                let rect = ui.max_rect();
                let mark = |_: &u8| draw(9., 9., move |_, _, _| painted.set(painted.get() + 1));
                stay.show(ui, rect, 1, mark);
            });
            assert_eq!(painted.get(), turn);
        }
        assert_eq!(stay.made, 3);
    }
}
