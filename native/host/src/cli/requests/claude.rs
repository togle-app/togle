//! What Claude Code asks, as a person reads it, and what it gets as an
//! answer.
use super::danger;
use serde_json::{Map, Value, json};
use std::path::Path;
use togle_session::{Prompt, Question, RequestDetails};

/// The two answers that a plan has as buttons. Other words of a person tell
/// Claude Code what to change.
pub(in crate::cli) const APPROVE: &str = Question::APPROVE;
const REVISE: &str = Question::REVISE;
/// Nobody can review more than this in a card. Claude Code then asks in its
/// own terminal only.
const LONGEST: usize = 64 * 1024;
const REFUSED: &str = "The person refused this in Togle.";

pub(super) struct Request {
    /// None if a card can't show all of it.
    pub prompt: Option<Prompt>,
    /// YOLO may say yes to it.
    pub eligible: bool,
    /// A helper of the agent asks. The agent itself goes on meanwhile.
    pub helper: bool,
    tool: String,
    input: Value,
    /// The rule that "always" keeps.
    rule: Option<Value>,
}

/// Whether this is the tool of a connected app: "mcp__calendar__list_events".
fn connector(tool: &str) -> bool {
    let name = |text: &str| {
        let known = |ch: char| ch.is_ascii_alphanumeric() || "_.-".contains(ch);
        !text.is_empty() && text.chars().all(known)
    };
    tool.strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .is_some_and(|(server, action)| name(server) && name(action))
}

/// What a person should know about how a command runs. The command itself
/// doesn't say it.
fn apart(tool: &str, input: &Value) -> Option<&'static str> {
    // Claude Code also takes "true" as a yes.
    let on = |key: &str| match &input[key] {
        Value::Null | Value::Bool(false) => false,
        value => value != "false",
    };
    let runs = matches!(tool, "Bash" | "PowerShell");
    let free = runs && on("dangerouslyDisableSandbox");
    let behind = tool == "Monitor" || runs && on("run_in_background");
    match (free, behind) {
        (true, true) => Some("Runs outside Claude’s sandbox, in the background."),
        (true, false) => Some("Runs outside Claude’s sandbox."),
        (false, true) => Some("Runs in the background."),
        (false, false) => None,
    }
}

/// The rule that Claude Code suggests for "always", and the words that say
/// how far it reaches. It allows this tool only. Togle never offers anything
/// else that Claude Code may suggest, such as another permission mode.
fn always(tool: &str, command: &str, folder: &str, event: &Value) -> Option<(Value, String)> {
    let suggestions = event["permission_suggestions"].as_array()?;
    suggestions.iter().find_map(|suggestion| {
        let place = folder.trim_end_matches(['/', '\\']);
        let place = place.rsplit(['/', '\\']).next().unwrap_or(folder);
        let reach = match suggestion["destination"].as_str()? {
            "session" => "for the rest of this task".into(),
            "localSettings" | "projectSettings" => format!("in {place}"),
            "userSettings" => "everywhere".into(),
            _ => return None,
        };
        let words = suggestion["rules"].as_array()?.iter().map(|rule| {
            let words = rule["ruleContent"].as_str()?;
            (rule["toolName"] == tool && !words.is_empty()).then_some(words)
        });
        let words = words.collect::<Option<Vec<_>>>()?;
        if suggestion["type"] != "addRules" || suggestion["behavior"] != "allow" || words.is_empty()
        {
            return None;
        }
        let what = if words == [command] {
            "this command".into()
        } else {
            words.join(", ")
        };
        Some((suggestion.clone(), format!("Always allow {what} {reach}")))
    })
}

impl Request {
    /// `folder` is the project, for a request that does not name its own.
    pub fn read(event: &Value, folder: &Path) -> Option<Self> {
        let tool = event["tool_name"]
            .as_str()
            .filter(|tool| !tool.is_empty())?;
        let input = &event["tool_input"];
        let mut request = Self {
            prompt: None,
            eligible: false,
            helper: event["agent_id"].as_str().is_some_and(|id| !id.is_empty()),
            tool: tool.to_owned(),
            input: input.clone(),
            rule: None,
        };
        let fits = tool.len() + input.to_string().len() <= LONGEST;
        match tool {
            "ExitPlanMode" => request.prompt = fits.then(|| plan(input)),
            "AskUserQuestion" => request.prompt = questions(input).filter(|_| fits),
            _ => {
                let place = event["cwd"].as_str().filter(|cwd| !cwd.is_empty());
                let place = place.map_or_else(|| folder.display().to_string(), str::to_owned);
                request.act(event, place, fits);
            }
        }
        Some(request)
    }

    /// A command, a change to a file, or another tool.
    fn act(&mut self, event: &Value, folder: String, fits: bool) {
        let (tool, input) = (self.tool.as_str(), &self.input);
        let text = |key: &str| input[key].as_str().filter(|text| !text.trim().is_empty());
        let mut details = RequestDetails::default();
        let command = match tool {
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
                let file = text("file_path").or_else(|| text("notebook_path"));
                details.files.extend(file.map(str::to_owned));
                details.files.join("\n")
            }
            "Bash" | "PowerShell" | "Monitor" => text("command").unwrap_or_default().to_owned(),
            _ => String::new(),
        };
        self.eligible = !command.is_empty();
        let command = if self.eligible {
            details.note = apart(tool, input).map(str::to_owned);
            command
        } else {
            // Every argument of a tool shows before it runs.
            let known = [
                "Read",
                "Grep",
                "Glob",
                "LSP",
                "WebFetch",
                "WebSearch",
                "NotebookRead",
            ];
            details.connector = connector(tool).then(|| tool.to_owned());
            self.eligible =
                input.is_object() && (details.connector.is_some() || known.contains(&tool));
            format!("{tool}\n{input}")
        };
        if details.files.is_empty() {
            details.danger = danger::of(&command).map(str::to_owned);
            let rule = always(tool, &command, &folder, event);
            if let Some((rule, words)) = rule.filter(|_| details.danger.is_none()) {
                self.rule = Some(rule);
                details.always = Some(words);
            }
        }
        details.here_only = !self.eligible;
        self.prompt = fits.then_some(Prompt::Command {
            command,
            folder,
            approve: true,
            deny: true,
            details,
        });
    }

    pub fn decide(&self, allow: bool, always: bool) -> Value {
        if !allow {
            return refusal(REFUSED.into());
        }
        let mut answer = json!({"behavior": "allow"});
        // Claude Code runs the very call that the person approved.
        if connector(&self.tool) {
            answer["updatedInput"] = self.input.clone();
        }
        if let Some(rule) = self.rule.as_ref().filter(|_| always) {
            answer["updatedPermissions"] = json!([rule]);
        }
        answer
    }

    /// The answers of a person, by the ID of each question.
    pub fn reply(&self, answers: &[(String, String)]) -> Value {
        let Some(Prompt::Questions { questions }) = &self.prompt else {
            return refusal(REFUSED.into());
        };
        let given = |id: &str| {
            let answer = answers.iter().find(|(question, _)| question == id);
            answer.map_or("", |(_, words)| words.trim())
        };
        if self.tool == "ExitPlanMode" {
            // Claude Code takes a plan as approved only if the answer gives
            // its input back.
            return match given("0") {
                APPROVE => json!({"behavior": "allow", "updatedInput": self.input}),
                REVISE => refusal(
                    "The person wants the plan changed: ask what to change, then plan again."
                        .into(),
                ),
                words => refusal(format!("The person asked for changes to the plan: {words}")),
            };
        }
        let told = questions
            .iter()
            .map(|question| (question.text.clone(), json!(given(&question.id))))
            .collect::<Map<_, _>>();
        let mut input = self.input.clone();
        input["answers"] = Value::Object(told);
        json!({"behavior": "allow", "updatedInput": input})
    }
}

fn refusal(message: String) -> Value {
    json!({"behavior": "deny", "message": message})
}

fn plan(input: &Value) -> Prompt {
    let plan = input["plan"].as_str().unwrap_or_default().trim();
    let plan = if plan.is_empty() {
        "Claude Code has a plan for you to approve."
    } else {
        plan
    };
    Prompt::Questions {
        questions: vec![Question {
            id: "0".into(),
            text: plan.into(),
            options: vec![APPROVE.into(), REVISE.into()],
            free: true,
            secret: false,
            plan: true,
        }],
    }
}

fn questions(input: &Value) -> Option<Prompt> {
    let rows = input["questions"]
        .as_array()
        .filter(|rows| !rows.is_empty())?;
    let questions = rows.iter().enumerate().map(|(index, row)| {
        let words = |key: &str| row[key].as_str().filter(|text| !text.trim().is_empty());
        let options = row["options"].as_array().into_iter().flatten();
        let options = options.filter_map(|option| option["label"].as_str());
        Some(Question {
            id: index.to_string(),
            text: words("question").or_else(|| words("header"))?.into(),
            options: options
                .filter(|label| !label.trim().is_empty())
                .map(str::to_owned)
                .collect(),
            free: true,
            secret: false,
            plan: false,
        })
    });
    Some(Prompt::Questions {
        questions: questions.collect::<Option<_>>()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(tool: &str, input: Value) -> Request {
        let event = json!({"tool_name": tool, "tool_input": input, "cwd": "/work/shop"});
        Request::read(&event, Path::new("/elsewhere")).unwrap()
    }

    fn shown(request: &Request) -> (&str, &str, &RequestDetails) {
        let Some(Prompt::Command {
            command,
            folder,
            details,
            ..
        }) = &request.prompt
        else {
            panic!("not a command")
        };
        (command, folder, details)
    }

    #[test]
    fn commands_changes_and_connectors_show_what_would_run() {
        let run = read("Bash", json!({"command": "cargo test"}));
        let (command, folder, details) = shown(&run);
        assert_eq!((command, folder), ("cargo test", "/work/shop"));
        assert!(run.eligible && *details == RequestDetails::default());
        assert_eq!(run.decide(true, true), json!({"behavior": "allow"}));
        assert_eq!(run.decide(false, false)["behavior"], "deny");
        let harm = read("Bash", json!({"command": "git reset --hard"}));
        assert!(shown(&harm).2.danger.is_some() && harm.eligible);

        let edit = read(
            "Edit",
            json!({"file_path": "/work/shop/a.rs", "new_string": "x"}),
        );
        assert_eq!(shown(&edit).2.files, ["/work/shop/a.rs"]);
        assert!(edit.eligible);

        let input = json!({"channel": "a", "text": "Hello"});
        let call = read("mcp__chat__send_message", input.clone());
        let (command, _, details) = shown(&call);
        assert_eq!(command, format!("mcp__chat__send_message\n{input}"));
        assert_eq!(
            details.connector.as_deref(),
            Some("mcp__chat__send_message")
        );
        assert_eq!(call.decide(true, false)["updatedInput"], input);
        assert!(call.eligible && !details.here_only);
        assert!(read("Grep", json!({"pattern": "todo"})).eligible);

        // Something new that Togle can't judge waits for the person.
        for (tool, input) in [
            ("NewTool", json!({"a": 1})),
            ("Bash", json!({"command": " "})),
            ("Write", json!({"content": "x"})),
            ("mcp__chat__send", json!("text")),
        ] {
            let request = read(tool, input);
            assert!(!request.eligible && shown(&request).2.here_only, "{tool}");
        }
        // YOLO still says yes to what is too long for a card.
        let long = read("Bash", json!({"command": "x".repeat(LONGEST)}));
        assert!(long.prompt.is_none() && long.eligible);
    }

    #[test]
    fn a_command_says_when_it_runs_apart_from_the_others() {
        let note = |tool: &str, input: Value| {
            let request = read(tool, input);
            let details = shown(&request).2;
            // It is no harm by itself, and the command stays as it is.
            assert!(request.eligible && details.danger.is_none());
            assert_eq!(shown(&request).0, "cargo test");
            details.note.clone().unwrap_or_default()
        };
        let free = "dangerouslyDisableSandbox";
        for tool in ["Bash", "PowerShell"] {
            for on in [json!(true), json!("true")] {
                let input = json!({"command": "cargo test", free: on});
                assert_eq!(note(tool, input), "Runs outside Claude’s sandbox.");
                let input = json!({"command": "cargo test", "run_in_background": on});
                assert_eq!(note(tool, input), "Runs in the background.");
                let input = json!({"command": "cargo test", free: on, "run_in_background": on});
                let both = "Runs outside Claude’s sandbox, in the background.";
                assert_eq!(note(tool, input), both);
            }
            for off in [json!(false), json!("false"), Value::Null] {
                let input = json!({"command": "cargo test", free: off, "run_in_background": off});
                assert_eq!(note(tool, input), "");
            }
        }
        let watch = json!({"command": "cargo test"});
        assert_eq!(note("Monitor", watch), "Runs in the background.");
    }

    #[test]
    fn always_is_offered_only_as_the_agent_suggests_it() {
        let ask = |command: &str, suggestion: Value| {
            let event = json!({"tool_name": "Bash", "tool_input": {"command": command},
                "cwd": "C:\\work\\shop\\", "permission_suggestions": [suggestion]});
            Request::read(&event, Path::new("/")).unwrap()
        };
        let rule = |words: &str, place: &str| {
            json!({"type": "addRules", "behavior": "allow", "destination": place,
                "rules": [{"toolName": "Bash", "ruleContent": words}]})
        };
        let words = |request: &Request| shown(request).2.always.clone();
        let one = ask("npm test", rule("npm test", "localSettings"));
        assert_eq!(
            words(&one).as_deref(),
            Some("Always allow this command in shop")
        );
        assert_eq!(
            one.decide(true, true)["updatedPermissions"],
            json!([rule("npm test", "localSettings")])
        );
        assert!(one.decide(true, false)["updatedPermissions"].is_null());
        let wide = ask("npm test", rule("npm:*", "session"));
        assert_eq!(
            words(&wide).as_deref(),
            Some("Always allow npm:* for the rest of this task")
        );
        // Not for harm, and not for another kind of change.
        let harm = ask("rm -rf a", rule("rm:*", "session"));
        assert_eq!(words(&harm), None);
        assert!(harm.decide(true, true)["updatedPermissions"].is_null());
        let mode = json!({"type": "setMode", "mode": "acceptEdits", "destination": "session"});
        assert_eq!(words(&ask("npm test", mode)), None);
        let mut other = rule("npm test", "session");
        other["rules"][0]["toolName"] = json!("Edit");
        assert_eq!(words(&ask("npm test", other)), None);
    }

    #[test]
    fn a_plan_goes_back_with_the_words_of_the_person() {
        let plan = read("ExitPlanMode", json!({"plan": "# Steps\n1. Look"}));
        let Some(Prompt::Questions { questions }) = &plan.prompt else {
            panic!("not a question")
        };
        assert!(questions[0].plan && questions[0].text.starts_with("# Steps"));
        assert!(!plan.eligible);
        let answer = |words: &str| plan.reply(&[("0".into(), words.into())]);
        assert_eq!(answer(APPROVE)["updatedInput"]["plan"], "# Steps\n1. Look");
        assert_eq!(answer(REVISE)["behavior"], "deny");
        let words = answer("Leave the tests alone");
        assert_eq!(
            words["message"],
            "The person asked for changes to the plan: Leave the tests alone"
        );
    }

    #[test]
    fn each_question_gets_its_own_answer() {
        let input = json!({"questions": [
            {"question": "Which color?", "options": [{"label": "Red"}, {"label": "Blue"}]},
            {"question": "", "header": "Size", "options": []}
        ]});
        let ask = read("AskUserQuestion", input);
        assert!(!ask.eligible);
        let given = [("0".into(), "Blue".into()), ("1".into(), " Large ".into())];
        let answers = &ask.reply(&given)["updatedInput"]["answers"];
        assert_eq!(*answers, json!({"Which color?": "Blue", "Size": "Large"}));
        for empty in [json!({"questions": []}), json!({"questions": [{}]})] {
            assert!(read("AskUserQuestion", empty).prompt.is_none());
        }
    }
}
