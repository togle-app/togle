//! Controls below the particular answer that offered them. They are not
//! reconstructed from saved text or from another computer's chat history.
use super::{Density, Place, Review, Show, Work};
use crate::ui::{
    assistant::{goals, turn_gap, working},
    page::{Compact, Face, SmallStyle, Words, actions, small_button},
    title_without_provider,
};
use egui::Ui;
use std::time::{Duration, Instant};
use togle_session::geni_work::{Outcome, Progress};

/// A tap is either navigation, a draft or a review. None sends a request
/// to an agent or changes anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Show(Show),
    Review(Box<Review>),
    Draft(String),
}

pub(crate) struct Below {
    at: Instant,
    outcome: Outcome,
}

impl Below {
    pub(crate) fn new(outcome: Outcome) -> Option<Box<Self>> {
        (!outcome.is_empty()).then(|| {
            Box::new(Self {
                at: Instant::now(),
                outcome,
            })
        })
    }

    pub(crate) fn settle(&mut self, tickets: &[String]) {
        self.outcome
            .reviews
            .retain(|review| !tickets.contains(&review.ticket));
    }

    pub(crate) fn show(
        &self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        active: bool,
        last: bool,
    ) -> Option<Pick> {
        let outcome = &self.outcome;
        let mut pick = None;
        if !outcome.missing.is_empty() {
            Words::Note.show(
                ui,
                density,
                format!("No reply from {}", outcome.missing.join(", ")),
            );
        }
        if !outcome.sources.is_empty() {
            actions(ui, density, |ui| {
                for row in &outcome.sources {
                    let title = title_without_provider(&row.title, Some(row.agent));
                    let detail = goals::runs_on(row, title, host);
                    let label = format!("{title} · {detail}");
                    let target = &row.target;
                    let pressed = ui
                        .push_id((target.key(), &target.version), |ui| {
                            if density == Density::Desktop {
                                Face::fitting(ui, title, Compact::Source, ui.max_rect().width())
                                    .named(format!("View session {label}"))
                                    .show(ui, active)
                                    .on_hover_text(&detail)
                                    .clicked()
                            } else {
                                small_button(ui, density, &label, SmallStyle::Plain, active)
                                    .clicked()
                            }
                        })
                        .inner;
                    if pressed {
                        pick = Some(Pick::Show(Show::Session {
                            target: target.clone(),
                        }));
                    }
                }
            });
        }
        let fresh = self.at.elapsed() < Duration::from_secs(15 * 60);
        let link = outcome.show.as_ref().and_then(label);
        if !outcome.reviews.is_empty() && !fresh {
            Words::Note.show(ui, density, "This review expired. Ask for a new one.");
        }
        if link.is_some() || (fresh && !outcome.reviews.is_empty()) {
            actions(ui, density, |ui| {
                if fresh {
                    for review in &outcome.reviews {
                        let show = |ui: &mut Ui| {
                            small_button(ui, density, &review.button, SmallStyle::Main, active)
                        };
                        if ui.push_id(&review.ticket, show).inner.clicked() {
                            pick = Some(Pick::Review(Box::new(review.clone())));
                        }
                    }
                }
                if let (Some(label), Some(show)) = (link, &outcome.show)
                    && small_button(ui, density, label, SmallStyle::Plain, active).clicked()
                {
                    pick = Some(Pick::Show(show.clone()));
                }
            });
        }
        if last && active && !outcome.replies.is_empty() {
            actions(ui, density, |ui| {
                for reply in &outcome.replies {
                    if small_button(ui, density, reply, SmallStyle::Quiet, true).clicked() {
                        pick = Some(Pick::Draft(reply.clone()));
                    }
                }
            });
        }
        pick
    }
}

fn label(show: &Show) -> Option<&'static str> {
    match show {
        Show::Open {
            place: Place::Unknown,
            ..
        }
        | Show::Unknown
        | Show::Review { .. } => None,
        Show::Open { place, .. } => Some(place.label()),
        Show::Session { .. } => Some("View session"),
        Show::Meeting { .. } => Some("View meeting"),
        Show::Back => Some("Back"),
    }
}

impl Work {
    /// Keep these destinations available even without a model suggestion.
    pub fn links(&self, ui: &mut Ui, density: Density, active: bool) -> Option<Pick> {
        if !self.available() {
            return None;
        }
        let unread = self
            .overview()
            .into_iter()
            .flat_map(|o| &o.insights)
            .filter(|row| row.unread)
            .count();
        let mut chosen = None;
        let decisions = if unread > 0 {
            format!("Decisions · {unread}")
        } else {
            "Decisions".into()
        };
        actions(ui, density, |ui| {
            for (place, label) in [
                (Place::Decisions, decisions.as_str()),
                (Place::Sessions, "Sessions"),
                (Place::Activity, "Activity"),
            ] {
                let style = if place == Place::Decisions && unread > 0 {
                    SmallStyle::Main
                } else {
                    SmallStyle::Quiet
                };
                if small_button(ui, density, label, style, active).clicked() {
                    chosen = Some(Pick::Show(Show::open(place)));
                }
            }
        });
        chosen
    }
}

/// A preview, never a turn or a second copy of the final answer.
pub fn answering(ui: &mut Ui, density: Density, progress: Option<&Progress>) {
    let Some(progress) =
        progress.filter(|p| !p.text.trim().is_empty() || p.stage.words().is_some())
    else {
        return working(ui, density);
    };
    ui.add_space(turn_gap(density));
    if let Some(stage) = progress.stage.words() {
        Words::Note.show(ui, density, format!("{stage}…"));
    }
    if !progress.text.trim().is_empty() {
        Words::Body.show(ui, density, &progress.text);
    }
}
