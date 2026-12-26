//! Requests of every kind that a program can send to the host. The kinds, their
//! fields and their choices come from the messages of the decoder, so a new
//! action is here by itself.
use serde_json::{Map, Value, json};
use togle_session::Action;

/// Every kind once, and once more for each of its choices, with values that
/// the host can read. Wherever a request names a session, it is this one.
pub fn every_action(session: u64) -> Vec<(String, Action)> {
    let unknown = json!({"action": "?"});
    let error = serde_json::from_value::<Action>(unknown).unwrap_err();
    let names = choices(&error.to_string());
    assert!(names.len() > 100, "{error}");
    let mut unreadable = Vec::new();
    let mut found = Vec::new();
    for name in names {
        for start in starts(&name) {
            let made = each(&start, session, 0, &mut unreadable);
            if made.is_empty() {
                unreadable.push(name.clone());
            }
            let named = made.into_iter().map(|(choice, action)| {
                let name = format!("{name} {choice}");
                (name.trim_end().to_owned(), action)
            });
            found.extend(named);
        }
    }
    assert!(
        unreadable.is_empty(),
        "Add values for these: {unreadable:?}"
    );
    found
}

/// The command of `voice` is a key of its own beside the name of the action.
fn starts(name: &str) -> Vec<Value> {
    if name == "voice" {
        return vec![
            json!({"action": name, "Read": null}),
            json!({"action": name, "Finish": {"id": 1}}),
        ];
    }
    vec![json!({"action": name})]
}

/// The names behind "expected one of" or "expected".
fn choices(error: &str) -> Vec<String> {
    let Some((_, names)) = error.split_once("expected ") else {
        return Vec::new();
    };
    let names = names.split('`').skip(1).step_by(2);
    names.map(str::to_owned).collect()
}

fn read(value: &Value) -> Result<Action, String> {
    serde_json::from_value(value.clone()).map_err(|error| error.to_string())
}

/// What the decoder misses in a value.
enum Gap {
    Field(String),
    /// A field with this mark has these choices.
    Choice(String, Vec<String>),
    /// Something in it is wrong.
    Wrong,
}

fn gap(error: &str) -> Gap {
    let quoted = |rest: &str| rest.split('`').next().unwrap_or_default().to_owned();
    if let Some(rest) = error.strip_prefix("missing field `") {
        return Gap::Field(quoted(rest));
    }
    match error.strip_prefix("unknown variant `").map(quoted) {
        Some(mark) if mark.starts_with('?') => Gap::Choice(mark, choices(error)),
        _ => Gap::Wrong,
    }
}

/// One action for every choice of the first field that has any.
fn each(
    value: &Value,
    session: u64,
    depth: usize,
    unreadable: &mut Vec<String>,
) -> Vec<(String, Action)> {
    let error = match read(value) {
        Ok(action) => return vec![(String::new(), action)],
        Err(error) => error,
    };
    match gap(&error) {
        Gap::Field(field) => {
            for next in with_field(value, &field, &error, session, depth) {
                let before = unreadable.len();
                let found = each(&next, session, depth + 1, unreadable);
                if !found.is_empty() {
                    return found;
                }
                unreadable.truncate(before);
            }
            Vec::new()
        }
        Gap::Choice(mark, names) => {
            let mut found = Vec::new();
            for name in names {
                match choose(value, &mark, &name, session, depth) {
                    Some(action) => found.push((name, action)),
                    None => unreadable.push(format!("{value} with {name}")),
                }
            }
            found
        }
        Gap::Wrong => Vec::new(),
    }
}

/// Adds one field after the other until the decoder is satisfied.
fn fill(value: &Value, session: u64, depth: usize) -> Option<Action> {
    let error = match read(value) {
        Ok(action) => return Some(action),
        Err(error) => error,
    };
    match gap(&error) {
        _ if depth > 60 => None,
        Gap::Field(field) => with_field(value, &field, &error, session, depth)
            .iter()
            .find_map(|next| fill(next, session, depth + 1)),
        Gap::Choice(mark, names) => names
            .iter()
            .find_map(|name| choose(value, &mark, name, session, depth)),
        Gap::Wrong => None,
    }
}

/// A choice is a name, or an object with the name as its only key.
fn choose(value: &Value, mark: &str, name: &str, session: u64, depth: usize) -> Option<Action> {
    let alone = std::iter::once(json!(name));
    let more = candidates("", session, depth)
        .into_iter()
        .map(|inner| json!({ name: inner }));
    alone
        .chain(more)
        .find_map(|shape| fill(&replaced(value, mark, &shape), session, depth + 1))
}

/// The value with this field, in each object that can miss it.
fn with_field(value: &Value, field: &str, error: &str, session: u64, depth: usize) -> Vec<Value> {
    let mut found = Vec::new();
    for place in places(value).into_iter().rev() {
        let add = |candidate| {
            let mut next = value.clone();
            object(&mut next, &place).insert(field.to_owned(), candidate);
            next
        };
        // The same message again means that another object misses it.
        if read(&add(Value::Null)).is_err_and(|told| told == error) {
            continue;
        }
        found.extend(candidates(field, session, depth).into_iter().map(add));
    }
    found
}

fn candidates(field: &str, session: u64, depth: usize) -> Vec<Value> {
    let number = if field == "session" { session } else { 1 };
    // The mark comes first. The decoder takes a number for a choice as well,
    // and then nobody learns the names of the others.
    vec![
        json!(format!("?{depth}")),
        json!(number),
        json!(false),
        json!({}),
        json!([]),
        json!("a".repeat(32)),
        json!("a".repeat(64)),
        json!("2026-12-25"),
        json!("12:00"),
        json!(vec![0; 16]),
        json!(vec![0; 32]),
        json!([1, 1]),
        json!(0.5),
        Value::Null,
    ]
}

/// The way to every object in a value.
fn places(value: &Value) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    if let Value::Object(fields) = value {
        found.push(Vec::new());
        for (name, value) in fields {
            for mut place in places(value) {
                place.insert(0, name.clone());
                found.push(place);
            }
        }
    }
    found
}

fn object<'a>(value: &'a mut Value, place: &[String]) -> &'a mut Map<String, Value> {
    let mut inner = value;
    for name in place {
        inner = &mut inner[name.as_str()];
    }
    inner.as_object_mut().expect("the way to an object")
}

fn replaced(value: &Value, mark: &str, new: &Value) -> Value {
    match value {
        Value::String(text) if text == mark => new.clone(),
        Value::Object(fields) => {
            let fields = fields.iter();
            fields
                .map(|(name, value)| (name.clone(), replaced(value, mark, new)))
                .collect()
        }
        other => other.clone(),
    }
}

#[test]
fn every_kind_of_request_can_be_made() {
    let all = every_action(7);
    let session = all.iter().find_map(|(_, action)| match action {
        Action::CodexSend { session, .. } => Some(*session),
        _ => None,
    });
    assert_eq!(session, Some(7));
    // Each of these has an answer before the session table.
    for name in [
        "input",
        "acquire",
        "resize",
        "codex_send",
        "interrupt_and_send",
        "codex_interrupt",
        "control_turn stop",
        "control_turn stop_and_send",
        "control_turn send",
        "edit_paired_chat_draft save",
        "start_device_read",
        "local_setup",
        "agent_directory",
        "resume_codex",
        "take_over",
    ] {
        let kind = name.split(' ').next().unwrap();
        let same = all.iter().map(|(known, _)| known);
        let same: Vec<_> = same.filter(|known| known.starts_with(kind)).collect();
        assert!(same.iter().any(|known| *known == name), "{name}: {same:?}");
    }
    assert!(
        all.iter()
            .any(|(name, _)| name.starts_with("paired_terminal "))
    );
}
