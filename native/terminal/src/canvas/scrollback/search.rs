//! The search in a terminal on a phone. It begins at the last line and goes
//! up, and the page loads the lines that are still on the host.
use super::{
    Scrollback,
    page::{Place, Spot, Step},
};
use crate::{
    Frame,
    pages::find::{FindLine, FindPress, FindState, find_line},
    theme::palette,
    view,
};
use egui::{Key, Modifiers, Ui};

/// Someone types several letters. Look further only once they rest.
const TYPES: f64 = 0.4;

#[derive(Default)]
pub(super) struct Search {
    words: String,
    here: Option<Place>,
    seek: Option<Seek>,
    nothing: bool,
    enters: bool,
    typing: bool,
    /// When someone changed the words last.
    changed: f64,
    /// Where the page was when someone began.
    home: Option<Spot>,
}

#[derive(Default)]
struct Seek {
    later: bool,
    /// The line to go on with.
    next: Option<u64>,
}

impl Scrollback {
    /// Opens the search, or closes it.
    pub fn look_for_words(&mut self) {
        self.search = match self.search.take() {
            Some(_) => None,
            None => Some(Search {
                enters: true,
                home: self.page.stand(),
                ..Search::default()
            }),
        };
    }

    /// The line where someone types the words, in the width of the page.
    pub fn search_line(&mut self, ui: &mut Ui) {
        let Some(search) = &mut self.search else {
            return;
        };
        let id = ui.id().with("terminal-find");
        let ctx = ui.ctx().clone();
        let mut press = None;
        if std::mem::take(&mut search.typing) || ctx.memory(|memory| memory.has_focus(id)) {
            press = ctx.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::Escape) {
                    Some(FindPress::Close)
                } else if input.consume_key(Modifiers::NONE, Key::Enter) {
                    Some(FindPress::Earlier)
                } else {
                    None
                }
            });
        }
        let before = search.words.clone();
        let line = FindLine {
            id,
            words: &mut search.words,
            state: match &search.seek {
                Some(_) => FindState::Searches,
                None if search.nothing => FindState::Nothing,
                None => FindState::Rests,
            },
            touch: true,
        };
        let seen = view::show_flow(ui, find_line(palette(ui.visuals()), line));
        press = press.or(seen.actions.first().copied());
        if std::mem::take(&mut search.enters) {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        search.typing = ctx.memory(|memory| memory.has_focus(id));
        let some = !search.words.trim().is_empty();
        if search.words != before {
            search.changed = ctx.input(|input| input.time);
            search.here = None;
            search.nothing = false;
            search.seek = some.then(Seek::default);
        }
        match press {
            Some(FindPress::Close) => {
                ctx.memory_mut(|memory| memory.surrender_focus(id));
                self.search = None;
                ctx.request_repaint();
            }
            Some(press) if some => {
                search.nothing = false;
                search.changed = f64::NEG_INFINITY;
                search.seek = Some(Seek {
                    later: press == FindPress::Later,
                    next: None,
                });
                ctx.request_repaint();
            }
            _ => {}
        }
    }

    /// Goes on with the search, before the page is drawn.
    pub(super) fn seek(&mut self, ui: &Ui) {
        let still = self.is_still();
        let Some(search) = &mut self.search else {
            return;
        };
        let Some(seek) = &mut search.seek else {
            return;
        };
        if !still {
            // A finger moves the page. Whoever reads decides where it stands.
            search.seek = None;
            return;
        }
        let wait = search.changed + TYPES - ui.input(|input| input.time);
        if wait > 0. {
            ui.ctx().request_repaint_after_secs(wait as f32);
            return;
        }
        let step = self
            .page
            .seek(&search.words, search.here, seek.later, &mut seek.next);
        match step {
            None => {}
            // The answer of the host brings the next frame.
            Some(Step::Loads) => return,
            Some(Step::Found(place)) => {
                search.here = Some(place);
                search.seek = None;
            }
            Some(Step::Nothing) => {
                search.seek = None;
                match search.here {
                    Some(place) => self.page.reveal(place),
                    None => {
                        search.nothing = true;
                        self.page.go_to(search.home);
                    }
                }
            }
        }
        ui.ctx().request_repaint();
    }

    /// The rows in view with their marks, while someone looks for words.
    pub(super) fn marked(&self) -> Option<Frame> {
        let search = self.search.as_ref()?;
        self.page.marked(&search.words, search.here)
    }
}
