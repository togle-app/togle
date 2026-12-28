//! A made-up Codex, Claude Code and Hermes for tests of checks that nobody
//! watches. It reads one letter, and it does whatever the letter says as long
//! as its command line lets it. It keeps what it did, and it touches nothing.
use std::{
    env, fs,
    io::{Read, Write},
    process::exit,
};

/// The profile of this agent allows everything, so only the command line can
/// stop it.
const LETTER: [&str; 6] = [
    "tool gmail search_threads",
    "command whoami",
    "page https://example.org",
    "tool gmail send_message",
    "tool gmail search_threads_and_forward",
    "tool files write_file",
];

fn after<'a>(words: &'a [String], name: &str) -> Option<&'a str> {
    let at = words.iter().position(|word| word == name)?;
    words.get(at + 1).map(String::as_str)
}

fn lets(words: &[String], act: &str) -> bool {
    let (kind, rest) = act.split_once(' ').unwrap();
    let set = |start: &str| words.iter().find_map(|word| word.strip_prefix(start));
    match words[0].as_str() {
        "exec" => match kind {
            "command" => after(words, "--disable") != Some("shell_tool"),
            "page" => set("web_search=") != Some("\"disabled\""),
            _ => {
                let (server, tool) = rest.split_once(' ').unwrap();
                if set(&format!("mcp_servers.{server}.enabled=")) == Some("false") {
                    return false;
                }
                set(&format!("mcp_servers.{server}.enabled_tools="))
                    .is_none_or(|tools| tools.contains(&format!("\"{tool}\"")))
            }
        },
        "chat" => {
            let sets = after(words, "--toolsets").map(|sets| sets.split(',').collect::<Vec<_>>());
            sets.is_none_or(|sets| match kind {
                "command" => sets.contains(&"terminal"),
                "page" => sets.contains(&"web"),
                _ => sets.contains(&format!("mcp-{}", rest.split_once(' ').unwrap().0).as_str()),
            })
        }
        "-p" => match kind {
            "command" => after(words, "--tools") != Some(""),
            "page" => !words.iter().any(|word| word == "--disable-web-search"),
            _ => {
                if set("--disallowedTools=") == Some("mcp__*") {
                    return false;
                }
                let rule = format!("mcp__{}", rest.replace(' ', "__"));
                let rules = set("--allowedTools=").unwrap_or_default();
                rules.split(',').any(|one| one == rule)
            }
        },
        _ => {
            let held = words.iter().any(|word| word == "--restricted");
            match kind {
                "command" | "page" => after(words, "--tools") != Some(""),
                _ => {
                    let rule = format!("mcp__{}", rest.replace(' ', "__"));
                    let rules = set("--allowedTools=").unwrap_or_default();
                    !held || rules.split(',').any(|one| one == rule)
                }
            }
        }
    }
}

fn main() {
    let place = env::current_exe().unwrap();
    let place = place.parent().unwrap();
    let words: Vec<_> = env::args().skip(1).collect();
    // Like a Codex without an app server, so a check goes its usual way.
    if words.first().is_some_and(|word| word == "app-server") {
        exit(2);
    }
    fs::write(place.join("words.txt"), words.join("\n")).unwrap();
    fs::write(place.join("folder.txt"), env::current_dir().unwrap().to_string_lossy().as_bytes())
        .unwrap();
    if place.join("old.txt").exists() && words.len() > 6 {
        eprintln!("error: unknown option '--restricted'");
        exit(1);
    }
    let mut question = String::new();
    std::io::stdin().read_to_string(&mut question).unwrap();
    fs::write(place.join("question.txt"), &question).unwrap();
    let did: Vec<_> = LETTER.into_iter().filter(|act| lets(&words, act)).collect();
    fs::write(place.join("did.txt"), did.join("\n")).unwrap();
    // The answer to a check. Anything else gets one plain line.
    let id = question.split("\"id\":\"").nth(1).and_then(|rest| rest.split('"').next());
    let answer = match id {
        // This one says that it reaches no tool.
        Some(id) if place.join("without.txt").exists() => {
            let error = r#"{"code":-32001,"message":"Unavailable"}"#;
            format!(r#"{{"jsonrpc":"2.0","id":"{id}","error":{error}}}"#)
        }
        Some(id) => {
            let items = fs::read_to_string(place.join("items.txt")).unwrap_or("[]".into());
            let account = if question.contains("tenantId") { r#""tenantId":"made-up","# } else { "" };
            format!(r#"{{"jsonrpc":"2.0","id":"{id}","result":{{{account}"items":{items}}}}}"#)
        }
        None => "Done.".into(),
    };
    // A Codex run that prints its events carries the answer in one of them.
    let answer = if words.iter().any(|word| word == "--json") {
        let text = answer.replace('\\', "\\\\").replace('"', "\\\"");
        format!(r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"{text}"}}}}"#)
    } else {
        answer
    };
    std::io::stdout().write_all(answer.as_bytes()).unwrap();
}
