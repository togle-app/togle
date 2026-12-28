//! A made-up Codex for the checks that read through an app. It answers its app
//! server from the files beside it and writes down what it was asked. No
//! account, model or network is here.
use std::{
    env, fs,
    io::{BufRead, Read, Write},
    path::Path,
};

fn main() {
    let program = env::current_exe().unwrap();
    let place = program.parent().unwrap();
    let words: Vec<_> = env::args().skip(1).collect();
    if words.first().is_some_and(|word| word == "app-server") {
        // A start that turns the apps off only asks for the rules of the
        // account terminal. It runs beside a check and is noted apart.
        let rules = words.iter().any(|word| word == "features.apps=false");
        let (started, asked) = match rules {
            true => ("rules-words.txt", "rules.jsonl"),
            false => ("app-words.txt", "asked.jsonl"),
        };
        note(place, started, &words.join("\t"));
        serve(place, asked);
    } else {
        note(place, "exec-words.txt", &words.join("\t"));
        answer(place, &words);
    }
}

fn note(place: &Path, file: &str, line: &str) {
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(place.join(file));
    // In one write, so two app servers never share a line.
    let line = format!("{line}\n");
    file.unwrap().write_all(line.as_bytes()).unwrap();
}

/// The text after `"name":` in one line of JSON.
fn value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.split_once(&format!("\"{name}\":"))?.1;
    match rest.strip_prefix('"') {
        Some(text) => text.split('"').next(),
        None => rest.split([',', '}']).next(),
    }
}

fn serve(place: &Path, asked: &str) {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        note(place, asked, &line);
        let (Some(method), Some(id)) = (value(&line, "method"), value(&line, "id")) else {
            continue;
        };
        let name = match value(&line, "tool") {
            Some(tool) if method == "mcpServer/tool/call" => format!("call_{tool}"),
            _ => method.replace('/', "_"),
        };
        // What the app server asks of Togle before it answers a tool.
        if method == "mcpServer/tool/call" {
            let asks = fs::read_to_string(place.join("answers").join("asks.jsonl"));
            print!("{}", asks.unwrap_or_default());
        }
        let file = place.join("answers").join(format!("{name}.json"));
        let reply = match fs::read_to_string(file) {
            Ok(result) => format!(r#"{{"id":{id},"result":{result}}}"#),
            Err(_) => format!(r#"{{"id":{id},"error":{{"code":-32601,"message":"no"}}}}"#),
        };
        println!("{reply}");
        std::io::stdout().flush().unwrap();
    }
}

/// The agent of the check, which answers with `report.json`.
fn answer(place: &Path, words: &[String]) {
    let mut question = String::new();
    std::io::stdin().read_to_string(&mut question).unwrap();
    fs::write(place.join("question.txt"), &question).unwrap();
    let id = question.split("\"id\":\"").nth(1);
    let id = id.and_then(|rest| rest.split('"').next()).unwrap_or_default();
    let report = fs::read_to_string(place.join("answers").join("report.json")).unwrap();
    let report = report.replace("@ID@", id);
    if words.iter().any(|word| word == "--json") {
        let text = report.replace('\\', "\\\\").replace('"', "\\\"");
        println!(r#"{{"type":"thread.started","thread_id":"01900000-0000-7000-8000-0000000000ab"}}"#);
        // The tool calls of the run.
        let calls = fs::read_to_string(place.join("answers").join("calls.jsonl"));
        print!("{}", calls.unwrap_or_default());
        println!(r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"{text}"}}}}"#);
    } else {
        print!("{report}");
    }
}
