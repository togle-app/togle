//! A Geni session opened over a page. Its chat stands in the place of Ask
//! Geni, beside the page. Its terminal, a small window and a page with a
//! terminal of its own get it over the work area. The page keeps its list, its
//! drafts and its place either way.
use super::{Launcher, Page, computers::Place};
use crate::tasks::TaskTarget;
use eframe::egui::{Context, Frame, Id, SidePanel};
use togle_native_terminal::view::{self, Lies};

pub(super) struct Over {
    place: Place,
    /// The page below. The session closes when the window goes to another one.
    page: Page,
    /// Geni lay over the page and comes back afterwards.
    geni: bool,
    /// What had the keyboard.
    focus: Option<Id>,
    /// It stood in the place of Ask Geni in the last frame.
    docked: bool,
}

impl Launcher {
    /// The Geni session over the work area.
    pub(super) fn over(&self) -> Option<&Place> {
        self.around.over.as_ref().map(|over| &over.place)
    }

    /// The width of the session in the place of Ask Geni.
    pub(super) fn docked(&self, ctx: &Context) -> Option<f32> {
        let over = self.around.over.as_ref()?;
        if self.geni.open || over.page.has_terminal() || !self.reads_chat(&over.place) {
            return None;
        }
        self.geni.beside_width(ctx)
    }

    /// Opens a Geni session over the page in view.
    pub(super) fn lay_over(&mut self, ctx: &Context, place: Place) {
        self.jump = None;
        if self.page == Page::AiConnection {
            self.page = self.behind;
        }
        // It takes the room of Ask Geni, which comes back when it closes.
        let takes = !self.in_view().has_terminal() && self.geni.beside_width(ctx).is_some();
        let covers = self.geni.open && (takes || self.geni.dock_width(ctx) <= 0.);
        if !covers && self.over().is_none() && self.leads_here().as_ref() == Some(&place) {
            return;
        }
        if covers {
            self.geni.close();
        }
        self.cover(ctx, place, covers);
    }

    /// Runs `enter`, which brings a terminal to the front for the Geni session.
    /// The session stays over the page. With `lay` it is laid over even when
    /// Sessions showed it itself, because another terminal takes its place.
    pub(super) fn keeping_over(
        &mut self,
        ctx: &Context,
        place: Place,
        lay: bool,
        enter: impl FnOnce(&mut Self, &Context),
    ) {
        // A chosen terminal closes what lies over the page.
        let before = self.around.over.take();
        enter(self, ctx);
        self.around.over = before.or_else(|| {
            lay.then(|| Over {
                place,
                page: self.in_view(),
                geni: false,
                focus: None,
                docked: false,
            })
        });
    }

    fn cover(&mut self, ctx: &Context, place: Place, covers: bool) {
        let before = self.around.over.take();
        let focused = ctx.memory(|memory| memory.focused());
        if let Some(focused) = focused {
            ctx.memory_mut(|memory| memory.surrender_focus(focused));
        }
        self.around.over = Some(Over {
            place,
            page: self.in_view(),
            geni: covers || before.as_ref().is_some_and(|before| before.geni),
            focus: before.map_or(focused, |before| before.focus),
            docked: false,
        });
        ctx.request_repaint();
    }

    /// Closes the Geni session. What it covered is there again as it was.
    pub(super) fn close_over(&mut self, ctx: &Context) {
        let Some(over) = self.around.over.take() else {
            return;
        };
        self.give_back();
        if over.geni {
            self.geni.open = true;
        } else if let Some(before) = over.focus
            && ctx.memory(|memory| memory.focused().is_none())
        {
            ctx.memory_mut(|memory| memory.request_focus(before));
        }
        ctx.request_repaint();
    }

    /// Sessions shows the terminal again that it had before. The Geni session
    /// can have brought its own.
    pub(super) fn give_back(&mut self) {
        if self.in_view().has_terminal() {
            let page = self.page;
            self.show_agents();
            self.page = page;
        }
    }

    /// Goes to a task. When its page lies below the Geni session, the session
    /// just closes, so nothing on the page moves.
    pub(super) fn go_to_task(&mut self, ctx: &Context, target: TaskTarget) {
        let below = self.over().is_some() && self.page == Page::Tasks;
        if below && self.tasks.shows(&target) {
            self.close_over(ctx);
            return;
        }
        self.turn_to(ctx, Page::Tasks);
        self.tasks.open_target(target);
    }

    /// The Geni session that Sessions itself shows, as someone left it.
    pub(super) fn leads_here(&self) -> Option<Place> {
        if !self.in_view().has_terminal() {
            return None;
        }
        let mut leads = self.leads().into_iter().map(|lead| lead.place);
        leads.find(|place| match place {
            Place::Local(id) => !self.paired.in_use() && self.desk.shown() == Some(*id),
            Place::Paired { device, key } => self.paired.matches_selection(device, key),
        })
    }

    /// Going to a page closes the session over the one before, and nothing
    /// comes back then.
    pub(super) fn leave_over(&mut self) {
        self.around.over = None;
    }

    pub(super) fn follow_over(&mut self) {
        let page = self.in_view();
        if self
            .around
            .over
            .as_ref()
            .is_some_and(|over| over.page != page)
        {
            self.leave_over();
        }
    }

    /// Shows the page in view and the Geni session over it. The list of the
    /// page stays beside the session.
    pub(super) fn show_layers(&mut self, ctx: &Context) {
        self.follow_over();
        // Someone who opens Ask Geni puts it where the session stood.
        let stood = self.around.over.as_ref().is_some_and(|over| over.docked);
        if stood && self.geni.open {
            self.leave_over();
        }
        let Some(place) = self.over().cloned() else {
            self.show_page(ctx);
            view::take_chosen(ctx);
            return;
        };
        let dock = self.docked(ctx);
        if let Some(over) = &mut self.around.over {
            over.docked = dock.is_some();
        }
        if let Some(width) = dock {
            self.leading.dock = Some(width);
            self.show_lead(ctx, &place, None);
            self.leading.dock = None;
            // The page beside it stays in use.
            self.show_page(ctx);
            view::take_chosen(ctx);
            return;
        }
        let list = self.list_beside(ctx);
        view::lies(ctx, Lies::Under(list));
        self.show_page(ctx);
        if list > 0. {
            SidePanel::left("beside-geni-session")
                .exact_width(list)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::NONE)
                .show(ctx, |_| {});
        }
        view::lies(ctx, Lies::Over);
        let page = self.in_view();
        let back = if view::narrow(ctx) && page.has_list() {
            "Back to list".to_owned()
        } else {
            format!("Back to {}", page.place().name())
        };
        self.show_lead(ctx, &place, Some(&back));
        view::lies(ctx, Lies::Alone);
        if view::take_chosen(ctx) {
            self.leave_over();
            ctx.request_repaint();
        }
    }

    /// How much of the page in view is a list that stays beside the session.
    fn list_beside(&self, ctx: &Context) -> f32 {
        let listed = match self.in_view() {
            Page::Tasks | Page::Inbox => true,
            Page::Meetings => self.preparation.lists(),
            // The list of all sessions has a panel of its own.
            _ => false,
        };
        if listed && !view::narrow(ctx) {
            self.sides(ctx).list
        } else {
            0.
        }
    }
}
