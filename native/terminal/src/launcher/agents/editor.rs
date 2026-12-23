//! One editor handles group creation, renaming and session title changes.
use crate::agent_group::paired::Target;
use eframe::egui;
use togle_native_terminal::ui::{
    Answer, Answers, Density, dialog,
    page::{ButtonStyle, Field, Words},
};
use togle_session::{GroupChange, SharedGroupChange};

pub(super) enum Subject {
    New,
    Group(String),
    Session(u64),
    Remove(String),
    Shared { target: Target, remove: bool },
}

pub(super) struct Editor {
    subject: Subject,
    name: String,
    pub version: u64,
    pub error: Option<String>,
    focus: bool,
}

pub(super) enum Dismiss {
    Save(GroupChange),
    Remote(Target, SharedGroupChange),
    Cancel,
}

impl Editor {
    pub fn new(subject: Subject, name: String, version: u64) -> Self {
        Self {
            subject,
            name,
            version,
            error: None,
            focus: true,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, saving: bool) -> Option<Dismiss> {
        let modal = dialog(
            ctx,
            egui::Id::new("native-agent-group-edit"),
            Density::Desktop,
            |ui| {
                let density = Density::Desktop;
                let (title, button) = match self.subject {
                    Subject::New => ("New group", "Create group"),
                    Subject::Group(_) | Subject::Shared { remove: false, .. } => {
                        ("Rename group", "Save")
                    }
                    Subject::Session(_) => ("Rename session", "Save"),
                    Subject::Remove(_) | Subject::Shared { remove: true, .. } => {
                        ("Remove group?", "Remove group")
                    }
                };
                Words::Title.show(ui, density, title);
                if let Subject::Shared { target, .. } = &self.subject {
                    Words::Small.show(ui, density, format!("On {}", target.host));
                }
                let mut enter = false;
                let optional = matches!(self.subject, Subject::Session(_))
                    || matches!(&self.subject,Subject::Group(key) if !key.starts_with("made:"));
                let remove = matches!(
                    self.subject,
                    Subject::Remove(_) | Subject::Shared { remove: true, .. }
                );
                if remove {
                    let text = format!(
                        "Sessions in “{}” will return to their original groups. All terminals keep running.",
                        self.name
                    );
                    Words::Body.show(ui, density, text);
                } else {
                    let session = matches!(self.subject, Subject::Session(_));
                    let (label, limit) = if session {
                        ("Session name", 120)
                    } else {
                        ("Group name", 60)
                    };
                    let input = ui
                        .add_enabled_ui(!saving, |ui| {
                            Field::line(label, "", limit).show(ui, density, &mut self.name)
                        })
                        .inner;
                    if std::mem::take(&mut self.focus) {
                        input.request_focus();
                    }
                    if optional {
                        Words::Small.show(ui, density, "Leave blank to use the original name.");
                    }
                    if session {
                        let note = "Devices that can see this session will also see its name.";
                        Words::Small.show(ui, density, note);
                    }
                    enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
                if let Some(error) = &self.error {
                    Words::Problem.show(ui, density, error);
                }
                if saving {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        Words::Note.show(ui, density, "Saving changes…");
                    });
                    return None;
                }
                let can_save = optional || !self.name.trim().is_empty();
                let style = if remove {
                    ButtonStyle::Danger
                } else {
                    ButtonStyle::Primary
                };
                let answers = Answers::new(button, style).enabled(can_save);
                let choice = answers.show(ui, density);
                if choice == Some(Answer::Cancel) {
                    return Some(Dismiss::Cancel);
                }
                if can_save && (enter || choice == Some(Answer::Confirm)) {
                    let name = self.name.clone();
                    return Some(Dismiss::Save(match &self.subject {
                        Subject::Shared { target, remove } => {
                            let member = target.group.member;
                            let change = if *remove {
                                SharedGroupChange::Remove { member }
                            } else {
                                SharedGroupChange::Rename { member, name }
                            };
                            return Some(Dismiss::Remote(target.clone(), change));
                        }
                        Subject::New => GroupChange::Make { name },
                        Subject::Group(group) => GroupChange::Rename {
                            group: group.clone(),
                            name,
                        },
                        Subject::Session(session) => GroupChange::Title {
                            session: *session,
                            name,
                        },
                        Subject::Remove(group) => GroupChange::Remove {
                            group: group.clone(),
                        },
                    }));
                }
                None
            },
        );
        if !saving && modal.should_close() {
            Some(Dismiss::Cancel)
        } else {
            modal.inner
        }
    }
}
