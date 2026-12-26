//! What a line with a slash does in the main conversation. Everything that a
//! command prepares waits for someone who looks at it first.
use super::{
    Client, Destination, Errand, Geni, Thing,
    assistant::{self, Command, Listed, Names, Source},
    dialogs::{Kind, Skill},
    panel::Surroundings,
};
use crate::services::Reader;
use eframe::egui::{
    Context,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use togle_session::{
    Action, Reply, Service,
    geni_workspace::Target,
    skills::{SkillCommand, SkillResult},
};

/// The agent that someone means. The one with Geni's own profile comes before
/// the others.
fn named<'a>(readers: &'a [Reader], source: &Source, own: Option<&str>) -> Option<&'a Reader> {
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let mut fits = readers.iter().filter(|reader| {
        let account = source.account.is_empty() || same(&reader.account, &source.account);
        let there = |host: &String| same(host, &reader.host);
        reader.service == source.service && account && source.computer.iter().all(there)
    });
    let first = fits.next()?;
    let is_own = |reader: &&Reader| own.is_some() && reader.profile.as_deref() == own;
    let own = std::iter::once(first).chain(fits).find(is_own);
    own.or(Some(first))
}

/// Where words come from.
pub(super) enum Origin {
    /// They stand in the box.
    Box,
    /// Something else asks them. This is what they are about.
    Elsewhere(Option<String>),
}

/// Words with the name of a saved skill that can stand for a command. Its
/// computer still has to say what the whole of it is.
pub(super) struct Expansion {
    sent: Errand,
    words: String,
    origin: Origin,
}

impl Geni {
    /// The command in these words. A conversation about a letter or an event
    /// has only its questions, and `/clear`. One about a letter can ask for a
    /// new task too.
    pub(super) fn command(&self, words: &str) -> Option<Command> {
        let command = Command::of(words, |name| self.skills.has(name))?;
        let here = match self.talks.front() {
            None => true,
            Some(about) => {
                command == Command::Clear
                    || matches!(command, Command::NewTask(_))
                        && matches!(about.thing, Thing::Letter(_))
            }
        };
        here.then_some(command)
    }

    /// Does what these words ask for. A saved skill can stand for a command,
    /// and only its computer knows the whole of it. The words go on once it
    /// said so.
    pub(super) fn take_words(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
        origin: Origin,
    ) -> Option<Destination> {
        if words.starts_with('/') && self.talks.front().is_none() {
            self.skills.refresh();
            self.skill_request(client);
            if let Some(at) = self.skills.stands_for_command(&words) {
                let command = SkillCommand::Read { at };
                let sent = self.line.look(client, Action::GeniSkills { command });
                self.expansion = Some(Expansion {
                    sent,
                    words,
                    origin,
                });
                return self.go_on(client, around);
            }
        }
        self.do_words(client, around, words, origin)
    }

    fn do_words(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
        origin: Origin,
    ) -> Option<Destination> {
        match origin {
            Origin::Box => self.submit_words(client, around, words),
            Origin::Elsewhere(named) => self.say_words(client, around, words, named.as_deref()),
        }
    }

    /// Goes on with the words of a skill once its computer answered.
    pub(super) fn go_on(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let reply = self.expansion.as_ref()?.sent.take(client)?;
        if self.talks.front().is_some() {
            // Someone looks at another conversation meanwhile.
            self.put_expansion_back();
            return None;
        }
        let Expansion { words, origin, .. } = self.expansion.take()?;
        let typed = matches!(origin, Origin::Box);
        if typed && self.draft.text.trim() != words {
            // Someone wrote something else meanwhile.
            return None;
        }
        let problem = match reply {
            Ok(Reply::GeniSkills(SkillResult::Edit { skill, .. })) => {
                let words = skill.expand(&words).unwrap_or(words);
                return self.do_words(client, around, words, origin);
            }
            Ok(Reply::Error(problem)) => problem,
            _ => "Togle could not read this skill. Try again.".into(),
        };
        if !typed {
            self.keep_words(&words);
        }
        self.prompt_error = Some(problem);
        None
    }

    /// Nobody waits for the skill any more. Its words stay in the box of the
    /// main conversation, before what someone writes there already.
    pub(super) fn put_expansion_back(&mut self) {
        if let Some(Expansion {
            words,
            origin: Origin::Elsewhere(_),
            ..
        }) = self.expansion.take()
        {
            self.in_talk(None, |geni| geni.put_before(&words));
        }
    }

    /// Does what a command asks for. A problem says why it could not.
    pub(super) fn run(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        command: Command,
        words: &str,
    ) -> Option<Destination> {
        self.prompt_error = None;
        match command {
            Command::Answer(known) => self.answer_here(words.to_owned(), known),
            Command::Open(Target::Goal(goal)) => return Some(Destination::PlanGoal(goal)),
            Command::Open(target) => return self.open_target(client, target, words),
            Command::Checks(source) => return self.open_checks(around, source),
            Command::Remember(text) if self.remembers() => {
                self.review_preference(client, text);
            }
            Command::Remember(_) => {
                self.prompt_error = Some("Preferences are unavailable on this connection.".into());
            }
            Command::Create(text) if self.skills.available() => {
                self.skills.refresh();
                self.open_dialog(Kind::Skill(Skill::new(text)));
            }
            Command::Create(_) => {
                self.prompt_error = Some("Skills are unavailable on this connection.".into());
            }
            Command::Clear => self.ask_clear(),
            Command::Tasks(list) => return Some(Destination::TaskList(list)),
            Command::NewTask(request) => {
                self.task_request = Some(words.to_owned());
                return Some(Destination::NewTask(request));
            }
            Command::Schedule(words) => return Some(Destination::ScheduleWords(words)),
            Command::Guide { wrong } => self.open_guide(wrong),
        }
        None
    }

    /// A typed request for a new task stays in the box until the task is
    /// saved. Closing its form without saving keeps it there.
    pub(crate) fn task_form(&mut self, open: bool, unsaved: bool) {
        if open {
            return;
        }
        if let Some(words) = self.task_request.take()
            && !unsaved
            && self.draft.text == words
        {
            self.draft.text.clear();
            self.skills.edited("");
        }
    }

    /// The checks of a service, for one account when someone names it. No
    /// command starts a check.
    fn open_checks(&mut self, around: &Surroundings<'_>, source: Source) -> Option<Destination> {
        let readers = around.around.readers.as_deref().unwrap_or_default();
        let own = self.connection.as_ref();
        let own = own.and_then(|connection| connection.profile.as_deref());
        if let Some(reader) = named(readers, &source, own) {
            return Some(Destination::Thing(reader.thing()));
        }
        if source.service == Service::Github {
            self.open_dialog(Kind::Github);
        } else if source.account.is_empty() {
            return Some(Destination::Service(source.service));
        } else if around.around.readers.is_some()
            && let Some(computer) = &source.computer
        {
            // Only the named computer may answer, so say what it lacks.
            let (service, account) = (source.service.label(), &source.account);
            self.say_now(format!("{computer} has no {service} checks for {account}."));
        } else {
            self.open_guide(true);
        }
        None
    }

    pub(super) fn open_guide(&mut self, wrong: bool) {
        self.skills.refresh();
        let query = String::new();
        self.open_dialog(Kind::Guide { query, wrong });
    }

    /// The commands that work here, and the saved skills after them.
    pub(super) fn listed(&self, client: &Client, around: &Surroundings<'_>) -> Vec<Listed> {
        let memory = self.remembers();
        let checks = self.connected() && client.supports_geni_checks();
        let has = |name: &str| match name {
            "models" => self.chooses_model(),
            "memory" | "remember" => memory,
            "skills" | "create" => self.skills.available(),
            "checks" => checks,
            _ => true,
        };
        let names = Names {
            project: &around.around.project,
            host: around.host(),
        };
        let mut rows = assistant::commands(names, has);
        rows.extend(self.skills.listed());
        rows
    }

    /// Puts a command into the box. Its example is marked, so typing
    /// replaces it.
    pub(super) fn take_command(&mut self, ctx: &Context, row: &Listed) {
        let name = format!("/{}", row.name);
        if row.example.is_empty() {
            self.stage(name);
            return;
        }
        let words = format!("{name} {}", row.example);
        let editor = self.draft.editor();
        let (from, to) = (name.chars().count() + 1, words.chars().count());
        self.stage(words);
        let mut state = TextEditState::load(ctx, editor).unwrap_or_default();
        let marked = CCursorRange::two(CCursor::new(from), CCursor::new(to));
        state.cursor.set_char_range(Some(marked));
        state.store(ctx, editor);
    }

    /// Puts these words into the box, for someone who sends them. A draft
    /// that is there stays until someone replaces it.
    pub(super) fn stage(&mut self, words: String) {
        self.open = true;
        let draft = self.draft.text.trim();
        if draft.is_empty() || draft == words.trim() {
            self.write(words);
        } else {
            self.ask_replace(words);
        }
    }

    pub(super) fn write(&mut self, words: String) {
        self.prompt_error = None;
        self.draft.text = words;
        self.skills.edited(&self.draft.text);
        self.take_focus = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geni::{Around, Opened, Thing},
        services::{LetterKey, Standing},
    };
    use togle_native_terminal::ui::Symbol;

    /// Only the computer knows the whole of a skill, so its words wait for it.
    #[test]
    fn the_words_of_a_skill_stay_until_its_computer_answers() {
        use crate::made_up_host::Held;
        use togle_session::skills::{SkillDraft, SkillRevision, SkillSummary};
        let at = SkillRevision {
            id: "a".repeat(32),
            version: 1,
        };
        let row = SkillSummary {
            at: at.clone(),
            key: "mine".into(),
            name: "My goal".into(),
            needs_input: false,
            favorite_rank: None,
            summary: "/goal".into(),
        };
        let rows = SkillResult::Catalog { skills: vec![row] };
        let listed = rows.clone();
        let host = Held::start(move |action| {
            Some(match action {
                Action::GeniSkills {
                    command: SkillCommand::List,
                } => Reply::GeniSkills(listed.clone()),
                Action::GeniSkills {
                    command: SkillCommand::Read { at: read },
                } if read == at => Reply::GeniSkills(SkillResult::Edit {
                    at: read,
                    skill: SkillDraft {
                        key: "mine".into(),
                        name: "My tasks".into(),
                        instructions: "/tasks".into(),
                    },
                }),
                _ => panic!("another request"),
            })
        });
        let (mut client, _window) = host.client();
        let mut geni = Geni::default();
        geni.skills.configure(true);
        geni.skills.receive(rows);
        geni.draft.text = "/mine".into();
        let names = togle_native_terminal::ui::SessionNames::default();
        let paired = crate::devices::PairedSessions::default();
        let (setup, near) = (togle_session::LocalSetup::default(), Around::default());
        let around = Surroundings {
            names: &names,
            folder: "",
            paired: &paired,
            setup: &setup,
            jobs: None,
            around: &near,
        };
        let words = || "/mine".to_owned();
        let sent = geni.take_words(&mut client, &around, words(), Origin::Box);
        assert!(sent.is_none() && geni.expansion.is_some());
        for _ in 0..5 {
            assert!(geni.go_on(&mut client, &around).is_none());
        }
        assert_eq!(geni.draft.text, "/mine");

        host.hold(false);
        let opened = Held::until(|| geni.go_on(&mut client, &around));
        assert_eq!(opened, Destination::Tasks);
        assert!(geni.expansion.is_none() && geni.draft.is_empty());

        // Someone closed the panel before the answer came. The words that a
        // button said are in the box the next time.
        host.hold(true);
        let origin = Origin::Elsewhere(None);
        let sent = geni.take_words(&mut client, &around, words(), origin);
        assert!(sent.is_none() && geni.draft.is_empty());
        geni.open = true;
        geni.close();
        assert_eq!(geni.draft.text, "/mine");
        assert!(geni.go_on(&mut client, &around).is_none());

        // The same while the box has other words.
        geni.draft.text = "And tomorrow?".into();
        let origin = Origin::Elsewhere(None);
        let sent = geni.take_words(&mut client, &around, words(), origin);
        assert!(sent.is_none());
        geni.close();
        assert_eq!(geni.draft.text, "/mine\n\nAnd tomorrow?");
        host.hold(false);
        assert!(geni.go_on(&mut client, &around).is_none());
    }

    fn reader(account: &str, service: Service, host: &str, job: Option<u64>) -> Reader {
        Reader {
            account: account.into(),
            service,
            agent: None,
            profile: None,
            device: job.is_none().then(|| "vps".into()),
            host: host.into(),
            job,
            standing: Standing::Ready,
            held: true,
        }
    }

    #[test]
    fn the_checks_are_those_of_the_account_and_computer_that_someone_names() {
        let readers = [
            reader("Work", Service::Email, "Studio PC", Some(4)),
            reader("Work", Service::Email, "VEGA", None),
            reader("Personal", Service::Calendar, "Studio PC", Some(7)),
        ];
        let find = |service, account: &str, computer: Option<&str>| {
            let source = Source {
                service,
                account: account.into(),
                computer: computer.map(str::to_owned),
            };
            named(&readers, &source, None).map(Reader::thing)
        };
        assert_eq!(find(Service::Email, "", None), Some(Thing::Job(4)));
        assert_eq!(
            find(Service::Email, "work", Some("vega")),
            Some(Thing::Device("vps".into()))
        );
        assert_eq!(
            find(Service::Calendar, "Personal", None),
            Some(Thing::Job(7))
        );
        assert_eq!(find(Service::Calendar, "Home", None), None);
        // Another computer never answers for the one that was named.
        assert_eq!(find(Service::Calendar, "Personal", Some("VEGA")), None);
        assert_eq!(find(Service::Slack, "", None), None);
    }

    /// ASK-15: a command without an account means the one of Geni's profile.
    #[test]
    fn checks_without_an_account_are_those_of_genis_own_profile() {
        let with = |mut reader: Reader, profile: &str| {
            reader.profile = Some(profile.into());
            reader
        };
        let personal = reader("Personal", Service::Calendar, "Studio PC", Some(7));
        let work = reader("Work", Service::Calendar, "Studio PC", Some(8));
        let readers = [with(personal, "claude-personal"), with(work, "codex-work")];
        let find = |account: &str, own: Option<&str>| {
            let source = Source {
                service: Service::Calendar,
                account: account.into(),
                computer: None,
            };
            named(&readers, &source, own).map(Reader::thing)
        };
        assert_eq!(find("", Some("codex-work")), Some(Thing::Job(8)));
        // An account that someone names comes first.
        assert_eq!(find("Personal", Some("codex-work")), Some(Thing::Job(7)));
        assert_eq!(find("", Some("codex-other")), Some(Thing::Job(7)));
        assert_eq!(find("", None), Some(Thing::Job(7)));
    }

    #[test]
    fn a_conversation_about_a_letter_knows_only_the_command_that_clears_it() {
        let mut geni = Geni::default();
        assert_eq!(geni.command("/clear"), Some(Command::Clear));
        assert!(geni.command("/tasks").is_some());
        let key = LetterKey::from_id("a");
        let around = Around {
            open: Some(Opened {
                id: "a".into(),
                thing: Thing::Letter(key),
                title: "Friday".into(),
                place: "Work".into(),
                service: None,
                named: "the email “Friday”".into(),
                symbol: Symbol::Mail,
                thread: false,
                linked: None,
                drafted: false,
            }),
            ..Around::default()
        };
        geni.turn_to(around.open.as_ref().and_then(Opened::about));
        assert_eq!(geni.command("/clear"), Some(Command::Clear));
        assert_eq!(geni.command("/tasks"), None);
        assert_eq!(geni.command("Show tasks"), None);
        let task = geni.command("Create a task to Call Kim");
        assert!(matches!(task, Some(Command::NewTask(_))));
    }

    #[test]
    fn a_request_for_a_task_leaves_the_box_only_once_it_is_saved() {
        let mut geni = Geni::default();
        for (unsaved, left) in [(true, "Create a task to Call Kim"), (false, "")] {
            geni.draft.text = "Create a task to Call Kim".into();
            geni.task_request = Some(geni.draft.text.clone());
            geni.task_form(true, true);
            assert!(!geni.draft.is_empty(), "the form is open");
            geni.task_form(false, unsaved);
            assert_eq!(geni.draft.text, left);
        }
    }

    #[test]
    fn a_chosen_command_marks_the_words_that_someone_changes() {
        let ctx = Context::default();
        let mut geni = Geni::default();
        let row = |example: &str| Listed {
            name: "updates".into(),
            title: String::new(),
            example: example.into(),
        };
        geni.take_command(&ctx, &row("Größe"));
        assert_eq!(geni.draft.text, "/updates Größe");
        let state = TextEditState::load(&ctx, geni.draft.editor()).unwrap();
        let marked = state.cursor.char_range().unwrap().as_sorted_char_range();
        assert_eq!(marked, 9..14);
        geni.draft.text.clear();
        geni.take_command(&ctx, &row(""));
        assert_eq!(geni.draft.text, "/updates");
    }
}
