//! One editor handles making, renaming and removing a group and the name of a
//! session.
use crate::agent_group::paired::Target;
use eframe::egui::Context;
use togle_native_terminal::pages::tree::ask::{self, Answer, Ask};
use togle_session::{GroupChange, SharedGroupChange};

#[derive(Debug)]
pub(super) enum Subject {
    /// A new group. It can take a session right away.
    New {
        takes: Option<u64>,
    },
    Group(String),
    Session(u64),
    Remove(String),
    Shared {
        target: Target,
        remove: bool,
    },
}

pub(super) struct Editor {
    subject: Subject,
    /// The name of the group before.
    old: String,
    name: String,
    pub version: u64,
    pub error: Option<String>,
    /// The change from here that is on its way on this computer.
    pub saves: Option<u64>,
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
            old: name.clone(),
            name,
            version,
            error: None,
            saves: None,
        }
    }

    /// The session that the new group takes.
    pub fn takes(&self) -> Option<u64> {
        match self.subject {
            Subject::New { takes } => takes,
            _ => None,
        }
    }

    fn removes(&self) -> bool {
        matches!(
            self.subject,
            Subject::Remove(_) | Subject::Shared { remove: true, .. }
        )
    }

    /// Without a name of its own it is called what it was called before.
    fn optional(&self) -> bool {
        match &self.subject {
            Subject::Session(_) => true,
            Subject::Group(key) => !key.starts_with("made:"),
            _ => false,
        }
    }

    fn page(&self, saving: bool) -> Ask {
        let removes = self.removes();
        let session = matches!(self.subject, Subject::Session(_));
        let title = match &self.subject {
            _ if removes => "Remove group?",
            Subject::New { .. } => "New group",
            Subject::Session(_) => "Rename session",
            _ => "Rename group",
        };
        let yes = match &self.subject {
            _ if saving => "Saving…",
            _ if removes => "Remove group",
            Subject::New { .. } => "Create group",
            _ => "Save",
        };
        let mut words = Vec::new();
        if removes {
            words.push(format!(
                "Sessions in “{}” will return to their original groups. All terminals keep running.",
                self.old
            ));
        }
        if self.optional() {
            words.push("Leave blank to use the original name.".into());
        }
        if session {
            words.push("Devices that can see this session will also see its name.".into());
        }
        if let Subject::Shared { target, .. } = &self.subject {
            words.push(format!("This changes the group on {}.", target.host));
        }
        let field = if session {
            "Session name"
        } else {
            "Group name"
        };
        let named = self.optional() || !self.name.trim().is_empty();
        Ask {
            title: title.into(),
            words: words.join(" "),
            field: (!removes).then(|| (field.to_owned(), self.name.clone())),
            yes: yes.into(),
            danger: removes,
            ready: !saving && (removes || named),
            problem: self.error.clone(),
        }
    }

    /// `far` says that a change is on its way to another computer.
    pub fn show(&mut self, ctx: &Context, far: bool) -> Option<Dismiss> {
        let saving = far || self.saves.is_some();
        let mut page = self.page(saving);
        let answer = ask::show(ctx, &mut page);
        if let Some((_, name)) = page.field
            && !saving
        {
            let session = matches!(self.subject, Subject::Session(_));
            let most = if session { 120 } else { 60 };
            self.name = name.chars().take(most).collect();
        }
        match answer? {
            Answer::Yes => (!saving).then(|| self.change()),
            // A change on this computer goes on without the dialog.
            Answer::Close => (!far).then_some(Dismiss::Cancel),
        }
    }

    fn change(&self) -> Dismiss {
        let name = self.name.clone();
        Dismiss::Save(match &self.subject {
            Subject::Shared { target, remove } => {
                let member = target.group.member;
                let change = if *remove {
                    SharedGroupChange::Remove { member }
                } else {
                    SharedGroupChange::Rename { member, name }
                };
                return Dismiss::Remote(target.clone(), change);
            }
            Subject::New { .. } => GroupChange::Make { name },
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
        })
    }
}
