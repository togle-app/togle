//! The review before a change. It names the computer that runs Geni and the
//! one that carries the change out, and shows everything that will happen.
use super::{Data, Decision, Go, Place, Press, Review};
use crate::{
    theme::palette,
    ui::{
        Density,
        lines::Passage,
        page::{ButtonStyle, Card, Field, Item, Select, Tip, Words, actions, button, heading},
        paragraph, title_without_provider,
    },
};
use egui::{FontId, Frame, Margin, Sense, Ui, pos2, vec2};
use togle_session::{
    geni_work::{Fact, Kept, Wish},
    goals::GoalSession,
};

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
            review,
        }
    }

    pub fn place(&self) -> Option<Place> {
        self.review.place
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

    pub fn show(&mut self, ui: &mut Ui, density: Density, data: &Data<'_>) -> Option<Press> {
        heading(ui, density, &self.review.title, None);
        let computers = self.review.computers(data.name, &self.picks);
        Words::Small.show(ui, density, computers);
        let mut press = None;
        // A comparison starts with the session that stays.
        let mut notes = self.review.notes.as_slice();
        if let Some(keep) = &self.review.keep {
            press = kept(ui, density, keep, data.host);
            if let [first, rest @ ..] = notes {
                Words::Note.show(ui, density, first);
                notes = rest;
            }
        }
        let editable = !self.applying && !self.gone;
        let command = self.command();
        let card = Card::Plain.show(ui, density, |ui| {
            let compared = self.review.keep.is_some();
            if compared {
                Words::Title.show(ui, density, "Stop this turn");
            }
            let press = sessions(
                ui,
                density,
                &self.review,
                &mut self.skip,
                data.host,
                editable,
            );
            if let Some(said) = &self.review.said {
                Words::Body.show(ui, density, said.trim());
            }
            for fact in &self.review.facts {
                line(ui, density, fact);
            }
            if let Some(quote) = &self.review.quote {
                exact(ui, density, quote, command);
            }
            if let Some(caution) = &self.review.caution {
                warn(ui, density, caution);
            }
            ui.add_enabled_ui(editable, |ui| {
                if let Some(words) = &self.review.words {
                    let rows = if words.limit > 200 { 5 } else { 1 };
                    let field = Field::text(&words.label, &words.hint, words.limit, rows);
                    field.show(ui, density, &mut self.words);
                }
                for (pick, picked) in self.review.picks.iter().zip(&mut self.picks) {
                    let options: Vec<_> = pick.options.iter().map(String::as_str).collect();
                    let choices: Vec<_> = options.into_iter().enumerate().collect();
                    let select = Select {
                        label: &pick.label,
                        choices: &choices,
                    };
                    select.show(ui, density, picked);
                }
            });
            for note in notes {
                Words::Note.show(ui, density, note);
            }
            press
        });
        press = press.or(card);
        if let Some(problem) = &self.problem {
            warn(ui, density, problem);
        }
        if self.applying {
            let computer = self.review.computer(&self.picks);
            Words::Note.show(ui, density, format!("Waiting for {computer}…"));
        }
        press.or_else(|| {
            ui.push_id(&self.review.ticket, |ui| self.buttons(ui, density))
                .inner
        })
    }

    /// Exact words of a command need their spaces.
    fn command(&self) -> bool {
        matches!(
            self.review.again,
            Some(Wish::Decide { .. } | Wish::Yolo { .. })
        )
    }

    fn buttons(&self, ui: &mut Ui, density: Density) -> Option<Press> {
        if self.gone {
            let wish = self.review.again.clone()?;
            let again = "Review latest session";
            let pressed = button(ui, density, again, ButtonStyle::Secondary, true).clicked();
            return pressed.then_some(Press::Again(wish));
        }
        let cancel = self.review.cancel.as_deref().unwrap_or("Cancel");
        let confirm = self.confirm();
        let style = if self.review.danger {
            ButtonStyle::Danger
        } else {
            ButtonStyle::Primary
        };
        let (mut back, mut apply) = (false, false);
        match density {
            Density::Desktop => actions(ui, density, |ui| {
                back =
                    button(ui, density, cancel, ButtonStyle::Secondary, !self.applying).clicked();
                apply = button(ui, density, &confirm, style, self.ready()).clicked();
            }),
            Density::Touch => {
                apply = button(ui, density, &confirm, style, self.ready()).clicked();
                back = button(ui, density, cancel, ButtonStyle::Link, !self.applying).clicked();
            }
        }
        if apply {
            Some(Press::Apply(self.decision()))
        } else {
            back.then_some(Press::Back)
        }
    }
}

/// The session that a comparison leaves as it is.
fn kept(ui: &mut Ui, density: Density, keep: &Kept, host: &str) -> Option<Press> {
    Card::Plain.show(ui, density, |ui| {
        Words::Title.show(ui, density, "Keep running");
        let open = row(ui, density, &keep.session, host, None, true, false);
        if let Some(said) = &keep.said {
            Words::Body.show(ui, density, said.trim());
        }
        open.then(|| Press::Go(Go::Session(keep.session.target.clone())))
    })
}

/// The sessions of the change. A press opens one, or leaves it out when
/// there is a choice.
fn sessions(
    ui: &mut Ui,
    density: Density,
    review: &Review,
    skip: &mut [bool],
    host: &str,
    editable: bool,
) -> Option<Press> {
    let mut press = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for (index, (session, skip)) in review.sessions.iter().zip(skip).enumerate() {
            let check = review.choose.then_some(!*skip);
            let enabled = check.is_none() || editable;
            let divided = density == Density::Touch && index > 0;
            let row = |ui: &mut Ui| row(ui, density, session, host, check, enabled, divided);
            if !ui.push_id(index, row).inner {
                continue;
            }
            if review.choose {
                *skip = !*skip;
            } else {
                press = Some(Press::Go(Go::Session(session.target.clone())));
            }
        }
    });
    press
}

/// Returns whether someone pressed it.
fn row(
    ui: &mut Ui,
    density: Density,
    session: &GoalSession,
    host: &str,
    check: Option<bool>,
    enabled: bool,
    divided: bool,
) -> bool {
    let title = title_without_provider(&session.title, Some(session.agent));
    let detail = super::super::goals::runs_on(session, title, host);
    let label = format!("Open session {title}");
    let mut item = Item::new(title, &detail).divided(divided);
    item = match density {
        Density::Desktop => item.state(super::super::goals::color(ui, session.state)),
        Density::Touch => item.agent(session.agent),
    };
    item = match check {
        Some(on) => item.check(on),
        None => item.label(&label),
    };
    item.show(ui, density, enabled).clicked()
}

/// One detail of the change with its name.
pub(super) fn line(ui: &mut Ui, density: Density, fact: &Fact) {
    if density == Density::Touch {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            Words::Small.show(ui, density, &fact.label);
            Words::Body.show(ui, density, &fact.value);
        });
        return;
    }
    let colors = palette(ui.visuals());
    let plain = FontId::proportional;
    let width = ui.available_width();
    let label = Passage::new(ui, &fact.label, plain(12.), colors.muted, 18., width * 0.4);
    let before = (label.width() + 10.).max(84.);
    let value = Passage::new(
        ui,
        &fact.value,
        plain(12.5),
        colors.ink,
        18.,
        width - before,
    );
    let size = vec2(width, label.height().max(value.height()));
    let (place, response) = ui.allocate_exact_size(size, Sense::hover());
    label.show(ui, place.min, response.id.with("label"));
    let at = pos2(place.left() + before, place.top());
    value.show(ui, at, response.id.with("value"));
}

/// Exact words of an agent, such as a command.
pub(super) fn exact(ui: &mut Ui, density: Density, text: &str, command: bool) {
    let colors = palette(ui.visuals());
    let desktop = density == Density::Desktop;
    let (font, line) = match (desktop, command) {
        (true, _) => (FontId::monospace(12.), 18.),
        (false, true) => (FontId::monospace(13.), 20.),
        (false, false) => (FontId::proportional(15.), 22.),
    };
    if !desktop && !command {
        paragraph(ui, text, font, colors.ink, line);
        return;
    }
    Frame::NONE
        .fill(colors.raised)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            paragraph(ui, text, font, colors.ink, line);
        });
}

pub(super) fn warn(ui: &mut Ui, density: Density, text: &str) {
    match density {
        Density::Desktop => {
            Words::Problem.show(ui, density, text);
        }
        Density::Touch => Tip::Warning.show(ui, density, text),
    }
}
