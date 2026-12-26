//! The frame of the Tasks page. Every tab puts its list, and what is open
//! beside it, into the same place.
use super::{chosen_width, feed::Moves, managing};
use eframe::egui::{Context, Id, Key, Modifiers, Popup, Rect, Response, Ui};
use std::collections::HashSet;
use togle_native_terminal::{
    pages::tasks::{
        self as page, Detail, Jump, List, Page, Request, Room, Search, Tab, TasksAction, Turn,
    },
    ui::{MenuItem, menu, motion, show_menu},
    view,
};

/// What someone looks for in a list. Every tab keeps its own words.
#[derive(Debug, Default)]
pub(crate) struct Find {
    open: bool,
    words: String,
    focus: bool,
}

impl Find {
    /// An open search with these words.
    #[cfg(test)]
    pub fn of(words: &str) -> Self {
        Self {
            open: true,
            words: words.into(),
            focus: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.words
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Opens the search, or closes it and forgets its words.
    pub fn toggle(&mut self) {
        let open = !self.open;
        *self = Self {
            open,
            words: String::new(),
            focus: open,
        };
    }

    /// The field over the list while the search is open. Call it before the
    /// page is drawn, because the field would take the keys.
    fn field(&mut self, ctx: &Context, tab: Tab) -> Option<Search<'_>> {
        let id = Id::new(("search on the page of tasks", tab));
        let focused = ctx.memory(|memory| memory.has_focus(id));
        // Escape takes the keyboard from the field before anyone hears of it.
        let writes = focused || ctx.memory(|memory| memory.had_focus_last_frame(id));
        if writes && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close();
            ctx.request_repaint();
        }
        if !self.open {
            return None;
        }
        if std::mem::take(&mut self.focus) {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        Some(Search {
            id,
            words: &mut self.words,
            focused,
        })
    }
}

/// The controls of this frame that open menus.
#[derive(Default)]
pub(crate) struct Shown {
    filter: Option<Response>,
    more: Option<Response>,
    agent: Option<Response>,
    row: Option<(String, Response)>,
    /// The message whose options someone opened last.
    options: Option<(String, Response)>,
    /// The newest words of the conversation are out of sight.
    pub away: bool,
}

impl Shown {
    /// What the list can be limited to.
    pub fn filter<R>(&self, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        menu(self.filter.as_ref()?, content)
    }

    /// What else someone can do with the open entry.
    pub fn more<R>(&self, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        menu(self.more.as_ref()?, content)
    }

    /// The agents of the open task, when it has several.
    pub fn agents<R>(&self, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        menu(self.agent.as_ref()?, content)
    }

    /// What someone can do with a message of an agent. Returns the press.
    fn options(&self, quotes: &HashSet<String>) -> Option<TasksAction> {
        let (key, response) = self.options.as_ref()?;
        menu(response, |ui| {
            let mut chosen = None;
            if MenuItem::new("Copy").show(ui, true) {
                chosen = Some(TasksAction::Copy(key.clone()));
            }
            if quotes.contains(key) && MenuItem::new("Quote").show(ui, true) {
                chosen = Some(TasksAction::Quote(key.clone()));
            }
            chosen
        })
        .flatten()
    }

    /// The row whose menu someone opened last.
    pub fn row(&self) -> Option<&str> {
        Some(&self.row.as_ref()?.0)
    }

    /// What someone can do with that row.
    pub fn row_menu<R>(&self, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let (_, response) = self.row.as_ref()?;
        show_menu(Popup::context_menu(response), response, content)
    }
}

/// What a box says while its schedule is on the way.
pub(super) const SAVING: &str = "Saving the schedule…";

/// Where someone says what to run and when.
#[derive(Default)]
struct Ask {
    words: String,
    /// Why nothing was scheduled, with the words that it was said about.
    problem: Option<(String, String)>,
    /// The words went out, and the host has yet to answer.
    sent: bool,
}

impl Ask {
    /// The field over the schedules, and whether Enter just sent it. Call it
    /// before the page is drawn, because the field would take Enter for a new
    /// line.
    fn field(&mut self, ctx: &Context) -> (Request<'_>, bool) {
        let id = Id::new("what to run and when");
        let focused = ctx.memory(|memory| memory.has_focus(id));
        let entered = focused
            && !self.sent
            && !self.words.trim().is_empty()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let problem = self
            .problem
            .as_ref()
            .filter(|(words, _)| *words == self.words && !self.sent)
            .map(|(_, problem)| problem.clone());
        let request = Request {
            id,
            words: &mut self.words,
            focused,
            problem,
            waits: self.sent.then_some(SAVING),
        };
        (request, entered)
    }
}

impl Front {
    /// The words over the schedules go out now. Not while the last ones are
    /// on their way.
    pub(super) fn sends(&mut self) -> bool {
        !std::mem::replace(&mut self.ask.sent, true)
    }

    /// What became of the words that someone sent over the schedules. Newer
    /// ones stay in the box.
    pub(super) fn answered(&mut self, words: &str, problem: Option<&str>) {
        let ask = &mut self.ask;
        ask.sent = false;
        match problem {
            Some(problem) => ask.problem = Some((ask.words.clone(), problem.to_owned())),
            None if ask.words.trim() == words => ask.words.clear(),
            None => {}
        }
    }
}

/// What a list keeps from one frame to the next.
#[derive(Default)]
pub(crate) struct Front {
    pub find: Find,
    pub shown: Shown,
    ask: Ask,
    moves: Moves,
}

/// Where the conversation of the open task moves.
#[derive(Default)]
pub(crate) struct Reading {
    jump: Option<Jump>,
    /// The first message when someone asked for the ones before it.
    before: Option<String>,
}

/// The messages of an agent that a reply can quote.
fn quotable(detail: &Detail<'_>) -> HashSet<String> {
    let Detail::Task(task) = detail else {
        return HashSet::new();
    };
    let said = task.turns.iter().filter_map(|turn| match turn {
        Turn::Said(said) if said.quote => Some(said.key.clone()),
        _ => None,
    });
    said.collect()
}

fn copied() -> Id {
    Id::new("a reply was copied")
}

/// Whether someone copied a message since this was asked last.
pub(crate) fn take_copied(ctx: &Context) -> bool {
    ctx.data_mut(|data| data.remove_temp(copied()))
        .unwrap_or_default()
}

/// The first message that shows.
fn first(turns: &[Turn<'_>]) -> Option<String> {
    turns.iter().find_map(|turn| match turn {
        Turn::Said(said) => Some(said.key.clone()),
        _ => None,
    })
}

impl Reading {
    /// Shows the newest words in the next frame.
    pub fn end(&mut self) {
        self.jump = Some(Jump::End);
    }

    /// Where it goes in this frame. A message keeps its place when older ones
    /// come in above it.
    fn next(&mut self, first: Option<&String>) -> Option<Jump> {
        if self.before.is_some() && first != self.before.as_ref() {
            return self.before.take().map(Jump::To);
        }
        self.jump.take()
    }

    /// Draws the page of a task with its conversation.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        canvas: Canvas<'_>,
        mut task: page::Task<'_>,
    ) -> Vec<TasksAction> {
        let first = first(&task.turns);
        task.jump = self.next(first.as_ref());
        task.stick = true;
        task.away = canvas.shown.away;
        let actions = canvas.draw(ui, Detail::Task(Box::new(task)));
        if actions.contains(&TasksAction::Earlier) {
            self.before = first;
        }
        if actions.contains(&TasksAction::Latest) {
            self.end();
        }
        actions
    }
}

/// Everything around the page of one entry, ready to be drawn with it.
pub(crate) struct Canvas<'a> {
    rect: Rect,
    pub room: Room,
    list: List<'a>,
    /// Where there is room for one of them, the entry takes it.
    open: bool,
    order: Id,
    moves: &'a mut Moves,
    shown: &'a mut Shown,
    /// Enter sent what someone wrote over the schedules.
    entered: bool,
}

impl<'a> Canvas<'a> {
    /// `sorted` stays the same while a row can move to a new place. `geni`
    /// says that Geni is open beside the page.
    pub fn new(
        ui: &Ui,
        front: &'a mut Front,
        mut list: List<'a>,
        sorted: Id,
        open: bool,
        geni: bool,
    ) -> Self {
        let Front {
            find,
            moves,
            shown,
            ask,
        } = front;
        let ctx = ui.ctx();
        list.search = find.field(ctx, list.tab);
        list.managing = managing(ctx);
        let mut entered = false;
        if list.tab == Tab::Scheduled {
            let (request, sent) = ask.field(ctx);
            list.request = Some(request);
            entered = sent;
        }
        let rect = ui.max_rect();
        let window = ctx.content_rect().size();
        Self {
            rect,
            room: Room {
                window,
                width: rect.width(),
                narrow: view::narrow(ctx),
                phone: false,
                geni: geni && window.x >= 1080.,
                chosen: chosen_width(ctx),
            },
            order: sorted.with(rect.width().round() as u32),
            list,
            open,
            moves,
            shown,
            entered,
        }
    }

    /// Whether the entry shows, beside the list or in its place.
    pub fn shows_entry(&self) -> bool {
        !self.room.narrow || self.open
    }

    /// Draws the page and returns what someone pressed on it.
    pub fn draw(mut self, ui: &mut Ui, detail: Detail<'_>) -> Vec<TasksAction> {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|input| input.time);
        let rows = self.list.groups.iter_mut();
        let away: Vec<_> = rows
            .flat_map(|group| &mut group.rows)
            .map(|row| {
                row.away = self.moves.away(&row.key, now);
                (row.key.clone(), row.away)
            })
            .collect();
        let task = match &detail {
            Detail::Task(task) => Some(task.key.clone()),
            _ => None,
        };
        let quotes = quotable(&detail);
        let tab = self.list.tab;
        let words = self.list.request.as_ref();
        let words = words.map(|request| request.words.clone());
        let page = Page {
            list: self.list,
            detail,
            open: self.open,
        };
        let page = page::tasks(view::colors(ui), page, self.room);
        let seen = view::show(ui, self.rect, page);

        let shown = self.shown;
        shown.filter = seen.answer("filter").cloned();
        shown.more = seen.answer("more").cloned();
        shown.agent = seen.answer("agent").cloned();
        shown.away = task.is_some_and(|key| page::away(&seen, &key));
        let asked = seen.actions.iter().find_map(|action| match action {
            TasksAction::Options(key) => Some(key.clone()),
            _ => None,
        });
        let key = asked.or_else(|| Some(shown.options.take()?.0));
        shown.options = key.and_then(|key| {
            let response = seen.answer(("options", &key))?.clone();
            Some((key, response))
        });
        let chosen = shown.options(&quotes);
        let asked = seen.actions.iter().find_map(|action| match action {
            TasksAction::RowMenu(key) => Some(key.clone()),
            _ => None,
        });
        let key = asked.or_else(|| Some(shown.row.take()?.0));
        shown.row = key.and_then(|key| {
            let response = seen.answer(("row", &key))?.clone();
            Some((key, response))
        });
        if let Some(top) = seen.place(("top", tab)) {
            let places = away.into_iter().filter_map(|(key, away)| {
                let place = seen.place(("row", &key))?;
                Some((key, place.top() - top.top() - away))
            });
            let still = motion::still(&ctx);
            if self.moves.follow(places, self.order, now, still) {
                ctx.request_discard("a row of the list has another place");
            }
            if self.moves.moving(now) {
                ctx.request_repaint();
            }
        }
        let mut actions = seen.actions;
        actions.extend(chosen);
        if actions
            .iter()
            .any(|one| matches!(one, TasksAction::Copy(_)))
        {
            ctx.data_mut(|data| data.insert_temp(copied(), true));
        }
        if self.entered {
            actions.push(TasksAction::Request(String::new()));
        }
        for action in &mut actions {
            if let TasksAction::Request(sent) = action {
                sent.clone_from(words.as_ref().unwrap_or(&String::new()));
            }
        }
        if actions.iter().any(|one| matches!(one, TasksAction::Row(_))) {
            // What lies over the page makes room for it.
            view::chosen(&ctx);
        }
        if self.open && self.room.narrow && view::goes_back(&ctx) {
            actions.push(TasksAction::Back);
        }
        actions
    }
}
