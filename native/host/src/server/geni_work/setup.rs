//! Setup and private data of this computer: devices, the AI connection,
//! memory, shortcuts and settings.
use super::{
    Host, Need, Question, Step,
    log::Note,
    registry::{Args, Operation, change, open, read},
    review::{self, Change, Draft},
    told,
};
use crate::credentials::redacted;
use anyhow::Result;
use serde_json::{Value, json};
use togle_session::{
    geni_work::{Fact, Place, Setting, Show, Words},
    memory::{self, Area},
    skills::{
        SKILL_LIMIT, SkillCommand, SkillDraft, SkillResult, SkillSummary, built_in, skill_key,
    },
};

const THEME: &str = "theme";
const THEMES: [&str; 3] = ["light", "dark", "system"];
/// Settings that the window of this computer changes after a review.
pub(super) const SETTINGS: &[&str] = &[THEME];

pub(super) const OPERATIONS: &[Operation] = &[
    read(
        "devices.list",
        "List this computer and the paired computers with their connection",
        Need::Chat,
        "",
        devices,
    ),
    open(
        "devices.open",
        "Open the devices, for example to pair a phone or a computer",
        Need::Nothing,
        "",
        |_, _, _| Ok(Show::open(Place::Devices)),
    ),
    read(
        "ai.status",
        "Read which AI connection and model answer here",
        Need::Nothing,
        "",
        connection,
    ),
    open(
        "ai.open",
        "Open the AI connections",
        Need::Nothing,
        "",
        |_, _, _| Ok(Show::open(Place::Connections)),
    ),
    open(
        "ai.models",
        "Open the choice of the chat model",
        Need::Nothing,
        "",
        |_, _, _| Ok(Show::open(Place::Models)),
    ),
    read(
        "geni.status",
        "Read what the assistant follows right now: its goal, waiting sessions and the next scheduled job",
        Need::Chat,
        "",
        status,
    ),
    read(
        "geni.usage",
        "Read how many requests and tokens the assistant used today",
        Need::Nothing,
        "",
        usage,
    ),
    read(
        "geni.insights",
        "List the current alerts, such as waiting agents, duplicate work or a low allowance",
        Need::Chat,
        "",
        insights,
    ),
    open(
        "geni.decisions",
        "Open the decisions and suggestions",
        Need::Chat,
        "",
        |_, _, _| Ok(Show::open(Place::Decisions)),
    ),
    open(
        "geni.settings",
        "Open the settings of the assistant, such as its name",
        Need::Nothing,
        "",
        |_, _, _| Ok(Show::open(Place::Settings)),
    ),
    open(
        "geni.goal",
        "Open the goal that several sessions work on",
        Need::Chat,
        "",
        |_, _, _| Ok(Show::open(Place::Goal)),
    ),
    read(
        "settings.read",
        "Read the settings of this window that can change from chat",
        Need::Owner,
        "",
        settings,
    ),
    change(
        "settings.set",
        "Change a setting of this window",
        Need::Owner,
        "setting value",
        set,
    ),
    read(
        "skills.list",
        "List the shortcuts that the user made",
        Need::Owner,
        "",
        skills,
    ),
    read(
        "skill.read",
        "Read the instructions of a shortcut",
        Need::Owner,
        "skill",
        skill,
    ),
    change(
        "skill.create",
        "Create a shortcut with instructions that the user can send again",
        Need::Owner,
        "name text",
        create_skill,
    ),
    read(
        "preferences.list",
        "List what the user asked to remember",
        Need::Owner,
        "",
        preferences,
    ),
    change(
        "preference.add",
        "Remember a preference of the user for later answers",
        Need::Owner,
        "text area?",
        remember,
    ),
    change(
        "preference.forget",
        "Forget a preference",
        Need::Owner,
        "preference",
        forget,
    ),
    read(
        "habits.list",
        "List the routines that Togle learned on this computer",
        Need::Owner,
        "",
        habits,
    ),
    open(
        "memory.open",
        "Open what the assistant remembers",
        Need::Nothing,
        "",
        |_, _, _| Ok(Show::open(Place::Memory)),
    ),
];

fn devices(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let _ = (&host, &question);
    let mut page = json!({"thisComputer": crate::computer::label()});
    #[cfg(feature = "reach-setup")]
    {
        let phone = question.viewer.phone();
        let fleet = &host.geni_work.fleet;
        let missing = fleet.missing(phone);
        let refused = fleet.refused(phone);
        let paired: Vec<_> = fleet
            .names(phone)
            .into_iter()
            .map(|name| {
                let status = if missing.contains(&name) {
                    "Not answering"
                } else if refused.contains(&name) {
                    "Connected, does not share its agents"
                } else {
                    "Connected"
                };
                json!({"name": name, "status": status})
            })
            .collect();
        page["pairedComputers"] = json!(paired);
    }
    page["note"] = json!("Phones are listed in Devices, which devices_open shows.");
    Ok(Step::Done(page))
}

fn connection(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let connection = host.geni.connection()?;
    let kind = if connection.profile.is_some() {
        "Codex account"
    } else {
        "API connection"
    };
    let choice = connection
        .chat_model
        .and_then(|model| serde_json::to_value(model).ok());
    // A profile can carry an email address, so only its kind leaves the host.
    Ok(Step::Done(
        json!({"assistant": question.name, "computer": crate::computer::label(),
        "connection": kind, "model": connection.model, "chatModel": choice}),
    ))
}

fn status(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let overview = host.overview(question)?;
    Ok(Step::Done(json!({
        "status": overview.headline,
        "detail": overview.caption,
        "goal": overview.goal,
        "nextJob": overview.next_run,
        "running": overview.runs.iter().map(|run| &run.title).collect::<Vec<_>>(),
        "alerts": overview.insights.len(),
        "computer": overview.host,
    })))
}

fn usage(host: &mut Host, _: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let day = host.today();
    let spent = host.book()?.spent.clone();
    if spent.day != day {
        return Ok(Step::Done(json!("No requests before this one today.")));
    }
    Ok(Step::Done(
        json!({"requests": spent.requests, "inputTokens": spent.input,
        "outputTokens": spent.output, "cachedTokens": spent.cached,
        "reusedAgentReports": spent.reused}),
    ))
}

fn insights(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let list: Vec<_> = host
        .insights(question)?
        .into_iter()
        .take(8)
        .map(|insight| {
            let sessions: Vec<_> = insight
                .sources
                .iter()
                .filter_map(|row| question.id(&row.target))
                .collect();
            json!({"kind": insight.kind.words(), "title": insight.title,
                "detail": insight.detail, "sessions": sessions})
        })
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("Nothing needs attention.")
    } else {
        json!(list)
    }))
}

fn settings(_: &mut Host, _: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let theme = crate::codex::dev_home()
        .ok()
        .and_then(|root| std::fs::read_to_string(root.join("desktop-appearance")).ok());
    let theme = theme
        .map(|text| text.trim().to_owned())
        .filter(|theme| THEMES.contains(&theme.as_str()))
        .unwrap_or_else(|| "dark".into());
    Ok(Step::Done(json!([
        {"setting": THEME, "value": theme, "values": THEMES},
        {"note": "Other settings: open preferences, agent_settings, keys, dictation or meeting_settings with togle_ui."},
    ])))
}

fn set(_: &mut Host, _: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let value = args.text("value").to_lowercase();
    if !THEMES.contains(&value.as_str()) {
        return Err(told("Use light, dark or system."));
    }
    let mut review = review::review(
        "Change setting",
        "Review setting",
        &crate::computer::label(),
    );
    let shown = match value.as_str() {
        "light" => "Light",
        "dark" => "Dark",
        _ => "System",
    };
    review.facts = vec![Fact::new("Theme", shown)];
    review.confirm = "Change".into();
    Ok(Draft {
        review,
        change: Change::Setting(Setting {
            field: THEME.into(),
            value,
        }),
        done: "Theme changed.".into(),
        note: Some(Note::new("Changed a setting", format!("Theme · {shown}"))),
        need: Need::Owner,
    })
}

impl Host {
    fn shortcuts(&self) -> Result<Vec<SkillSummary>> {
        match self.geni.skills(SkillCommand::List)? {
            SkillResult::Catalog { skills } => Ok(skills),
            SkillResult::Edit { .. } => Ok(Vec::new()),
        }
    }
}

fn skills(host: &mut Host, _: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let list: Vec<_> = host
        .shortcuts()?
        .into_iter()
        .take(SKILL_LIMIT)
        .map(|skill| json!({"skill": skill.key, "name": skill.name, "asksForDetails": skill.needs_input}))
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("The user has no own shortcuts. skill_create proposes one.")
    } else {
        json!(list)
    }))
}

fn skill(host: &mut Host, _: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let key = args.text("skill").trim_start_matches('/');
    let at = host
        .shortcuts()?
        .into_iter()
        .find(|skill| skill.key.eq_ignore_ascii_case(key))
        .ok_or_else(|| told("Use a shortcut from skills_list."))?
        .at;
    let SkillResult::Edit { skill, .. } = host.geni.skills(SkillCommand::Read { at })? else {
        return Err(told("This shortcut is unavailable."));
    };
    let text = redacted(&skill.instructions, 3_000);
    Ok(Step::Done(
        json!({"skill": skill.key, "name": skill.name, "instructions": text}),
    ))
}

fn create_skill(host: &mut Host, _: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let name = args.text("name");
    let key = skill_key(name);
    if key.is_empty() || built_in(&key) {
        return Err(told("Choose another name. This one belongs to Togle."));
    }
    if host.shortcuts()?.iter().any(|skill| skill.key == key) {
        return Err(told(format!(
            "/{key} exists already. Edit it in the settings of Ask Geni."
        )));
    }
    let mut review = review::review("Create a skill", "Review skill", &crate::computer::label());
    review.facts = vec![
        Fact::new("Name", name),
        Fact::new("Shortcut", format!("/{key}")),
    ];
    review.quote = Some(args.text("text").into());
    review.confirm = "Create skill".into();
    let note = Note::new("Created a skill", format!("{name} · /{key}"));
    Ok(Draft {
        review,
        change: Change::Skill(SkillCommand::Save {
            at: None,
            skill: SkillDraft {
                key,
                name: name.into(),
                instructions: args.text("text").into(),
            },
        }),
        done: "Skill created.".into(),
        note: Some(note.at(Show::open(Place::Skills))),
        need: Need::Owner,
    })
}

impl Host {
    fn memory(&self, question: &Question) -> Result<memory::View> {
        self.geni
            .memory_for(&question.context, memory::Command::Open, false)
    }
}

fn preferences(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let list: Vec<_> = host
        .memory(question)?
        .notes
        .into_iter()
        .enumerate()
        .map(|(index, note)| {
            json!({"id": format!("P{}", index + 1), "text": redacted(&note.text, memory::NOTE_LIMIT),
                "area": note.area.label()})
        })
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("No preferences saved yet.")
    } else {
        json!(list)
    }))
}

fn remember(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let text = args.text("text");
    if text.chars().count() > memory::NOTE_LIMIT || text.contains('\n') {
        return Err(told(format!(
            "Keep the preference on one line with up to {} characters.",
            memory::NOTE_LIMIT
        )));
    }
    let area = match args.text("area") {
        "agents" => Area::Agents,
        "meeting" => Area::Meeting,
        "all" => Area::All,
        _ => Area::suggest(text, Area::Agents),
    };
    let view = host.memory(question)?;
    if view.notes.len() >= memory::MAX_NOTES {
        return Err(told("Memory is full. Forget a preference first."));
    }
    let mut review = review::review(
        "Remember this",
        "Review preference",
        &crate::computer::label(),
    );
    review.words = Some(Words {
        label: "Preference".into(),
        value: text.into(),
        hint: "A preference for later answers".into(),
        limit: memory::NOTE_LIMIT,
    });
    review.facts = vec![Fact::new("Used for", area.label())];
    review.notes = vec!["It shapes the style of answers. It never allows an action.".into()];
    review.confirm = "Remember".into();
    let note = Note::new("Saved a preference", area.label());
    Ok(Draft {
        review,
        change: Change::Memory(memory::Command::Preference {
            at: view.at,
            id: None,
            area,
            text: text.into(),
        }),
        done: "Saved.".into(),
        note: Some(note.at(Show::open(Place::Memory))),
        need: Need::Owner,
    })
}

fn forget(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let view = host.memory(question)?;
    let index = Question::at(&view.notes, 'P', args.text("preference"))
        .ok_or_else(|| told("Use a preference ID from preferences_list."))?;
    let mut review = review::review(
        "Forget preference",
        "Review preference",
        &crate::computer::label(),
    );
    review.quote = Some(view.notes[index].text.clone());
    review.danger = true;
    let note = Note::new("Forgot a preference", view.notes[index].area.label());
    Ok(Draft {
        review,
        change: Change::Memory(memory::Command::Forget {
            at: view.at,
            id: view.notes[index].id.clone(),
        }),
        done: "Forgotten.".into(),
        note: Some(note.at(Show::open(Place::Memory))),
        need: Need::Owner,
    })
}

fn habits(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let view = host.memory(question)?;
    let list: Vec<_> = view
        .habits
        .iter()
        .take(20)
        .map(|habit| {
            json!({"routine": redacted(&habit.title, 120), "detail": redacted(&habit.detail, 200),
                "times": habit.count, "muted": habit.muted})
        })
        .collect();
    Ok(Step::Done(match (view.enabled, list.is_empty()) {
        (false, _) => json!("Learning is off. memory_open shows the switch."),
        (true, true) => json!("No routines learned yet."),
        (true, false) => json!(list),
    }))
}
