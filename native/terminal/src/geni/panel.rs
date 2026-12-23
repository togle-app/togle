//! The desktop panel: the header, then the conversation. Waiting agents,
//! the last notice and the composer stay below it.
use super::{Client, Density, Destination, Geni, assistant, screen_name, theme};
use crate::devices::PairedSessions;
use assistant::{AvailableCommands, Header, Menu, Notice, Shortcut};
use eframe::egui::{
    Area, Context, Frame, Id, Key, Margin, Modifiers, Order, SidePanel, Stroke, TopBottomPanel, Ui,
    pos2,
};
use togle_native_terminal::ui::{MessageAction, MessageComposer, SessionNames};
use togle_session::{Action, AttentionId, GeniConnection, GeniScreen, Reply};

const WIDTH: f32 = 388.;

/// What the window knows about the agents and computers around Geni.
pub struct Surroundings<'a> {
    pub names: &'a SessionNames,
    pub folder: &'a str,
    pub paired: &'a PairedSessions,
}

impl Geni {
    /// In a narrow window the panel floats over the page.
    pub(super) fn place(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let colors = theme::palette(&ctx.style().visuals);
        let line = Stroke::new(1_f32, colors.line);
        let frame = Frame::NONE.fill(colors.surface);
        if Self::overlays_content(ctx) {
            let content = ctx.content_rect();
            let available = ctx.available_rect();
            let width = if content.width() <= 520. {
                content.width()
            } else {
                WIDTH
            };
            return Area::new(Id::new("native-geni-overlay"))
                .order(Order::Foreground)
                .fixed_pos(pos2(content.right() - width, available.top()))
                .show(ctx, |ui| {
                    let output = frame.show(ui, |ui| {
                        ui.set_width(width);
                        ui.set_height(available.height().max(1.));
                        self.contents(ui, client, around)
                    });
                    let place = output.response.rect;
                    ui.painter().vline(place.left(), place.y_range(), line);
                    output.inner
                })
                .inner;
        }
        let panel = SidePanel::right("native-geni")
            .exact_width(WIDTH)
            .show_separator_line(false)
            .frame(frame)
            .show(ctx, |ui| self.contents(ui, client, around));
        let place = panel.response.rect;
        ctx.layer_painter(panel.response.layer_id)
            .vline(place.left(), place.y_range(), line);
        panel.inner
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let header = Header {
            mark: self.mark(),
            name: self.assistant.name(),
            host: around.paired.computer(),
            model: self
                .connection
                .as_ref()
                .filter(|_| self.connected())
                .and_then(GeniConnection::display_model),
        };
        let spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.;
        if header.show(ui) {
            self.close();
        }
        if self.draft.needs_review() {
            let connected = self.connected();
            let margin = Margin {
                left: 18,
                right: 18,
                top: 0,
                bottom: 14,
            };
            Frame::NONE.inner_margin(margin).show(ui, |ui| {
                ui.spacing_mut().item_spacing = spacing;
                self.draft.review(ui, Density::Desktop, connected);
            });
            return None;
        }
        self.chat(ui, client, around)
    }

    pub(super) fn close(&mut self) {
        self.open = false;
        self.shortcuts = false;
        self.messages.suspend();
        self.suppress_navigation();
    }

    fn chat(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let editor = self.draft.editor();
        let mut opened = self.compose(ui, client, around);
        self.notice_line(ui, editor.with("notice"));
        let review = self.waiting_agents(ui, client, around, editor.with("waiting"));
        opened = opened.or(review.map(Destination::Review));
        if let Some(id) = Frame::NONE
            .inner_margin(Margin::symmetric(18, 0))
            .show(ui, |ui| {
                ui.reset_style();
                self.goals
                    .home(ui, Density::Desktop, self.pending.is_none())
            })
            .inner
        {
            opened = Some(Destination::Review(id));
        }
        let picked = self.conversation(ui, around.paired.computer());
        self.goal_request(client);
        match picked {
            Some(Picked::Reply(text)) => {
                self.draft.text = text;
                self.send(client, around.folder, around.paired);
                ui.ctx().request_repaint();
                opened
            }
            Some(Picked::Screen(screen)) => {
                self.offered_screen = None;
                Some(screen.into())
            }
            None => opened,
        }
    }

    fn compose(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let editor = self.draft.editor();
        let name = self.assistant.name().to_owned();
        let menu = Menu {
            density: Density::Desktop,
            editor,
            name: &name,
            commands: AvailableCommands {
                goals: self.goals.available(),
                models: self.models.available(),
                settings: self.assistant.available(),
                memory: self.assistant.memory.available(),
                checks: self.connected() && client.supports_geni_checks(),
            },
        };
        let was_open = self.shortcuts;
        let mut chosen = None;
        if self.shortcuts {
            chosen = menu.keys(ui, &mut self.skills, &mut self.draft.text);
        } else if ui.memory(|memory| memory.has_focus(editor))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.close();
            return None;
        }
        let responding = self.pending.is_some();
        let response = TopBottomPanel::bottom(editor.with("entry"))
            .frame(Frame::NONE.inner_margin(Margin {
                left: 14,
                right: 14,
                top: 0,
                bottom: 14,
            }))
            .show_separator_line(false)
            .default_height(62.)
            .min_height(0.)
            .show_inside(ui, |ui| {
                MessageComposer::Assistant {
                    name: &name,
                    shortcuts: self.shortcuts,
                    responding,
                    available: !responding || client.supports_geni_cancel(),
                }
                .show(ui, Density::Desktop, editor, &mut self.draft.text)
            })
            .inner;
        if self.take_focus {
            self.take_focus = false;
            ui.memory_mut(|memory| memory.request_focus(editor));
            self.focus_after_send = Some(editor);
        }
        if response.changed {
            self.skills.edited(&self.draft.text);
            self.prompt_error = None;
            self.shortcuts = assistant::Skills::completes(&self.draft.text);
        }
        match response.action {
            Some(MessageAction::ToggleShortcuts) => {
                self.shortcuts = !self.shortcuts;
                self.skills.edited(&self.draft.text);
                ui.memory_mut(|memory| memory.request_focus(editor));
            }
            Some(MessageAction::Stop) => self.stop_answer(client),
            Some(MessageAction::Send) => self.ask(ui, client, around),
            _ => {}
        }
        if self.shortcuts && !was_open {
            self.skills.refresh();
        }
        if self.shortcuts && chosen.is_none() {
            chosen = menu.show(ui, &mut self.skills, &mut self.draft.text, response.rect);
        }
        self.skill_request(client);
        let chosen = chosen?;
        self.shortcuts = false;
        self.prompt_error = None;
        ui.ctx().request_repaint();
        match chosen {
            Shortcut::Open(target, request) => self.open_target(client, target, &request),
            Shortcut::Ask => {
                self.ask(ui, client, around);
                None
            }
            Shortcut::Close => None,
        }
    }

    fn ask(&mut self, ui: &Ui, client: &mut Client, around: &Surroundings<'_>) {
        let editor = self.draft.editor();
        self.send(client, around.folder, around.paired);
        ui.memory_mut(|memory| memory.request_focus(editor));
        self.focus_after_send =
            (self.draft.is_empty() && self.prompt_error.is_none()).then_some(editor);
        ui.ctx().request_repaint();
    }

    /// The question returns to the composer, so it can be changed.
    fn stop_answer(&mut self, client: &mut Client) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let ticket = pending.ticket;
        if matches!(client.call(Action::GeniCancel { ticket }), Ok(Reply::Ok)) {
            if self.draft.is_empty() {
                self.draft.text = pending.message;
            }
        } else {
            self.pending = Some(pending);
            self.prompt_error = Some("Could not stop the answer. Try again.".into());
        }
    }

    fn notice_line(&mut self, ui: &mut Ui, id: Id) {
        let Some(text) = self.prompt_error.as_ref().or(self.error.as_ref()) else {
            return;
        };
        if assistant::flash(ui, Density::Desktop, id, text, true) {
            self.prompt_error = None;
            self.error = None;
        }
    }

    fn waiting_agents(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        around: &Surroundings<'_>,
        id: Id,
    ) -> Option<AttentionId> {
        let host = around.paired.computer();
        let rows: Vec<_> = self
            .attention
            .iter()
            .map(|alert| {
                let agent = alert.provider.map_or("An agent", |program| program.label());
                let session = alert.id.session.to_string();
                let title = around.names.display(&session, &alert.label);
                let notice = Notice::waiting(agent, format!("{title} · {host}"), alert.question);
                (alert.id, notice)
            })
            .collect();
        let (chosen, seen) = assistant::notice_list(ui, Density::Desktop, id, true, &rows);
        let read: Vec<_> = self
            .attention
            .iter()
            .filter(|alert| alert.unread && seen.contains(&alert.id))
            .map(|alert| alert.id)
            .collect();
        if !read.is_empty()
            && matches!(
                client.call(Action::ReadAttention { ids: read.clone() }),
                Ok(Reply::Ok)
            )
        {
            for alert in &mut self.attention {
                alert.unread &= !read.contains(&alert.id);
            }
        }
        chosen
    }

    fn conversation(&mut self, ui: &mut Ui, host: &str) -> Option<Picked> {
        let connected = self.connected();
        let name = self.assistant.name();
        let id = Id::new("geni-history");
        let quiet = self.pending.is_none()
            && self.draft.is_empty()
            && !self.draft.needs_review()
            && self.connection_error.is_none();
        let mut retry = false;
        let picked = assistant::transcript(ui, Density::Desktop, id, |ui, asked| {
            let mut picked = None;
            if !connected {
                let setup;
                (setup, retry) = self.connection_status(ui);
                if setup {
                    picked = Some(Picked::Screen(GeniScreen::AiConnection));
                }
                ui.add_space(assistant::turn_gap(Density::Desktop));
            } else if self.messages.is_empty() && self.pending.is_none() {
                assistant::greeting(ui, Density::Desktop, self.attention.len(), None);
            }
            self.messages.show(ui, Density::Desktop, name, asked);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                let reply = self
                    .messages
                    .schedule_buttons(ui, Density::Desktop, host, quiet);
                if let Some(reply) = reply {
                    picked = Some(Picked::Reply(reply));
                }
                if let Some(screen) = self.offered_screen {
                    let label = match screen {
                        GeniScreen::AiConnection => "Set up AI".to_owned(),
                        _ => format!("Open {}", screen_name(screen)),
                    };
                    if ui.button(label).clicked() {
                        picked = Some(Picked::Screen(screen));
                    }
                }
            });
            if let Some(pending) = &self.pending {
                let text = assistant::display_input(&pending.message);
                asked.push((assistant::question(ui, Density::Desktop, text), text));
                assistant::working(ui, Density::Desktop);
            }
            picked
        });
        if retry {
            self.checked_connection = false;
            ui.ctx().request_repaint();
        }
        picked
    }
}

enum Picked {
    /// An answer to the schedule review.
    Reply(String),
    Screen(GeniScreen),
}
