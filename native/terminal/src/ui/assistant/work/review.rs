//! The review before a change. It names the computer that runs Geni and the
//! one that carries the change out, and shows everything that will happen.
use super::{
    Data, Decision, Go, Place, Press, Review,
    pages::{exact, heading, note, put, session_line, warning},
};
use crate::{
    pages::settings::{Block, Button, End, Field, Line, Part, Pick, Row, forget},
    ui::{asked::quiet, assistant::goals, title_without_provider},
    view::{self, *},
};
use egui::Ui;
use togle_session::geni_work::{Fact, Kept, Wish};

pub(super) struct Form {
    review: Review,
    words: String,
    picks: Vec<usize>,
    /// Sessions that someone left out.
    skip: Vec<bool>,
    /// The change is on its way.
    applying: bool,
    problem: Option<String>,
    /// The host does not know this review any more.
    gone: bool,
    /// A page asked for it, so no answer offers it.
    own: bool,
    /// Nobody has seen it yet.
    fresh: bool,
}

impl Form {
    pub fn new(review: Review, own: bool) -> Self {
        let words = review.words.as_ref();
        Self {
            words: words.map_or_else(String::new, |words| words.value.clone()),
            picks: review.picks.iter().map(|pick| pick.picked).collect(),
            skip: vec![false; review.sessions.len()],
            applying: false,
            problem: None,
            gone: false,
            own,
            fresh: true,
            review,
        }
    }

    pub fn place(&self) -> Option<Place> {
        self.review.place
    }

    /// Its ticket while the change is on its way.
    pub fn applying(&self) -> Option<&str> {
        self.applying.then_some(self.review.ticket.as_str())
    }

    /// A reply can change this window only to the theme shown in the review.
    pub fn approved(&self, setting: &super::Setting) -> bool {
        self.applying
            && setting.field == "theme"
            && matches!(setting.value.as_str(), "light" | "dark" | "system")
            && matches!(self.review.facts.as_slice(), [fact]
                if fact.label == "Theme" && fact.value.eq_ignore_ascii_case(&setting.value))
    }

    /// Someone changed it and would lose that.
    pub fn dirty(&self) -> bool {
        let words = self.review.words.as_ref();
        !self.gone
            && (words.is_some_and(|words| words.value.trim() != self.words.trim())
                || self.skip.contains(&true)
                || self.picks
                    != self
                        .review
                        .picks
                        .iter()
                        .map(|p| p.picked)
                        .collect::<Vec<_>>())
    }

    /// The ticket of a review that nobody can open again.
    pub fn leftover(&self) -> Option<String> {
        (self.own && !self.gone).then(|| self.review.ticket.clone())
    }

    pub fn apply(&mut self, decision: &Decision) -> Option<String> {
        if !self.ready() || *decision != self.decision() {
            return None;
        }
        self.applying = true;
        self.problem = None;
        Some(self.review.ticket.clone())
    }

    pub fn refuse(&mut self, problem: String, kept: bool) {
        self.applying = false;
        self.gone = !kept;
        self.problem = Some(problem);
    }

    fn chosen(&self) -> usize {
        self.skip.iter().filter(|skip| !**skip).count()
    }

    fn ready(&self) -> bool {
        let words = self.review.words.as_ref().is_none_or(|words| {
            let text = self.words.trim();
            !text.is_empty() && text.chars().count() <= words.limit
        });
        words
            && !self.applying
            && !self.gone
            && (!self.review.choose || self.chosen() > 0)
            && super::valid_ticket(&self.review.ticket)
            && !self.review.confirm.trim().is_empty()
            && self
                .review
                .picks
                .iter()
                .zip(&self.picks)
                .all(|(pick, index)| *index < pick.options.len())
    }

    fn decision(&self) -> Decision {
        let skip = self.skip.iter().enumerate();
        Decision {
            words: self
                .review
                .words
                .is_some()
                .then(|| self.words.trim().to_owned()),
            picks: self.picks.clone(),
            skip: skip
                .filter_map(|(index, skip)| skip.then_some(index))
                .collect(),
        }
    }

    /// The button counts the sessions that are left.
    fn confirm(&self) -> String {
        if !self.review.choose {
            return self.review.confirm.clone();
        }
        let count = self.chosen();
        let noun = if count == 1 { "session" } else { "sessions" };
        format!("Send to {count} {noun}")
    }

    pub fn choose(&mut self, pick: usize, option: usize) {
        let options = self.review.picks.get(pick).map(|pick| pick.options.len());
        if self.editable()
            && options.is_some_and(|count| option < count)
            && let Some(picked) = self.picks.get_mut(pick)
        {
            *picked = option;
        }
    }

    /// Leaves a session out, or takes it in again.
    pub fn skip(&mut self, at: usize) {
        if self.editable()
            && self.review.choose
            && let Some(skip) = self.skip.get_mut(at)
        {
            *skip = !*skip;
        }
    }

    fn editable(&self) -> bool {
        !self.applying && !self.gone
    }

    pub fn show(&mut self, ui: &mut Ui, data: &Data<'_>) -> Option<Press> {
        if std::mem::take(&mut self.fresh)
            && let Some(words) = &self.review.words
        {
            // Nobody can undo back to the words of another review.
            forget(ui.ctx(), &words.label);
        }
        let computers = self.review.computers(data.name, &self.picks);
        let mut about = vec![heading(ui, &self.review.title), note(computers)];
        // A comparison starts with the session that stays.
        let mut notes = self.review.notes.as_slice();
        if let Some(keep) = &self.review.keep {
            about.push(kept(ui, keep, data.host));
            if let [first, rest @ ..] = notes {
                about.push(note(first));
                notes = rest;
            }
        }
        let pressed = put(ui, "about", about);

        let (editable, command) = (self.editable(), self.command());
        let review = &self.review;
        let mut lines: Vec<Line<'_, Press>> = Vec::new();
        if review.keep.is_some() {
            lines.push(Line::Strong("Stop this turn".into()));
        }
        for (at, (session, skip)) in review.sessions.iter().zip(&self.skip).enumerate() {
            let title = title_without_provider(&session.title, Some(session.agent));
            let runner = goals::runs_on(session, title, data.host);
            lines.push(if review.choose {
                let skips = editable.then_some(Press::Skip(at));
                Row::new(title).note(runner).switch(!*skip, skips).into()
            } else {
                let open = Press::Go(Go::Session(session.target.clone()));
                session_line(ui, session, &runner, open)
            });
        }
        if let Some(said) = &review.said {
            lines.push(Line::Text(said.trim().to_owned()));
        }
        lines.extend(review.facts.iter().map(|fact| line(ui, fact)));
        if let Some(quote) = &review.quote {
            lines.push(exact(ui, quote, command));
        }
        if let Some(caution) = &review.caution {
            lines.push(Line::Warning(caution.clone()));
        }
        if let Some(words) = &review.words {
            let field = Field::new(&words.label, &mut self.words)
                .hint(&words.hint)
                .limit(words.limit)
                .enabled(editable);
            let long = words.limit > 200;
            let field = if long { field.lines() } else { field };
            lines.push(field.into());
        }
        for (at, (pick, picked)) in review.picks.iter().zip(&self.picks).enumerate() {
            let options = pick.options.iter().enumerate().map(|(option, words)| {
                let choose = Press::Choose { pick: at, option };
                (words.clone(), choose)
            });
            let list = Pick::new(&pick.label, Some(*picked), options.collect());
            let row = Row::new(&pick.label).end(End::Pick(list.enabled(editable)));
            lines.push(row.into());
        }
        lines.extend(notes.iter().map(|note| Line::Small(note.clone())));
        let change = (!lines.is_empty()).then(|| Part::Line(Line::Review(lines)));
        let changed = put(ui, "change", change.into_iter().collect());
        let pressed = pressed.or(changed);

        let mut after = Vec::new();
        after.extend(self.problem.as_ref().map(warning));
        if self.applying {
            let computer = self.review.computer(&self.picks);
            after.push(note(format!("Waiting for {computer}…")));
        }
        put(ui, "after", after);
        let buttons = self.buttons();
        // A press that began on another review means nothing here.
        let decided = put(ui, ("actions", &self.review.ticket), buttons);
        pressed.or(decided)
    }

    /// Exact words of a command need their spaces.
    fn command(&self) -> bool {
        matches!(
            self.review.again,
            Some(Wish::Decide { .. } | Wish::Yolo { .. })
        )
    }

    fn buttons(&self) -> Vec<Part<'static, Press>> {
        let buttons: Vec<Button<Press>> = if self.gone {
            let again = self.review.again.clone().map(Press::Again);
            let again =
                again.map(|again| Button::new(Look::Outline, "Review latest session", again));
            again.into_iter().collect()
        } else if self.review.open {
            self.partly()
        } else {
            let cancel = self.review.cancel.as_deref().unwrap_or("Cancel");
            let look = if self.review.danger {
                Look::Danger
            } else {
                Look::Primary
            };
            let apply = Press::Apply(self.decision());
            vec![
                Button::new(Look::Plain, cancel, Press::Back).when(!self.applying),
                Button::new(look, self.confirm(), apply).when(self.ready()),
            ]
        };
        if buttons.is_empty() {
            return Vec::new();
        }
        vec![Part::Actions(buttons)]
    }

    /// The buttons of a review that cannot show everything: what a person can
    /// do without the session, and the session itself.
    fn partly(&self) -> Vec<Button<Press>> {
        let mut buttons = Vec::new();
        let confirm = self.review.confirm.trim();
        if !confirm.is_empty() {
            let apply = Press::Apply(self.decision());
            buttons.push(Button::new(Look::Outline, confirm, apply).when(self.ready()));
        }
        if let Some(row) = self.review.sessions.first() {
            let open = Press::Go(Go::Session(row.target.clone()));
            buttons.push(Button::new(Look::Primary, "Open session", open).when(!self.applying));
        }
        buttons
    }
}

/// The session that a comparison leaves as it is.
fn kept(ui: &Ui, keep: &Kept, host: &str) -> Part<'static, Press> {
    let session = &keep.session;
    let title = title_without_provider(&session.title, Some(session.agent));
    let runner = goals::runs_on(session, title, host);
    let open = Press::Go(Go::Session(session.target.clone()));
    let said = keep.said.as_ref();
    let said = said.map(|said| Line::Text(said.trim().to_owned()));
    Block::new("Keep running")
        .line(session_line(ui, session, &runner, open))
        .lines(said)
        .into()
}

/// One detail of the change below its name.
fn line<'a>(ui: &Ui, fact: &Fact) -> Line<'a, Press> {
    let p = view::colors(ui);
    let value = text(&fact.value).px(13.5).line(1.5).ink(p.ink);
    Line::Own(block().kids([quiet(p, &fact.label).mb(4.), value.selectable()]))
}
