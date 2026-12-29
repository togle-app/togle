//! One local sheet. Editing and suggesting are private until Save. Starting a
//! goal is a separate action with a stable retry ID.
use super::{Panel, Press, Request};
use egui::{Context, Id, Ui};
use togle_session::teams::{Candidate, Member, Mode, Setup, Stage, Team};

#[derive(Default)]
pub(super) struct Editor {
    team: Team,
    brief: String,
    goal: String,
    operation: String,
    automatic: bool,
    unresolved: Vec<String>,
    saving: Option<Team>,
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
            _ => ("Contributor", 1),
        };
        let part = Member {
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
    } else if c.attached && c.enabled {
        "Automatic when idle"
    } else if matches!(
        c.provider,
        togle_session::Provider::Codex | togle_session::Provider::Claude
    ) {
        "Manual pickup. Enable and Continue on a supported version for automatic turns."
    } else {
        "Manual pickup with check_messages"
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
        let (members, issues) = suggest(&self.brief, choices);
        if !members.is_empty() {
            self.team.members = members
        }
        self.unresolved = issues;
        if let Some(goal) = self
            .brief
            .trim()
            .split('.')
            .next()
            .and_then(|s| s.strip_prefix("Create a team to "))
            .filter(|g| !g.is_empty())
        {
            if self.goal.is_empty() {
                self.goal = format!("{goal}.")
            }
            if self.team.name == "New team" {
                self.team.name = goal.into();
            }
        }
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

    fn sheet(&mut self, ui: &mut Ui, session: u64, setup: &Setup) -> Option<Request> {
        if self.team.id.is_empty() {
            self.new_team(session)
        }
        if let Some(ref proposal) = self.saving
            && let Some(t) = setup.teams.iter().find(|t| {
                t.id == proposal.id
                    && t.revision == proposal.revision + 1
                    && t.members == proposal.members
                    && t.name == proposal.name
            })
        {
            self.team = t.clone();
            self.saving = None;
            self.automatic = false;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("New team").clicked() {
                self.new_team(session)
            }
            for t in &setup.teams {
                if ui.selectable_label(t.id == self.team.id, &t.name).clicked() {
                    self.load(t.clone())
                }
            }
        });
        ui.separator();
        if self.team.revision == 0 {
            ui.label("Describe the team");
            ui.add(
                egui::TextEdit::multiline(&mut self.brief)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Who leads, reviews and implements?"),
            );
            if ui.button("Suggest members").clicked() {
                self.plan(&setup.candidates);
            }
            if !self.unresolved.is_empty() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "Choose manually or revise the brief. {}",
                        self.unresolved.join(", ")
                    ),
                );
                let mut selected = None;
                for (i, issue) in self.unresolved.iter().enumerate() {
                    if let Some(alias) = issue.strip_suffix(" (ambiguous)") {
                        for c in &setup.candidates {
                            if self.team.member(c.session).is_none()
                                && format!(" {} ", words(&c.title))
                                    .contains(&format!(" {} ", words(alias)))
                                && ui
                                    .button(format!(
                                        "Use {}  /  {}  /  #{}",
                                        c.title,
                                        c.account.as_deref().unwrap_or("Account unavailable"),
                                        c.session
                                    ))
                                    .clicked()
                            {
                                selected = Some((i, c));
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
        }
        ui.label("Team name");
        ui.text_edit_singleline(&mut self.team.name);
        ui.small("Level 0 is highest. Assign work to larger numbers only. Peers can discuss. The first member at the highest rank answers.");
        let mut first = None;
        let mut remove = None;
        let lead = self.team.leader().map(|m| m.session);
        for (i, m) in self.team.members.iter_mut().enumerate() {
            let c = setup.candidates.iter().find(|c| c.session == m.session);
            ui.push_id(m.session, |ui| {
                ui.separator();
                if let Some(c) = c {
                    ui.strong(format!(
                        "{}  #{}  /  {}  /  {}",
                        c.title,
                        c.session,
                        c.provider.label(),
                        c.account.as_deref().unwrap_or("Account unavailable")
                    ));
                    ui.small(state(c));
                } else {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Session #{} unavailable", m.session),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if Some(m.session) == lead {
                        ui.strong("Default responder");
                    } else if ui.button("Make lead").clicked() {
                        first = Some(i)
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(i)
                    }
                });
                egui::CollapsingHeader::new(format!(
                    "{}   /   Level {}   /   {}",
                    m.role,
                    m.level,
                    mode_name(&m.mode)
                ))
                .id_salt("role")
                .show(ui, |ui| edit_member(ui, m));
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
        if self.team.members.len() < 6 {
            egui::ComboBox::from_id_salt("add")
                .selected_text("Add a session")
                .show_ui(ui, |ui| {
                    for c in &setup.candidates {
                        if self.team.member(c.session).is_none()
                            && ui
                                .button(format!(
                                    "{}  #{}  /  {}",
                                    c.title,
                                    c.session,
                                    c.account.as_deref().unwrap_or("Account unavailable")
                                ))
                                .clicked()
                        {
                            self.team.members.push(member(
                                c.session,
                                "Contributor",
                                1,
                                "Complete your assigned part",
                            ));
                        }
                    }
                });
        }
        ui.separator();
        ui.small("Preferences travel with the role. Existing terminals keep their current model and effort.");
        ui.checkbox(
            &mut self.automatic,
            "Enable automatic pickup for eligible local Codex and Claude Code sessions",
        );
        ui.small("This applies to all messages in those sessions. Starting a turn may use account allowance. No sessions restart here. Pause individually in Agent messages.");
        let saved = setup.teams.iter().find(|t| t.id == self.team.id);
        let changed = saved != Some(&self.team);
        let duplicate = setup
            .teams
            .iter()
            .find(|t| t.id != self.team.id && self.team.same_roster(t));
        if let Some(t) = duplicate {
            if ui
                .button(format!("Open existing team {}", t.name))
                .clicked()
            {
                self.load(t.clone())
            }
            return None;
        }
        let ready = self.team.members.len() >= 2
            && self.unresolved.is_empty()
            && self.team.member(session).is_some();
        if self.team.member(session).is_none() {
            ui.label("Include the current session to manage this team here.");
        }
        if let Some(lead) = self
            .team
            .leader()
            .and_then(|m| setup.candidates.iter().find(|c| c.session == m.session))
        {
            ui.label(format!("Send goal to {}  /  #{}", lead.title, lead.session));
        }
        if changed || self.automatic {
            if self.team.revision != 0 {
                ui.small("Changing roles, members or rank order cancels active work.");
            }
            if ui
                .add_enabled(
                    ready,
                    egui::Button::new(if self.team.revision == 0 {
                        "Create team"
                    } else {
                        "Save changes"
                    }),
                )
                .clicked()
            {
                for m in &mut self.team.members {
                    if let Some(c) = setup.candidates.iter().find(|c| c.session == m.session) {
                        m.address = c.address.clone();
                    }
                }
                self.saving = Some(self.team.clone());
                return Some(Request::SaveTeam {
                    team: self.team.clone(),
                    automatic: self.automatic,
                });
            }
        }
        ui.separator();
        ui.strong("Goal");
        for g in setup
            .goals
            .iter()
            .filter(|g| g.team == self.team.id)
            .take(3)
        {
            let status = match g.stage {
                Stage::Pending => "Waiting for pickup",
                Stage::Signalled => "Wake attempted. Check messages manually if needed.",
                Stage::Offered => "Unconfirmed. Recover by ID with goal_status.",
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
            ui.small(format!("{status}  /  {}", g.id));
            if g.stage.open() && ui.button("Cancel goal").clicked() {
                return Some(Request::CancelGoal { id: g.id.clone() });
            }
            if g.id == self.operation {
                self.operation = unique("goal");
                self.goal.clear();
            }
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.goal)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .hint_text("Creating a team sends no work. Write a goal for the lead."),
        );
        let active = setup
            .goals
            .iter()
            .any(|g| g.team == self.team.id && g.stage.open());
        if ui
            .add_enabled(
                !changed && !active && ready && !self.goal.trim().is_empty(),
                egui::Button::new("Send goal"),
            )
            .clicked()
        {
            return Some(Request::StartGoal {
                team: self.team.id.clone(),
                revision: self.team.revision,
                id: self.operation.clone(),
                text: self.goal.clone(),
            });
        }
        None
    }
}

pub(super) fn show(ctx: &Context, session: u64, page: Panel<'_>) -> Vec<Press> {
    let mut actions = Vec::new();
    let size = ctx.content_rect().size();
    egui::Modal::new(Id::new(("teams", session))).show(ctx, |ui| {
        ui.set_width((size.x - 56.0).clamp(180.0, 560.0));
        ui.horizontal(|ui| {
            ui.heading("Teams");
            if ui.button("Back to messages").clicked() {
                actions.push(Press::Back)
            }
        });
        if let Some(error) = page.problem {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        if let Some(view) = page.view {
            if view.setup.checking_paired {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking paired computers...");
                });
            }
            egui::ScrollArea::vertical()
                .max_height((size.y - 148.0).max(120.0))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!page.busy, |ui| {
                        if let Some(request) = page.selection.editor.sheet(ui, session, &view.setup)
                        {
                            actions.push(Press::Request(request));
                        }
                    });
                });
        } else {
            ui.spinner();
        }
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
