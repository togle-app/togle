//! The editor keeps the roster and the goal local until a person chooses a save or start action.
mod actions;
#[cfg(test)]
mod checks;
pub(super) mod room;
use super::{Panel, Press, Request};
use actions::Saving;
use egui::{Context, Id, Ui};
use togle_session::teams::{Candidate, Member, Mode, Setup, Stage, Team};

#[derive(Default)]
pub(super) struct Editor {
    team: Team,
    brief: String,
    suggested_from: Option<String>,
    goal: String,
    operation: String,
    unresolved: Vec<String>,
    saving: Option<Saving>,
    reviewing: bool,
    notice: Option<String>,
}

fn unique(kind: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{kind}-{at:x}-{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn member(id: u64, role: &str, level: u8, work: &str) -> Member {
    Member {
        address: None,
        session: id,
        role: role.into(),
        level,
        prompt: format!(
            "{work}. Stay within the assigned goal. Report results and ask the lead about blockers."
        ),
        mode: Mode::Automatic,
    }
}

fn words(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// Match whole words only. A unique short name is still a suggestion.
// Never pick an arbitrary session when two titles match.
fn suggest(brief: &str, choices: &[Candidate]) -> (Vec<Member>, Vec<String>) {
    let mut members = Vec::new();
    let mut unresolved = Vec::new();
    let mut clauses = brief
        .split(['.', ',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .peekable();
    while let Some(clause) = clauses.next() {
        if clause.to_lowercase().starts_with("create a team ") && clauses.peek().is_some() {
            continue;
        }
        let clause = clause.strip_prefix("and ").unwrap_or(clause);
        let Some((at, verb)) = [
            " leads",
            " reviews",
            " implements",
            " handles",
            " coordinates",
            " tests",
            " designs",
            " writes",
            " builds",
            " manages",
        ]
        .iter()
        .filter_map(|&v| clause.to_lowercase().find(v).map(|i| (i, v)))
        .min_by_key(|(i, _)| *i) else {
            unresolved.push(clause.to_owned());
            continue;
        };
        let Some(alias) = clause.get(..at) else {
            unresolved.push(clause.into());
            continue;
        };
        let lookup = words(alias);
        let matches: Vec<_> = choices
            .iter()
            .filter(|c| {
                !lookup.is_empty()
                    && format!(" {} ", words(&c.title)).contains(&format!(" {lookup} "))
            })
            .collect();
        let [choice] = matches.as_slice() else {
            unresolved.push(format!(
                "{} ({})",
                alias,
                if matches.is_empty() {
                    "unavailable"
                } else {
                    "ambiguous"
                }
            ));
            continue;
        };
        if members.iter().any(|m: &Member| m.session == choice.session) || members.len() == 6 {
            unresolved.push(alias.into());
            continue;
        }
        let (role, level) = match verb {
            " leads" | " coordinates" => ("Lead", 0),
            " reviews" => ("Reviewer", 0),
            " implements" => ("Application", 1),
            " handles" if clause.contains("backend") => ("Backend", 1),
            _ if clause.to_lowercase().contains("rendering")
                || clause.to_lowercase().contains("performance") =>
            {
                ("Performance", 1)
            }
            _ => ("Contributor", 1),
        };
        let part = Member {
            address: choice.address.clone(),
            prompt: clause.to_owned(),
            ..member(choice.session, role, level, clause)
        };
        if role == "Lead" {
            members.insert(0, part)
        } else {
            members.push(part)
        }
    }
    (members, unresolved)
}

fn state(c: &Candidate) -> &'static str {
    if c.address.is_some() {
        "Paired worker. Access is checked again on pickup."
    } else if !c.running {
        "Stopped. Continue this session to receive work."
    } else if !c.tools {
        "Setup needed. Waiting for messaging tools to connect."
    } else if !c.enabled {
        "Automatic pickup paused in Agent messages"
    } else if c.attached {
        "Automatic when idle"
    } else {
        "Connected. This session can read messages on its next turn."
    }
}

fn mode_name(m: &Mode) -> &'static str {
    match m {
        Mode::Automatic => "Automatic",
        Mode::Fast => "Fast",
        Mode::Balanced => "Balanced",
        Mode::Thorough => "Thorough",
        Mode::Manual { .. } => "Manual",
    }
}

fn edit_member(ui: &mut Ui, m: &mut Member) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Role");
        ui.add(egui::TextEdit::singleline(&mut m.role).desired_width(175.0));
        ui.label("Level");
        ui.add(egui::DragValue::new(&mut m.level).range(0..=99));
    });
    ui.label("Role instructions");
    ui.add(
        egui::TextEdit::multiline(&mut m.prompt)
            .desired_width(f32::INFINITY)
            .desired_rows(2),
    );
    egui::ComboBox::from_label("Model preference")
        .selected_text(mode_name(&m.mode))
        .show_ui(ui, |ui| {
            for choice in [
                Mode::Automatic,
                Mode::Fast,
                Mode::Balanced,
                Mode::Thorough,
                Mode::Manual {
                    model: String::new(),
                    effort: String::new(),
                },
            ] {
                let label = mode_name(&choice);
                if ui
                    .selectable_label(mode_name(&m.mode) == label, label)
                    .clicked()
                    && mode_name(&m.mode) != label
                {
                    m.mode = choice;
                }
            }
        });
    if let Mode::Manual { model, effort } = &mut m.mode {
        ui.horizontal_wrapped(|ui| {
            ui.label("Model");
            ui.add(egui::TextEdit::singleline(model).desired_width(145.0));
            ui.label("Effort");
            ui.add(egui::TextEdit::singleline(effort).desired_width(90.0));
        });
    }
}

impl Editor {
    fn load(&mut self, team: Team) {
        *self = Self {
            reviewing: team.revision > 0,
            team,
            operation: unique("goal"),
            ..Self::default()
        }
    }
    fn new_team(&mut self, session: u64) {
        self.load(Team {
            id: unique("team"),
            name: "New team".into(),
            members: vec![member(
                session,
                "Lead",
                0,
                "Coordinate the team and give the final answer",
            )],
            revision: 0,
        })
    }
    fn plan(&mut self, choices: &[Candidate]) {
        let brief = self.brief.trim();
        let same_request = self.suggested_from.as_deref() == Some(brief);
        let defaults = |s: &str| {
            let prefix = "Create a team to ";
            let request = s.split('.').next().unwrap_or_default();
            if request
                .get(..prefix.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
                && let Some(g) = request
                    .get(prefix.len()..)
                    .map(str::trim)
                    .filter(|g| !g.is_empty())
            {
                (g.chars().take(100).collect::<String>(), format!("{g}."))
            } else {
                ("New team".to_owned(), s.to_owned())
            }
        };
        let (old_name, old_goal) = defaults(self.suggested_from.as_deref().unwrap_or(""));
        let (name, goal) = defaults(brief);
        if self.team.name == old_name {
            self.team.name = name;
        }
        if self.goal == old_goal {
            self.goal = goal;
        }
        // Editing a request must never silently keep a prior set of recipients.
        let (members, issues) = suggest(brief, choices);
        if !same_request || !issues.is_empty() || !self.unresolved.is_empty() {
            self.team.members = members;
            self.unresolved = issues;
        }
        self.suggested_from = Some(brief.to_owned());
    }

    fn resolve(&mut self, choice: &Candidate, issue: usize) {
        if self.team.members.len() >= 6 || self.team.member(choice.session).is_some() {
            return;
        }
        let (members, _) = suggest(&self.brief, std::slice::from_ref(choice));
        if let Some(m) = members.into_iter().find(|m| m.session == choice.session) {
            if m.role == "Lead" {
                self.team.members.insert(0, m)
            } else {
                self.team.members.push(m)
            }
            self.unresolved.remove(issue);
        }
    }

    fn choose_team(&mut self, ui: &mut Ui, session: u64, setup: &Setup) {
        if setup.teams.is_empty() {
            return;
        }
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("saved-teams")
                .selected_text(if self.team.revision == 0 {
                    "Saved teams"
                } else {
                    &self.team.name
                })
                .width((ui.available_width() - 108.).clamp(90., 360.))
                .show_ui(ui, |ui| {
                    for t in &setup.teams {
                        ui.push_id(&t.id, |ui| {
                            if ui.selectable_label(t.id == self.team.id, &t.name).clicked() {
                                pick = Some(t.clone())
                            }
                        });
                    }
                });
            if self.team.revision > 0 && ui.button("New team").clicked() {
                self.new_team(session)
            }
        });
        if let Some(t) = pick {
            self.load(t)
        }
        ui.add_space(5.);
    }

    fn description(&mut self, ui: &mut Ui) {
        let question = ui.strong("What should this team do?");
        ui.add_space(3.);
        ui.add(
            egui::TextEdit::multiline(&mut self.brief)
                .id_salt("team-brief")
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text("Describe the goal and who should lead, review or build it."),
        )
        .labelled_by(question.id);
        ui.add_space(5.);
        ui.label("Use session names. You can change every suggestion before starting.");
        if self.suggested_from.is_some() {
            ui.weak("Changing the request replaces the suggested members and roles.");
        } else {
            ui.weak("Example · Create a team to fix checkout. Alex leads. Sam reviews. Jo implements the fix.");
        }
    }

    fn issues(&mut self, ui: &mut Ui, setup: &Setup) {
        if self.unresolved.is_empty() {
            return;
        }
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "Check these names or edit your request. {}",
                self.unresolved.join(", ")
            ),
        );
        let mut selected = None;
        for (i, issue) in self.unresolved.iter().enumerate() {
            if let Some(alias) = issue.strip_suffix(" (ambiguous)") {
                for c in &setup.candidates {
                    if self.team.member(c.session).is_none()
                        && format!(" {} ", words(&c.title)).contains(&format!(" {} ", words(alias)))
                        && ui
                            .button(format!(
                                "Use {} · {} · #{}",
                                c.title,
                                c.account.as_deref().unwrap_or("Account unavailable"),
                                c.session
                            ))
                            .clicked()
                    {
                        selected = Some((i, c))
                    }
                }
            }
        }
        if let Some((i, c)) = selected {
            self.resolve(c, i)
        }
        if ui.button("Continue with selected members only").clicked() {
            self.unresolved.clear()
        }
    }

    fn roster(&mut self, ui: &mut Ui, setup: &Setup) {
        let mut first = None;
        let mut remove = None;
        let lead = self.team.leader().map(|m| m.session);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Agents · {}", self.team.members.len()));
            if self.team.members.len() < 6 {
                egui::ComboBox::from_id_salt("add")
                    .selected_text("Add a session")
                    .show_ui(ui, |ui| {
                        for c in &setup.candidates {
                            if self.team.member(c.session).is_none()
                                && ui
                                    .button(format!(
                                        "{} · {} · {}  #{}",
                                        c.title,
                                        c.provider.label(),
                                        c.account.as_deref().unwrap_or("Account unavailable"),
                                        c.session
                                    ))
                                    .clicked()
                            {
                                let mut part = member(
                                    c.session,
                                    "Contributor",
                                    1,
                                    "Complete your assigned part",
                                );
                                part.address = c.address.clone();
                                self.team.members.push(part);
                            }
                        }
                    });
            }
        });
        ui.small("Level 0 is highest. Agents can assign to higher numbers. Peers can discuss.");
        for (i, m) in self.team.members.iter_mut().enumerate() {
            let c = setup.candidates.iter().find(|c| c.session == m.session);
            ui.push_id(m.session,|ui|{
                ui.separator();
                let who=c.map(|c|c.title.clone()).unwrap_or_else(||format!("Unavailable session #{}",m.session));
                let label=if let Some(c)=c{
                    let account=c.account.as_deref().unwrap_or("Account unavailable");
                    format!("{}  ·  {}  ·  Level {}  ·  {}  ·  {}",who,m.role,m.level,c.provider.label(),account)
                }else{who};
                let expanded=egui::CollapsingHeader::new(label)
                    .id_salt("role")
                    .show(ui,|ui|{
                        ui.horizontal_wrapped(|ui|{
                            if Some(m.session)==lead {ui.strong("Lead");}
                            else if ui.button("Make lead").clicked(){first=Some(i)}
                            if ui.button("Remove").clicked(){remove=Some(i)}
                            ui.small(format!("Session #{}",m.session));
                        });
                        edit_member(ui,m);
                        ui.small("Model preferences apply to this role. A running session keeps its current settings.");
                    });
                if let Some(c)=c{
                    if !c.running||!c.tools||!c.enabled{
                        ui.colored_label(ui.visuals().warn_fg_color,state(c));
                    }else if expanded.fully_open()||c.address.is_some(){ui.small(state(c));}
                }
            });
        }
        if let Some(i) = remove {
            self.team.members.remove(i);
        }
        if let Some(i) = first {
            let mut m = self.team.members.remove(i);
            m.level = 0;
            self.team.members.insert(0, m);
        }
        ui.add_space(5.);
        ui.small("Open an agent to edit its role, instructions, level, model and effort.");
    }

    fn history(&self, ui: &mut Ui, setup: &Setup) -> Option<Request> {
        for g in setup
            .goals
            .iter()
            .filter(|g| g.team == self.team.id)
            .take(3)
        {
            let status = match g.stage {
                Stage::Pending => "Waiting for pickup",
                Stage::Signalled => "Waiting for the lead to read your goal",
                Stage::Offered => "Waiting for the lead to confirm",
                Stage::Confirmed => "In progress",
                Stage::Finished => "Finished",
                Stage::Cancelled => "Cancelled",
            };
            ui.label(&g.text);
            if let Some(summary) = &g.summary {
                ui.strong("Lead answer");
                ui.label(summary);
            }
            if !g.activity.is_empty() {
                egui::CollapsingHeader::new(format!("Team activity ({})", g.activity.len()))
                    .id_salt(("goal-activity", &g.id))
                    .show(ui, |ui| {
                        for row in &g.activity {
                            ui.strong(format!("{}  /  {}", row.role, row.worker));
                            ui.label(&row.task);
                            if let Some(diff) = &row.patch {
                                ui.small("Proposed patch to the supplied sample");
                                ui.monospace(diff);
                            }
                            if let Some(result) = &row.result {
                                ui.label(result);
                            } else if row.revoked || !g.stage.open() {
                                ui.small("Closed without a result");
                            } else if row.waiting_for_input {
                                ui.small("Waiting for the worker's prompt to clear");
                            } else {
                                ui.small("Waiting for a result");
                            }
                        }
                    });
            }
            ui.small(status).on_hover_text(&g.id);
            if g.stage.open() && ui.button("Cancel goal").clicked() {
                return Some(Request::CancelGoal { id: g.id.clone() });
            }
        }
        None
    }

    fn body(&mut self, ui: &mut Ui, session: u64, setup: &Setup) -> Option<Request> {
        self.choose_team(ui, session, setup);
        if !self.reviewing {
            self.description(ui);
            return None;
        }
        let active = self.active(setup);
        if active {
            let request = self.history(ui, setup);
            ui.separator();
            ui.strong(&self.team.name);
            ui.add_enabled_ui(false, |ui| self.roster(ui, setup));
            return request;
        }
        if self.team.revision == 0 && !self.brief.trim().is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Review team");
                if ui.button("Edit request").clicked() {
                    self.reviewing = false;
                    self.notice = None
                }
            });
        }
        self.issues(ui, setup);
        ui.add_space(2.);
        let name = ui.label("Team name");
        ui.add(
            egui::TextEdit::singleline(&mut self.team.name)
                .desired_width(f32::INFINITY)
                .hint_text("Name this team"),
        )
        .labelled_by(name.id);
        let goal = ui.label("Goal for the lead");
        ui.add(
            egui::TextEdit::multiline(&mut self.goal)
                .id_salt("team-goal")
                .desired_width(f32::INFINITY)
                .desired_rows(2)
                .hint_text("What should the team accomplish?"),
        )
        .labelled_by(goal.id);
        ui.add_space(5.);
        self.roster(ui, setup);
        if self.team.revision != 0 && setup.goals.iter().any(|g| g.team == self.team.id) {
            ui.separator();
            ui.strong("Recent goals");
            return self.history(ui, setup);
        }
        None
    }

    fn footer(
        &mut self,
        ui: &mut Ui,
        session: u64,
        setup: &Setup,
        problem: Option<&str>,
    ) -> Option<Request> {
        let mut result = None;
        let current = setup.teams.iter().find(|t| t.id == self.team.id);
        let changed = current != Some(&self.team);
        let active = self.active(setup);
        let duplicate = self.matching(setup);
        let ready = self.roster_problem(session, setup);
        let blocked = self.launch_problem(setup);
        let info = if !self.reviewing {
            "Review the agents before starting.".into()
        } else if active {
            "A goal is in progress.".into()
        } else if let Some(t) = duplicate {
            format!("These agents already work in {}.", t.name)
        } else if let Some(issue) = &ready {
            issue.clone()
        } else if let Some(issue) = &blocked {
            issue.clone()
        } else if self.team.revision > 0 && changed {
            "Save these changes before sending a goal.".into()
        } else if let Some(lead) = self
            .team
            .leader()
            .and_then(|m| setup.candidates.iter().find(|c| c.session == m.session))
        {
            format!("{} will lead. Work uses your agents’ accounts.", lead.title)
        } else {
            "Choose a lead.".into()
        };
        let message = problem.or(self.notice.as_deref()).unwrap_or(&info);
        let color = if problem.is_some()
            || self.reviewing
                && !active
                && (ready.is_some() || blocked.is_some() && !self.goal.is_empty())
        {
            ui.visuals().warn_fg_color
        } else {
            ui.visuals().weak_text_color()
        };
        ui.add(egui::Label::new(egui::RichText::new(message).color(color)).truncate())
            .on_hover_text(message);
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            let primary = |ui: &mut Ui, enabled: bool, label: &str| {
                let b = egui::Button::new(
                    egui::RichText::new(label)
                        .strong()
                        .color(egui::Color32::WHITE),
                )
                .fill(egui::Color32::from_rgb(69, 80, 204))
                .min_size(egui::vec2(100., 32.));
                ui.add_enabled(enabled, b).clicked()
            };
            if !self.reviewing {
                if primary(ui, !self.brief.trim().is_empty(), "Review team") {
                    self.plan(&setup.candidates);
                    self.reviewing = true;
                }
                if self.suggested_from.is_none() && ui.button("Choose manually").clicked() {
                    self.reviewing = true;
                    if self.goal.is_empty() {
                        self.goal = self.brief.trim().to_string()
                    }
                }
            } else if active {
                ui.small("You can change the team after the goal ends.");
            } else if let Some(t) = duplicate {
                if primary(ui, true, "Open existing team") {
                    let goal = std::mem::take(&mut self.goal);
                    self.load(t.clone());
                    self.goal = goal;
                }
            } else if self.team.revision == 0 {
                if primary(ui, ready.is_none() && blocked.is_none(), "Start team") {
                    result = self.save(setup, session, true)
                }
                if ui
                    .add_enabled(ready.is_none(), egui::Button::new("Save without sending"))
                    .clicked()
                {
                    result = self.save(setup, session, false)
                }
            } else if changed {
                if primary(ui, ready.is_none(), "Save changes") {
                    result = self.save(setup, session, false)
                }
                if let Some(t) = current
                    && ui.button("Reload saved team").clicked()
                {
                    let goal = std::mem::take(&mut self.goal);
                    self.load(t.clone());
                    self.goal = goal;
                }
            } else if primary(ui, ready.is_none() && blocked.is_none(), "Send goal") {
                result = self.send(setup, session)
            }
        });
        result
    }
}

// The host briefly clears the view while refreshing a write. Size the sheet
// from the window on every frame, including a frame with only the spinner.
// The main action never scrolls with the list of agents or the goal history.
pub(super) fn show(ctx: &Context, session: u64, page: Panel<'_>) -> Vec<Press> {
    let mut actions = Vec::new();
    let size = ctx.content_rect().size();
    let editor = &mut page.selection.editor;
    if editor.team.id.is_empty() {
        editor.new_team(session)
    }
    if page.problem.is_some()
        && let Some(saving) = editor.saving.as_mut()
    {
        saving.start = None
    }
    let tail = if !page.busy {
        page.view
            .and_then(|view| editor.refreshed(&view.setup, session, page.problem.is_some()))
    } else {
        None
    };
    let busy = page.busy || tail.is_some();
    if let Some(request) = tail {
        actions.push(Press::Request(request))
    }
    egui::Modal::new(Id::new(("teams", session))).show(ctx, |ui| {
        let height = (size.y - 76.).clamp(182., if editor.reviewing { 644. } else { 340. });
        let width = (size.x - 48.).clamp(190., 660.);
        ui.set_width(width);
        ui.set_height(height);
        ui.spacing_mut().item_spacing = egui::vec2(8., 5.);
        ui.spacing_mut().button_padding = egui::vec2(9., 5.);
        ui.horizontal(|ui| {
            ui.heading("Teams");
            if ui
                .add_enabled(!busy, egui::Button::new("Back to messages"))
                .clicked()
            {
                actions.push(Press::Back)
            }
            if busy || page.view.is_none() {
                ui.spinner();
            }
        });
        ui.separator();
        let Some(view) = page.view else {
            ui.weak(page.problem.unwrap_or("Loading your team…"));
            return;
        };
        let setup = &view.setup;
        let reserve = if width < 300. { 129. } else { 94. };
        let body = (ui.available_height() - reserve).max(36.);
        let area = egui::ScrollArea::vertical()
            .id_salt((
                "roster",
                &editor.team.id,
                editor.reviewing,
                editor.active(setup),
            ))
            .min_scrolled_height(body)
            .max_height(body)
            .auto_shrink([false, false]);
        ui.add_enabled_ui(!busy, |ui| {
            area.show(ui, |ui| {
                if setup.checking_paired {
                    ui.small("Checking paired computers…");
                }
                if let Some(problem) = page.problem {
                    ui.colored_label(ui.visuals().warn_fg_color, problem);
                }
                if let Some(request) = editor.body(ui, session, setup) {
                    actions.push(Press::Request(request))
                }
            });
            ui.separator();
            if let Some(request) = editor.footer(ui, session, setup, page.problem) {
                actions.push(Press::Request(request))
            }
        });
    });
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_require_one_real_session_per_name() {
        let brief = "Create a team to improve Togle. Market & Design leads, Design Reviewer reviews, Togle Opensource implements the application, and Stu handles backend services.";
        let mut choices: Vec<_> = [
            "Market & Design",
            "Design Reviewer",
            "Togle Opensource - Continue",
            "Togle Stu - Delivery",
        ]
        .iter()
        .enumerate()
        .map(|(i, title)| Candidate {
            address: None,
            session: i as u64 + 10,
            title: title.to_string(),
            account: None,
            provider: togle_session::Provider::Codex,
            running: true,
            tools: true,
            enabled: false,
            attached: false,
        })
        .collect();
        let (members, issues) = suggest(brief, &choices);
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(
            members
                .iter()
                .map(|m| (m.session, m.level))
                .collect::<Vec<_>>(),
            [(10, 0), (11, 0), (12, 1), (13, 1)]
        );
        let mut second = choices[3].clone();
        second.session = 30;
        choices.push(second);
        let (members, issues) = suggest(brief, &choices);
        assert_eq!(members.len(), 3);
        assert_eq!(issues, ["Stu (ambiguous)"]);
        choices[3].account = Some("Personal".into());
        choices[4].account = Some("Work".into());
        let mut editor = Editor::default();
        editor.new_team(10);
        editor.brief = brief.into();
        editor.plan(&choices);
        assert_eq!(editor.team.members.len(), 3);
        assert_eq!(editor.goal, "improve Togle.");
        editor.resolve(&choices[4], 0);
        assert_eq!(editor.team.leader().unwrap().session, 10);
        assert!(editor.unresolved.is_empty());
        assert!(editor.team.member(13).is_none());
        assert_eq!(editor.team.member(30).unwrap().role, "Backend");
        choices.truncate(2);
        assert_eq!(suggest(brief, &choices).1.len(), 2);
    }
}
