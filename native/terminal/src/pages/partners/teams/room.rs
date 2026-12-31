//! Saved team conversations. Text stays in this viewer until Send. Each
//! submission has one ID across retries, independent of the selected room.
use super::{Candidate, Editor, Request, Setup, Stage, Team, unique};
use crate::theme::palette;
use egui::{
    Align, Button, Color32, Frame, Key, Label, Layout, Margin, RichText, ScrollArea, Stroke,
    TextEdit, Ui, vec2,
};
use std::collections::HashMap;
use togle_session::{
    collab::{TEXT, check, clean},
    teams::{Channel, Goal, RoomCommand, RoomInfo},
};
#[cfg(test)]
mod tests;

pub enum RoomAction {
    Change(Request),
    OpenLead(u64),
}

#[derive(Default)]
struct Draft {
    text: String,
    roster: Option<u64>,
    sent: Option<(String, u64, String)>,
}

impl Draft {
    fn changed(&self, team: &Team) -> bool {
        !self.text.trim().is_empty() && self.roster.is_some_and(|rev| rev != team.revision)
    }

    fn message(&mut self, team: &Team) -> Option<Request> {
        if self.changed(team) {
            return None;
        }
        let text = clean(&self.text);
        check(&text).ok()?;
        let tx = self
            .sent
            .get_or_insert_with(|| (unique("post"), team.revision, text.clone()));
        if tx.1 != team.revision || tx.2 != text {
            *tx = (unique("post"), team.revision, text.clone());
        }
        Some(Request::TeamMessage {
            team: team.id.clone(),
            revision: team.revision,
            id: tx.0.clone(),
            text,
        })
    }

    fn accepted(&mut self) {
        if let Some((_, _, text)) = self.sent.take()
            && clean(&self.text) == text
        {
            self.text.clear();
            self.roster = None;
        }
    }

    fn reconcile(&mut self, post: &Goal) -> bool {
        if matches!(post.channel, Channel::Room | Channel::Notice)
            && self.sent.as_ref().is_some_and(|(id, rev, text)| {
                *id == post.id && *rev == post.revision && *text == post.text
            })
        {
            self.accepted();
            true
        } else {
            false
        }
    }
}

#[derive(Default)]
pub struct TeamRooms {
    info: RoomInfo,
    selected: Option<String>,
    preferred: Option<u64>,
    drafts: HashMap<String, Draft>,
    editor: Option<Editor>,
    pending_post: Option<String>,
    older: bool,
    active: bool,
    // Earlier pages use a stable cursor, never an offset into a changing list.
    cursors: Vec<String>,
    confirm_stop: Option<String>,
    focus: bool,
}

impl TeamRooms {
    pub fn room_info(&mut self, info: RoomInfo) {
        self.info = info;
    }

    pub fn for_session(&mut self, session: u64) {
        if self.editor.is_none() {
            self.preferred = Some(session);
        }
    }

    pub fn request(&self) -> Request {
        Request::TeamRooms {
            selected: self.selected.clone(),
            lead: self
                .editor
                .as_ref()
                .and_then(|e| e.team.leader())
                .map(|m| m.session)
                .or(self.preferred),
            before: self.cursors.last().cloned(),
        }
    }

    fn select(&mut self, id: &str) {
        if self.selected.as_deref() != Some(id) {
            self.info = RoomInfo::default();
        }
        self.selected = Some(id.to_owned());
        self.cursors.clear();
        self.editor = None;
        self.confirm_stop = None;
        self.older = false;
        self.focus = false;
    }

    fn new_team(&mut self, setup: &Setup, preferred: Option<u64>) {
        let mut editor = Editor::default();
        let local = |c: &&Candidate| c.address.is_none();
        let first = setup
            .candidates
            .iter()
            .filter(local)
            .find(|c| Some(c.session) == preferred)
            .or_else(|| {
                setup
                    .candidates
                    .iter()
                    .filter(local)
                    .find(|c| c.running && c.tools)
            })
            .or_else(|| setup.candidates.iter().find(local));
        editor.new_team(first.map_or(0, |c| c.session));
        if first.is_none() {
            editor.team.members.clear();
        }
        self.editor = Some(editor);
        self.confirm_stop = None;
    }

    pub fn acknowledged(&mut self) {
        if let Some(id) = self.pending_post.take()
            && let Some(draft) = self.drafts.get_mut(&id)
        {
            draft.accepted();
            self.focus = self.selected.as_ref() == Some(&id);
        }
    }

    /// Confirm against the actual persisted request or team after an uncertain write.
    /// A refreshed room never resubmits work or overwrites an edited draft.
    pub fn refreshed(&mut self, setup: &Setup, older: bool, active: bool) -> bool {
        self.older = older;
        self.active = active;
        let mut reconciled = false;
        self.pending_post = None;
        for post in &setup.goals {
            if let Some(draft) = self.drafts.get_mut(&post.team) {
                reconciled |= draft.reconcile(post);
            }
        }
        if let Some(e) = &mut self.editor
            && e.saving.is_some()
        {
            let lead = e.team.leader().map_or(0, |m| m.session);
            let old = e.team.revision;
            // This editor only saves a roster. It never requests a start.
            let _ = e.refreshed(setup, lead, false);
            if e.team.revision > old {
                let id = e.team.id.clone();
                self.select(&id);
                self.focus = true;
                return true;
            }
        }
        if let Some(session) = self.preferred.take() {
            if let Some(team) = setup.teams.iter().find(|t| t.member(session).is_some()) {
                self.select(&team.id);
            } else {
                self.new_team(setup, Some(session));
            }
        } else if self.editor.is_none()
            && !setup
                .teams
                .iter()
                .any(|t| Some(&t.id) == self.selected.as_ref())
        {
            self.selected = setup.teams.first().map(|t| t.id.clone());
            self.cursors.clear();
        }
        reconciled
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        setup: &Setup,
        busy: bool,
        problem: Option<&str>,
    ) -> Option<RoomAction> {
        let p = palette(ui.visuals());
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0., p.paper);
        let mut body = full;
        if self.editor.is_some() {
            return self.edit(ui, setup, busy, problem);
        }
        let wide = full.width() >= 730.;
        if wide {
            let mut list = full;
            list.max.x = list.min.x + (full.width() * 0.24).clamp(208., 292.);
            body.min.x = list.max.x + 1.;
            ui.painter().rect_filled(list, 0., p.list);
            ui.painter()
                .vline(list.right(), list.y_range(), Stroke::new(1_f32, p.line));
            let mut side = section(ui, "team-list", list.shrink2(vec2(12., 16.)));
            side.horizontal(|ui| {
                ui.label(RichText::new("Teams").size(21.).color(p.ink).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(!busy, Button::new("+ New team").frame(false))
                        .clicked()
                    {
                        self.new_team(setup, None);
                    }
                })
            });
            side.add_space(14.);
            ScrollArea::vertical()
                .id_salt("teams")
                .show(&mut side, |ui| {
                    for team in &setup.teams {
                        let selected = self.selected.as_ref() == Some(&team.id);
                        let draft = self
                            .drafts
                            .get(&team.id)
                            .is_some_and(|d| !d.text.trim().is_empty());
                        let label =
                            format!("#  {}{}", team.name, if draft { "  · Draft" } else { "" });
                        let b = Button::new(
                            RichText::new(label)
                                .color(if selected { p.accent } else { p.ink })
                                .size(14.),
                        )
                        .truncate()
                        .frame(true)
                        .fill(if selected {
                            p.picked
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(7.)
                        .min_size(vec2(ui.available_width(), 39.));
                        if ui
                            .push_id(&team.id, |ui| {
                                ui.add_enabled(!busy, b).on_hover_text(&team.name).clicked()
                            })
                            .inner
                        {
                            self.select(&team.id);
                        }
                        ui.add_space(2.);
                    }
                });
        } else if !setup.teams.is_empty() {
            let mut top = section(
                ui,
                "team-chooser",
                body.split_top_bottom_at_y(body.top() + 44.)
                    .0
                    .shrink2(vec2(10., 6.)),
            );
            top.horizontal(|ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    egui::ComboBox::from_id_salt("switch-team")
                        .selected_text("Teams")
                        .width((ui.available_width() - 108.).clamp(80., 216.))
                        .show_ui(ui, |ui| {
                            for team in &setup.teams {
                                if ui
                                    .selectable_label(
                                        self.selected.as_ref() == Some(&team.id),
                                        &team.name,
                                    )
                                    .clicked()
                                {
                                    self.select(&team.id);
                                }
                            }
                        });
                    if ui.button("+ New team").clicked() {
                        self.new_team(setup, None);
                    }
                });
            });
            body.min.y += 44.;
        }
        let Some(team) = setup
            .teams
            .iter()
            .find(|t| Some(&t.id) == self.selected.as_ref())
        else {
            let mut empty = section(ui, "empty-teams", body.shrink(16.));
            empty.vertical_centered(|ui| {
                ui.add_space((ui.available_height()*0.28).min(200.));
                ui.label(RichText::new("Bring your agents together").size(21.).strong().color(p.ink));
                ui.add_space(6.);
                ui.label("Choose a lead and teammates. Come back here whenever you have a question or a task.");
                ui.add_space(12.);
                if let Some(reason) = problem { ui.colored_label(p.warn,reason); }
                if ui.add_enabled(!busy,primary(ui,"New team")).clicked() {
                    self.new_team(setup,None);
                }
            });
            return None;
        };
        let mut room = section(ui, &team.id, body);
        self.conversation(&mut room, team, setup, busy, problem)
    }

    fn edit(
        &mut self,
        ui: &mut Ui,
        setup: &Setup,
        busy: bool,
        problem: Option<&str>,
    ) -> Option<RoomAction> {
        let p = palette(ui.visuals());
        let editor = self.editor.as_mut()?;
        let new = editor.team.revision == 0;
        let reviewing = editor.reviewing;
        let mut area = ui.available_rect_before_wrap();
        area = centered(area, 740.).shrink2(vec2(14., 10.));
        let mut header = section(
            ui,
            "edit-title",
            area.split_top_bottom_at_y(area.top() + 41.).0,
        );
        let mut cancel = false;
        header.horizontal(|ui| {
            let title = if !new {
                "Edit team"
            } else if reviewing {
                "Review team"
            } else {
                "New team"
            };
            ui.label(RichText::new(title).color(p.ink).strong().size(20.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                cancel = ui
                    .add_enabled(!busy, Button::new("Cancel").frame(false))
                    .clicked();
            });
        });
        area.min.y += 43.;
        // Keep decisions fixed below a scrollable roster, also during refresh.
        let footer_height = if area.width() < 445. { 118. } else { 94. };
        let (rows, actions) =
            area.split_top_bottom_at_y((area.bottom() - footer_height).max(area.top() + 8.));
        let mut form = section(ui, "edit-fields", rows);
        form.add_enabled_ui(!busy, |ui| {
            ScrollArea::vertical().id_salt(("roster",&editor.team.id,reviewing))
                .auto_shrink([false,false]).show(ui,|ui|{
                ui.set_max_width(ui.available_width());
                if reviewing {
                    let name = ui.strong("Team name");
                    ui.add(TextEdit::singleline(&mut editor.team.name).desired_width(f32::INFINITY)
                        .hint_text("For example, Release team")).labelled_by(name.id);
                    ui.add_space(12.);
                    editor.issues(ui,setup);
                    editor.roster(ui,setup);
                    ui.add_space(12.);
                    ui.label("You can message the team here or talk to the lead in their own session.");
                } else {
                    ui.label("Use the names of your sessions or choose them from a list.");
                    ui.add_space(12.);
                    let label = ui.strong("Who should work together?");
                    ui.add(TextEdit::multiline(&mut editor.brief).id_salt("description")
                        .desired_width(f32::INFINITY).desired_rows(5)
                        .hint_text("Alex leads. Sam reviews. Jo implements the changes.")).labelled_by(label.id);
                    ui.add_space(14.);
                    ui.strong("Available sessions");
                    for c in &setup.candidates {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(&c.title);
                            ui.weak(format!("{} · {}", c.provider.label(), c.account.as_deref().unwrap_or("No account label")));
                        });
                    }
                    if setup.candidates.is_empty() {ui.label("Open two agent sessions to create a team.");}
                }
            });
        });

        let mut footer = section(ui, "edit-choices", actions);
        footer.separator();
        let mut result = None;
        let mut jump = None;
        if reviewing {
            let lead = editor.team.leader();
            let session = lead.map_or(0, |m| m.session);
            let matched = editor.matching(setup);
            let issue = if !new && self.active {
                Some("Wait for the current work to finish before changing roles.".into())
            } else if lead.is_some_and(|m| m.address.is_some()) {
                Some("Choose a lead on this computer.".into())
            } else if lead.is_none() {
                Some("Choose a lead and at least one teammate.".into())
            } else {
                editor.roster_problem(session, setup)
            };
            footer.horizontal_wrapped(|ui| {
                if let Some(existing) = matched {
                    if ui
                        .add_enabled(!busy, primary(ui, "Open existing team"))
                        .clicked()
                    {
                        jump = Some(existing.id.clone());
                    }
                } else if ui
                    .add_enabled(
                        !busy && issue.is_none(),
                        primary(ui, if new { "Create team" } else { "Save changes" }),
                    )
                    .clicked()
                {
                    result = editor.save(setup, session, false).map(RoomAction::Change);
                }
                if new
                    && ui
                        .add_enabled(!busy, Button::new("Back").frame(false))
                        .clicked()
                {
                    editor.reviewing = false;
                }
            });
            if let Some(reason) = problem.or(issue.as_deref()) {
                footer.colored_label(p.warn, reason);
            } else if let Some(existing) = matched {
                footer.label(format!(
                    "These sessions already work together in {}.",
                    existing.name
                ));
            } else {
                footer.weak("Saving the team starts no work.");
            }
        } else {
            footer.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !busy && !editor.brief.trim().is_empty(),
                        primary(ui, "Review team"),
                    )
                    .clicked()
                {
                    editor.plan(&setup.candidates);
                    editor.reviewing = true;
                }
                if ui
                    .add_enabled(!busy, Button::new("Choose manually").frame(false))
                    .clicked()
                {
                    editor.reviewing = true;
                }
            });
            if let Some(reason) = problem {
                footer.colored_label(p.warn, reason);
            }
        }
        if cancel {
            self.editor = None;
        }
        if let Some(team) = jump {
            self.select(&team);
        }
        result
    }

    fn conversation(
        &mut self,
        ui: &mut Ui,
        team: &Team,
        setup: &Setup,
        busy: bool,
        problem: Option<&str>,
    ) -> Option<RoomAction> {
        let p = palette(ui.visuals());
        let lead = team.leader().and_then(|m| {
            setup
                .candidates
                .iter()
                .find(|c| c.session == m.session && c.address.is_none())
        });
        let name = lead.map_or("Lead unavailable", |c| c.title.as_str());
        let full = ui.available_rect_before_wrap();
        let narrow = full.width() < 460.;
        let gap = if narrow { 10. } else { 22. };
        let (heading, mut rest) =
            full.split_top_bottom_at_y(full.top() + if narrow { 91. } else { 72. });
        let mut top = section(ui, "header", heading.shrink2(vec2(gap, 9.)));
        ui.painter()
            .hline(full.x_range(), rest.top(), Stroke::new(1_f32, p.line));
        let mut result = None;
        let mut buttons = |ui: &mut Ui| {
            if ui
                .add_enabled(!busy, Button::new("Edit team").frame(false))
                .clicked()
            {
                let mut editor = Editor::default();
                editor.load(team.clone());
                self.editor = Some(editor);
            }
            if let Some(c) = lead
                && ui
                    .button("Open lead")
                    .on_hover_text(format!("Talk privately to {}", c.title))
                    .clicked()
            {
                result = Some(RoomAction::OpenLead(c.session));
            }
        };
        let title = |ui: &mut Ui| {
            ui.add(
                Label::new(
                    RichText::new(format!("# {}", team.name))
                        .size(18.)
                        .color(p.ink)
                        .strong(),
                )
                .truncate(),
            )
            .on_hover_text(&team.name);
            ui.add(
                Label::new(
                    RichText::new(format!("{name} leads  ·  {} agents", team.members.len()))
                        .size(12.5)
                        .color(p.muted),
                )
                .truncate(),
            );
        };
        if narrow {
            title(&mut top);
            top.horizontal(&mut buttons);
        } else {
            top.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    vec2((ui.available_width() - 204.).max(100.), 48.),
                    Layout::top_down(Align::Min),
                    title,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), &mut buttons);
            });
        }
        rest = centered(rest, 880.).shrink2(vec2(gap, 9.));
        let draft = self.drafts.entry(team.id.clone()).or_default();
        let reason = problem.or_else(|| {
            if lead.is_none() {
                Some("Choose an available lead in Edit team.")
            } else if let Some(c) = lead
                && (!c.running || !c.enabled || !c.tools)
            {
                Some(state_hint(c))
            } else {
                None
            }
        });
        let error = (!draft.text.trim().is_empty())
            .then(|| check(&clean(&draft.text)).err())
            .flatten();
        let changed = draft.changed(team);
        let hint = error.or(reason);
        let footer_h = if !self.cursors.is_empty() {
            42.
        } else if hint.is_some() || changed {
            if narrow { 148. } else { 132. }
        } else {
            96.
        };
        let (timeline, footer) =
            rest.split_top_bottom_at_y((rest.bottom() - footer_h).max(rest.top() + 3.));
        let mut bar = section(ui, "composer", footer);
        if !self.cursors.is_empty() {
            bar.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, Button::new("Newer messages"))
                    .clicked()
                {
                    self.cursors.pop();
                }
                if ui.add_enabled(!busy, Button::new("Latest")).clicked() {
                    self.cursors.clear();
                }
            });
        } else {
            if changed {
                bar.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy, Button::new("Use updated team"))
                        .clicked()
                    {
                        draft.roster = Some(team.revision);
                        self.focus = true;
                    }
                    ui.add(
                        Label::new(
                            RichText::new(format!("Team changed · {name} leads")).color(p.warn),
                        )
                        .truncate(),
                    );
                });
                bar.add_space(3.);
            } else if let Some(reason) = hint {
                let message = if draft.text.encode_utf16().count() > TEXT {
                    format!(
                        "{} / {} characters. Shorten this message to send it.",
                        draft.text.encode_utf16().count(),
                        TEXT
                    )
                } else {
                    reason.to_owned()
                };
                bar.add(Label::new(RichText::new(&message).color(p.warn).size(12.5)).truncate())
                    .on_hover_text(message);
                bar.add_space(3.);
            }
            let target = lead.is_some() || RoomCommand::parse(&draft.text).is_some();
            let submitted = compose(
                &mut bar,
                team,
                &mut draft.text,
                &mut self.focus,
                !busy && !changed && target && error.is_none(),
            );
            if draft.text.trim().is_empty() {
                draft.roster = None;
            } else {
                draft.roster.get_or_insert(team.revision);
            }
            if submitted && let Some(req) = draft.message(team) {
                self.pending_post = Some(team.id.clone());
                self.confirm_stop = None;
                result = Some(RoomAction::Change(req));
            }
        }
        let mut lane = section(ui, "history", timeline);
        let messages: Vec<_> = setup
            .goals
            .iter()
            .filter(|g| g.team == team.id && g.channel != Channel::Direct)
            .collect();
        ScrollArea::vertical().id_salt(("messages",self.cursors.last()))
            .stick_to_bottom(true).auto_shrink([false,false]).show(&mut lane,|ui| {
            ui.set_max_width(ui.available_width());
            ui.add_space(10.);
            if self.older && let Some(oldest) = messages.last()
                && ui.add_enabled(!busy, Button::new("Earlier messages").frame(false)).clicked() {
                self.cursors.push(oldest.id.clone());
            }
            if self.cursors.is_empty() {
                for work in &self.info.direct {
                    ui.push_id(("lead-work",&work.id),|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Private request").strong().color(p.muted));
                            ui.label(format!("{} · Working",work.roles.join(", ")));
                            if let Some(stop)=stop_control(ui,&work.id,busy,false,&mut self.confirm_stop) {
                                result=Some(RoomAction::Change(stop));
                            }
                        });
                    });
                }
            }
            if messages.is_empty() && !busy {
                ui.vertical_centered(|ui| {
                    ui.add_space((timeline.height()*0.28).min(220.));
                    ui.label(RichText::new("What would you like to do?").strong().size(19.).color(p.ink));
                    ui.add_space(4.);
                    ui.label(RichText::new(format!("Ask a question or describe the work. {name} replies here and passes on what teammates need.")).color(p.muted));
                });
            }
            for g in messages.iter().rev() {
                let who = if g.channel==Channel::Notice {"Togle"} else if g.revision == team.revision {name} else {"Previous team"};
                let current = lead.filter(|_| g.channel != Channel::Notice && g.revision == team.revision);
                let state = delivery_note(g, current, &self.info, &team.name);
                let action = ui.push_id(&g.id, |ui| {
                    exchange(ui, g, who, current, state, busy, &mut self.confirm_stop)
                }).inner;
                if action.is_some() { result = action; }
            }
            ui.add_space(8.);
        });
        result
    }
}

fn state_hint(c: &Candidate) -> &'static str {
    if !c.running {
        "Messages wait until the lead’s session is running."
    } else if !c.enabled {
        "Automatic pickup is paused. Messages will wait for the lead."
    } else {
        "Messages wait until the lead’s tools connect."
    }
}

fn section(ui: &mut Ui, salt: impl std::hash::Hash, rect: egui::Rect) -> Ui {
    let mut region = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(salt)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    region.set_clip_rect(rect.intersect(ui.clip_rect()));
    region
}

fn centered(mut rect: egui::Rect, width: f32) -> egui::Rect {
    let x = ((rect.width() - width) * 0.5).max(0.);
    rect.min.x += x;
    rect.max.x -= x;
    rect
}

fn primary(ui: &Ui, label: &str) -> Button<'static> {
    let p = palette(ui.visuals());
    Button::new(
        RichText::new(label.to_owned())
            .strong()
            .color(Color32::WHITE),
    )
    .fill(p.btn)
    .stroke(Stroke::NONE)
    .corner_radius(8.)
    .min_size(vec2(78., 33.))
}

fn compose(ui: &mut Ui, team: &Team, text: &mut String, focus: &mut bool, enabled: bool) -> bool {
    let p = palette(ui.visuals());
    let mut submit = false;
    let id = ui.make_persistent_id(("draft", &team.id));
    let focused = ui.memory(|m| m.has_focus(id));
    let enter = focused
        && ui.input_mut(|i| {
            i.modifiers.is_none() && i.consume_key(egui::Modifiers::NONE, Key::Enter)
        });
    let outline = if focused { p.accent_line } else { p.border };
    Frame::new()
        .fill(p.field)
        .stroke(Stroke::new(1_f32, outline))
        .corner_radius(13.)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 90.).max(60.);
                ui.allocate_ui_with_layout(vec2(width, 62.), Layout::top_down(Align::Min), |ui| {
                    ScrollArea::vertical()
                        .id_salt("writing")
                        .max_height(62.)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let edit = ui.add(
                                TextEdit::multiline(text)
                                    .id(id)
                                    .desired_width(width)
                                    .desired_rows(3)
                                    .frame(false)
                                    .hint_text(format!("Message #{}", team.name))
                                    .return_key(Some(egui::KeyboardShortcut::new(
                                        egui::Modifiers::SHIFT,
                                        Key::Enter,
                                    ))),
                            );
                            if std::mem::take(focus) {
                                edit.request_focus();
                            }
                        });
                });
                let send = ui.add_enabled(enabled && !text.trim().is_empty(), primary(ui, "Send"));
                submit = send
                    .on_hover_text("Enter sends · Shift+Enter adds a line")
                    .clicked();
            });
        });
    enabled && (submit || enter)
}

fn stop_control(
    ui: &mut Ui,
    id: &str,
    busy: bool,
    queued: bool,
    confirm: &mut Option<String>,
) -> Option<Request> {
    if confirm.as_deref() == Some(id) {
        if ui
            .add_enabled(
                !busy,
                Button::new(if queued {
                    "Remove message"
                } else {
                    "Stop work"
                }),
            )
            .clicked()
        {
            *confirm = None;
            return Some(Request::CancelGoal { id: id.to_owned() });
        }
        if ui.button("Keep").clicked() {
            *confirm = None;
        }
        if !queued {
            ui.weak("Commands already running may finish.");
        }
    } else if ui
        .add_enabled(
            !busy,
            Button::new(if queued { "Remove" } else { "Stop" }).frame(false),
        )
        .clicked()
    {
        *confirm = Some(id.to_owned())
    }
    None
}

enum DeliveryNote {
    Queued(String),
    CheckLead(&'static str),
}

fn delivery_note(
    g: &Goal,
    lead: Option<&Candidate>,
    info: &RoomInfo,
    team: &str,
) -> Option<DeliveryNote> {
    if !matches!(g.stage, Stage::Pending | Stage::Signalled | Stage::Offered) {
        return None;
    }
    if let Some((_, other)) = info.waiting.iter().find(|(id, _)| *id == g.id) {
        return Some(DeliveryNote::Queued(if other == team {
            "Next".into()
        } else {
            format!("Next after #{other}")
        }));
    }
    let c = lead?;
    let reason = if !c.running {
        "Session closed"
    } else if !c.enabled {
        "Automatic pickup paused"
    } else if c.tools && !c.attached {
        "Can’t start automatically"
    } else if info.attention.contains(&g.id) {
        if c.tools {
            "Still waiting for the lead"
        } else {
            "Messaging hasn’t connected"
        }
    } else {
        return None;
    };
    Some(DeliveryNote::CheckLead(reason))
}

fn exchange(
    ui: &mut Ui,
    g: &Goal,
    lead: &str,
    candidate: Option<&Candidate>,
    note: Option<DeliveryNote>,
    busy: bool,
    confirm: &mut Option<String>,
) -> Option<RoomAction> {
    let p = palette(ui.visuals());
    let mut action = None;
    ui.add_space(8.);
    let bubble_limit = ui.available_width() * 0.84;
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        Frame::new()
            .fill(p.tint)
            .corner_radius(14.)
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_max_width((bubble_limit - 28.).max(60.));
                ui.add(
                    Label::new(RichText::new(&g.text).color(p.ink).size(14.))
                        .wrap()
                        .selectable(true),
                );
            });
    });
    ui.add_space(9.);
    ui.horizontal_wrapped(|ui| {
        if let Some(c) = candidate {
            let icon = crate::ui::AgentMark::from(c.provider);
            let (rect, _) = ui.allocate_exact_size(vec2(19., 19.), egui::Sense::hover());
            icon.paint(ui, rect, icon.color(&p));
        }
        ui.add(Label::new(RichText::new(lead).size(13.5).strong().color(p.ink)).truncate());
        let status = match &note {
            Some(DeliveryNote::Queued(text)) => text.as_str(),
            Some(DeliveryNote::CheckLead(reason)) => reason,
            None => match g.stage {
                Stage::Pending | Stage::Signalled | Stage::Offered => "Sent",
                Stage::Confirmed => "Working",
                Stage::Finished => "",
                Stage::Cancelled => "Stopped",
            },
        };
        if !status.is_empty() {
            ui.label(
                RichText::new(status)
                    .color(if g.stage == Stage::Confirmed {
                        p.accent
                    } else {
                        p.muted
                    })
                    .small(),
            );
        }
        if matches!(note, Some(DeliveryNote::CheckLead(_)))
            && let Some(c) = candidate
            && ui
                .link("Open")
                .on_hover_text(format!("Open {lead}"))
                .clicked()
        {
            action = Some(RoomAction::OpenLead(c.session));
        }
        if g.stage.open()
            && let Some(stop) = stop_control(
                ui,
                &g.id,
                busy,
                matches!(g.stage, Stage::Pending | Stage::Signalled),
                confirm,
            )
        {
            action = Some(RoomAction::Change(stop));
        }
    });
    if let Some(answer) = &g.summary {
        ui.add(
            Label::new(RichText::new(answer).size(14.).color(p.ink))
                .wrap()
                .selectable(true),
        );
    }
    if !g.activity.is_empty() {
        let roles = g
            .activity
            .iter()
            .filter(|a| g.stage.open() && !a.revoked && a.result.is_none())
            .map(|a| a.role.as_str())
            .collect::<Vec<_>>();
        let title = if roles.is_empty() {
            format!("Team activity · {}", g.activity.len())
        } else {
            format!("Working · {}", roles.join(", "))
        };
        egui::CollapsingHeader::new(title).show(ui, |ui| {
            for a in &g.activity {
                ui.strong(&a.role);
                ui.label(&a.task);
                if let Some(patch) = &a.patch {
                    ui.monospace(patch);
                }
                if let Some(result) = &a.result {
                    ui.label(result);
                } else if a.revoked || !g.stage.open() {
                    ui.weak("Closed without a result");
                } else if a.waiting_for_input {
                    ui.weak("Waiting for input");
                } else {
                    ui.weak("In progress");
                }
            }
        });
    }
    ui.add_space(12.);
    action
}
