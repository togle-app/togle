//! A separate Windows-only reading view. The old thread is never appended
//! to Geni's messages, sent as context, or exposed to a paired computer.
use super::{Destination, screen_name};
use eframe::egui::{self, Align, Context, Id, Layout, Margin, Ui};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use togle_native_terminal::{
    theme,
    ui::{
        Density, Icon,
        assistant::{self, Conversation},
    },
};
use togle_session::{GeniScreen, geni_history::Entry};

type Saved = Vec<(Entry, Option<GeniScreen>)>;

#[derive(Default)]
pub(super) struct Earlier {
    opened: bool,
    read: bool,
    failed: bool,
    pending: Option<Receiver<Option<Saved>>>,
    rows: Vec<(Conversation, Option<GeniScreen>)>,
    last_model: Option<String>,
}

impl Earlier {
    pub fn close(&mut self) {
        self.opened = false;
    }

    pub fn heading<'a>(&'a self, current: Option<&'a str>) -> Option<&'a str> {
        if self.opened {
            self.last_model.as_deref()
        } else {
            current
        }
    }

    fn load(&mut self, ctx: &Context) {
        if !self.read {
            self.read = true;
            let (tx, rx) = mpsc::sync_channel(1);
            let ctx = ctx.clone();
            self.pending = Some(rx);
            let _ = std::thread::Builder::new()
                .name("togle-earlier-chat".into())
                .spawn(move || {
                    let _ = tx.send(togle_native_host::earlier_geni().ok());
                    ctx.request_repaint();
                });
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Some(saved)) => self.prepare(saved),
                Ok(None) | Err(TryRecvError::Disconnected) => self.failed = true,
                Err(TryRecvError::Empty) => return,
            }
            self.pending = None;
        }
    }

    fn prepare(&mut self, saved: Saved) {
        self.last_model = saved.last().and_then(|(entry, _)| entry.model.clone());
        self.rows = saved
            .into_iter()
            .map(|(entry, screen)| {
                let turn = Conversation::archived(entry.question, entry.answer, entry.model);
                let link = screen.filter(|screen| {
                    matches!(
                        screen,
                        GeniScreen::Inbox
                            | GeniScreen::Meetings
                            | GeniScreen::Tasks
                            | GeniScreen::Agents
                    )
                });
                (turn, link)
            })
            .collect();
    }

    /// None keeps the current chat visible. An open archive draws no
    /// composer, no question controls and no proposals.
    pub fn show(&mut self, ui: &mut Ui, enabled: bool) -> Option<Option<Destination>> {
        self.load(ui.ctx());
        if self.failed {
            ui.weak("The earlier conversation couldn’t be opened on this PC.");
            return None;
        }
        if self.rows.is_empty() {
            return None;
        }
        let colors = theme::palette(ui.visuals());
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(18, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(14., 14.), egui::Sense::hover());
                    Icon::History.paint(ui, rect, colors.muted);
                    if self.opened {
                        ui.label(
                            egui::RichText::new("Earlier on this PC")
                                .size(12.)
                                .color(colors.muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.link("Back to chat").clicked() {
                                self.opened = false;
                            }
                        });
                    } else {
                        let link =
                            egui::Link::new(egui::RichText::new("Earlier on this PC").size(12.));
                        if ui
                            .add_enabled(enabled, link)
                            .on_hover_text("View the read-only Togle Dev conversation")
                            .clicked()
                        {
                            self.opened = true;
                        }
                    }
                });
                if self.opened {
                    ui.add_space(4.);
                    ui.weak("Read-only · Saved on this computer");
                }
            });
        if !self.opened {
            return None;
        }
        let choice = assistant::transcript(
            ui,
            Density::Desktop,
            Id::new("earlier-geni-on-this-pc"),
            |ui, asked| {
                let mut picked = None;
                for (index, (turn, link)) in self.rows.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        turn.show(ui, Density::Desktop, "Geni", asked);
                        if let Some(screen) = *link {
                            ui.vertical_centered(|ui| {
                                if ui.link(format!("Open {} ↗", screen_name(screen))).clicked() {
                                    picked = Some(Destination::from(screen));
                                }
                            });
                            ui.add_space(assistant::turn_gap(Density::Desktop));
                        }
                    });
                }
                picked
            },
        );
        Some(choice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_history_is_explicit_read_only_and_never_starts_a_saved_action() {
        let mut earlier = Earlier {
            read: true,
            ..Default::default()
        };
        let entry = |id: &str| Entry {
            id: id.to_owned(),
            at: 1000,
            question: "Private question".into(),
            answer: "Earlier reply".into(),
            model: Some("Sample".into()),
        };
        earlier.prepare(vec![
            (entry("a"), Some(GeniScreen::Inbox)),
            (entry("b"), Some(GeniScreen::GithubSetup)),
        ]);
        assert_eq!(earlier.rows[0].1, Some(GeniScreen::Inbox));
        assert!(earlier.rows[1].1.is_none());
        let ctx = Context::default();
        theme::apply_desktop(&ctx);
        for open in [false, true, false] {
            earlier.opened = open;
            assert_eq!(
                earlier.heading(Some("Active")),
                Some(if open { "Sample" } else { "Active" })
            );
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let showing = earlier.show(ui, true);
                    assert_eq!(showing.is_some(), open);
                    assert!(showing.flatten().is_none());
                });
            });
        }
    }
}
