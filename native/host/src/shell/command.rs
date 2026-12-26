//! How a command takes another port. Only ways that Togle knows count: a port
//! that the command already names, or a program whose option is known. For
//! everything else the person has to say it.
use togle_session::collab::hidden;

/// Programs that show words from somewhere else. A message in what they print
/// is not about a port that they wanted.
const READERS: &[&str] = &[
    "ag",
    "aider",
    "awk",
    "bat",
    "cat",
    "claude",
    "code",
    "codex",
    "curl",
    "diff",
    "dir",
    "echo",
    "fc",
    "find",
    "findstr",
    "gc",
    "get-content",
    "get-help",
    "gh",
    "git",
    "glab",
    "grep",
    "head",
    "help",
    "hermes",
    "history",
    "invoke-restmethod",
    "invoke-webrequest",
    "irm",
    "iwr",
    "journalctl",
    "jq",
    "kubectl",
    "less",
    "ls",
    "lsof",
    "man",
    "more",
    "nano",
    "netstat",
    "out-host",
    "printf",
    "rg",
    "sed",
    "select-string",
    "sls",
    "ss",
    "ssh",
    "strings",
    "tail",
    "tee",
    "tree",
    "type",
    "vi",
    "vim",
    "wget",
    "write-error",
    "write-host",
    "write-output",
    "wsl",
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Word {
    text: String,
    from: usize,
    to: usize,
}

/// The words of a command, or nothing when it does more than start one
/// program: a pipe, a file for its output, the background, or a part that the
/// shell works out first.
fn split(command: &str) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut quote = None;
    for (at, ch) in command.char_indices() {
        let next = at + ch.len_utf8();
        if quote == Some(ch) {
            quote = None;
            word.as_mut()?.to = next;
            continue;
        }
        if quote.is_none() {
            if ch.is_whitespace() {
                words.extend(word.take());
                continue;
            }
            if matches!(
                ch,
                '|' | '&' | ';' | '<' | '>' | '`' | '(' | ')' | '{' | '}' | '^'
            ) {
                return None;
            }
        }
        if matches!(ch, '$' | '`') && quote != Some('\'') || hidden(ch) {
            return None;
        }
        let word = word.get_or_insert_with(|| Word {
            text: String::new(),
            from: at,
            to: next,
        });
        word.to = next;
        if quote.is_none() && matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else {
            word.text.push(ch);
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// The last of several commands in one line. The ones before it are done,
/// such as a change of the folder.
fn last(command: &str) -> &str {
    let mut from = 0;
    let mut quote = None;
    let mut before = ' ';
    for (at, ch) in command.char_indices() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if ch == ';' || ch == '&' && before == '&' => from = at + 1,
            None => {}
        }
        before = ch;
    }
    command[from..].trim()
}

/// `C:\tools\npm.cmd` is `npm`.
fn name(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.to_ascii_lowercase();
    let short = [".exe", ".cmd", ".ps1", ".bat"]
        .iter()
        .find_map(|end| name.strip_suffix(end));
    short.map_or(name.clone(), str::to_owned)
}

fn sets(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    })
}

/// Whether the command only shows words that others wrote.
pub(super) fn only_reads(command: &str) -> bool {
    let command = last(command).trim_start_matches(['&', '.', '(', ' ', '@']);
    let quoted = ['"', '\'']
        .iter()
        .find_map(|&mark| command.strip_prefix(mark)?.split(mark).next());
    let mut words = command.split([' ', '|', ';', '<', '>']);
    let first = quoted.or_else(|| words.find(|word| !word.is_empty() && !sets(word)));
    let first = name(first.unwrap_or_default());
    let logs = |tool: &str| {
        let mut words = command.split_whitespace().skip(1);
        first == tool && words.any(|word| matches!(word, "logs" | "exec" | "attach" | "events"))
    };
    READERS.contains(&first.as_str()) || logs("docker") || logs("podman")
}

/// How a known program takes its port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// An option in front of the port. With `true` a later one replaces an
    /// earlier one.
    Option(&'static str, bool),
    /// The port alone at the end, and the one it takes without that.
    Last(u16),
}

/// The words that start with the program itself.
fn program(words: &[String]) -> Option<&[String]> {
    let mut words = words;
    loop {
        let first = words.first()?;
        let next = words.get(1).map(String::as_str);
        let skip = match (name(first).as_str(), next) {
            _ if sets(first) => 1,
            ("cross-env" | "npx" | "bunx" | "pnpx", Some(_)) => 1,
            ("pnpm" | "yarn" | "npm", Some("exec" | "dlx")) => 2,
            ("bundle", Some("exec")) | ("poetry" | "uv" | "pipenv" | "pdm", Some("run")) => 2,
            ("python" | "python3" | "py", Some("-m")) => 2,
            ("python" | "python3" | "py", Some(file)) if name(file) == "manage.py" => 1,
            _ => return Some(words),
        };
        words = words.get(skip..)?;
    }
}

fn way(words: &[String]) -> Option<Way> {
    let words = program(words)?;
    let first = name(words.first()?);
    let sub = words.get(1).map(String::as_str).unwrap_or_default();
    let bare = sub.is_empty() || sub.starts_with('-');
    let port = Way::Option("--port", false);
    Some(match (first.as_str(), sub) {
        ("vite", "dev" | "serve" | "preview") => Way::Option("--port", true),
        ("vite", _) if bare => Way::Option("--port", true),
        ("next", "dev" | "start") => Way::Option("-p", true),
        ("nuxt" | "nuxi" | "astro" | "vitepress", "dev" | "preview") => port,
        ("remix", "dev" | "vite:dev") | ("react-router" | "wrangler" | "fastapi", "dev") => port,
        ("ng" | "vue-cli-service" | "webpack" | "jekyll" | "trunk", "serve") => port,
        ("docusaurus", "start" | "serve") | ("expo", "start") | ("flask" | "fastapi", "run") => {
            port
        }
        ("hugo", "server" | "serve") => port,
        ("webpack-dev-server" | "uvicorn", _) => port,
        ("gatsby", "develop" | "serve") | ("storybook", "dev") => Way::Option("-p", false),
        ("rails", "server" | "s") => Way::Option("-p", false),
        ("http-server", _) => Way::Option("-p", false),
        ("streamlit", "run") => Way::Option("--server.port", false),
        ("http.server", _) => Way::Last(8000),
        ("manage.py", "runserver") => Way::Last(8000),
        _ => return None,
    })
}

const OPTIONS: &[&str] = &["--port", "-p", "-P", "--server.port", "--http-port", "-l"];
const PLACES: &[&str] = &[
    "-S",
    "--addr",
    "-addr",
    "--address",
    "--listen",
    "-listen",
    "--bind",
    "-b",
];

/// Where the command names a port: the letters of the number. `last` says
/// that the program takes a port as its last word.
fn named(words: &[Word], last: bool) -> Vec<(u16, usize, usize)> {
    let number = |text: &str| {
        let plain = !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit());
        plain.then(|| text.parse::<u16>().ok()).flatten()
    };
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| words[at].text.as_str());
        let option = before.is_some_and(|before| OPTIONS.contains(&before));
        let place = before.is_some_and(|before| PLACES.contains(&before));
        // A quoted part keeps its marks. Only a number at an end can change.
        let quoted = word.to - word.from != word.text.len();
        let text = word.text.as_str();
        let end = |digits: &str| (word.to - digits.len(), word.to);
        let hit = if let Some(port) = number(text)
            && (option || last)
        {
            Some((port, end(text)))
        } else if let Some((name, value)) = text.split_once('=')
            && (OPTIONS.contains(&name) || name == "PORT")
        {
            number(value).map(|port| (port, end(value)))
        } else if option && let Some((outside, inside)) = text.split_once(':') {
            // Docker: the port of this computer, then the one of the container.
            number(inside)
                .and(number(outside))
                .map(|port| (port, (word.from, word.from + outside.len())))
        } else if (place || last)
            && let Some((_, port)) = text.rsplit_once(':')
        {
            number(port).map(|number| (number, end(port)))
        } else {
            None
        };
        if let Some((port, (from, to))) = hit.filter(|_| !quoted) {
            found.push((port, from, to));
        }
    }
    found
}

fn texts(words: &[Word]) -> Vec<String> {
    words.iter().map(|word| word.text.clone()).collect()
}

/// Which script of the project a package manager runs.
fn script_name(words: &[String]) -> Option<(&'static str, &str)> {
    let manager = match name(words.first()?).as_str() {
        "npm" => "npm",
        "pnpm" => "pnpm",
        "yarn" => "yarn",
        "bun" => "bun",
        _ => return None,
    };
    let sub = words.get(1)?.as_str();
    let script = match sub {
        "run" | "run-script" => words.get(2)?.as_str(),
        "start" => "start",
        _ if manager != "npm" => sub,
        _ => return None,
    };
    (!script.starts_with('-')).then_some((manager, script))
}

/// Package managers show the command of a script before they run it.
fn script<'a>(name: &str, lines: &'a [String]) -> Option<&'a str> {
    let mut found = None;
    for pair in lines.windows(2) {
        let (Some(head), Some(body)) = (pair[0].strip_prefix("> "), pair[1].strip_prefix("> "))
        else {
            continue;
        };
        if head.split_whitespace().take(2).any(|word| word == name) {
            found = Some(body.trim());
        }
    }
    found.or_else(|| {
        let line = lines.iter().find_map(|line| line.strip_prefix("$ "));
        line.map(str::trim)
    })
}

/// The command that really starts, when a package manager runs a script.
struct Started {
    words: Vec<Word>,
    way: Option<Way>,
}

fn started(command: &str) -> Option<Started> {
    let words = split(last(command))?;
    let way = way(&texts(&words));
    Some(Started { words, way })
}

impl Started {
    fn ports(&self) -> Vec<(u16, usize, usize)> {
        named(&self.words, matches!(self.way, Some(Way::Last(_))))
    }

    /// The port that the program wants.
    fn port(&self) -> Option<u16> {
        match (self.ports().as_slice(), self.way) {
            ([(port, ..)], _) => Some(*port),
            ([], Some(Way::Last(port))) => Some(port),
            _ => None,
        }
    }
}

/// The port that a command wants, for a message without a number.
pub(super) fn own_port(command: &str, lines: &[String]) -> Option<u16> {
    let outer = started(command)?;
    let own = outer.port();
    own.or_else(|| {
        let texts = texts(&outer.words);
        let (_, name) = script_name(&texts)?;
        started(script(name, lines)?)?.port()
    })
}

/// The command with `free` in place of the port that is taken. `lines` is
/// what it printed, and `powershell` says which shell takes it.
pub(super) fn with_port(
    command: &str,
    lines: &[String],
    busy: u16,
    free: u16,
    powershell: bool,
) -> Option<String> {
    let command = last(command);
    let outer = started(command)?;
    let texts = texts(&outer.words);
    match outer.ports().as_slice() {
        [] => {}
        [(port, from, to)] if *port == busy => {
            return Some(format!("{}{free}{}", &command[..*from], &command[*to..]));
        }
        _ => return None,
    }
    let add = |way: Way, words: &[Word], ports: usize| match way {
        // Everything after it belongs to someone else.
        _ if words.iter().any(|word| word.text == "--") => None,
        Way::Option(_, false) | Way::Last(_) if ports > 0 => None,
        Way::Option(option, _) => Some(format!("{option} {free}")),
        Way::Last(_) => Some(free.to_string()),
    };
    if let Some((manager, name)) = script_name(&texts) {
        let inner = started(script(name, lines)?)?;
        let ports = inner.ports();
        if ports.iter().any(|(port, ..)| *port != busy) {
            return None;
        }
        let words = add(inner.way?, &inner.words, ports.len())?;
        let split = texts.iter().any(|text| text == "--");
        if manager != "npm" || split {
            return Some(format!("{command} {words}"));
        }
        // PowerShell takes the two dashes away from the script `npm`.
        let first = &outer.words[0];
        let npm = match powershell && first.text == "npm" {
            true => "npm.cmd",
            false => &command[first.from..first.to],
        };
        return Some(format!("{npm}{} -- {words}", &command[first.to..]));
    }
    let words = add(outer.way?, &outer.words, 0)?;
    Some(format!("{command} {words}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    fn with(command: &str, busy: u16) -> Option<String> {
        with_port(command, &[], busy, 4001, false)
    }

    #[test]
    fn a_port_that_the_command_names_changes_in_its_place() {
        for (command, busy, changed) in [
            ("vite --port 4000 --host", 4000, "vite --port 4001 --host"),
            ("vite --port=4000", 4000, "vite --port=4001"),
            ("./serve.sh -p 4000", 4000, "./serve.sh -p 4001"),
            ("PORT=4000 node server.js", 4000, "PORT=4001 node server.js"),
            (
                "npm run dev -- --port 4000",
                4000,
                "npm run dev -- --port 4001",
            ),
            (
                "python -m http.server 4000",
                4000,
                "python -m http.server 4001",
            ),
            (
                "python manage.py runserver 0.0.0.0:4000",
                4000,
                "python manage.py runserver 0.0.0.0:4001",
            ),
            (
                "php -S localhost:4000 -t web",
                4000,
                "php -S localhost:4001 -t web",
            ),
            (
                "docker run -p 4000:80 nginx",
                4000,
                "docker run -p 4001:80 nginx",
            ),
            ("cd web && vite --port 4000", 4000, "vite --port 4001"),
        ] {
            assert_eq!(with(command, busy).as_deref(), Some(changed), "{command}");
        }
        for command in [
            // Another number, or two of them.
            "./serve.sh -p 4100",
            "./serve.sh -p 4000 --port 4000",
            // The number isn't the port of this program.
            "node server.js 4000",
            "node proxy.js --to http://localhost:4000",
            "sleep 4000",
        ] {
            assert_eq!(with(command, 4000), None, "{command}");
        }
    }

    #[test]
    fn a_known_program_gets_its_own_option() {
        for (command, changed) in [
            ("vite", "vite --port 4001"),
            (
                "npx vite preview --host",
                "npx vite preview --host --port 4001",
            ),
            ("next dev --turbopack", "next dev --turbopack -p 4001"),
            (
                "node_modules/.bin/astro dev",
                "node_modules/.bin/astro dev --port 4001",
            ),
            ("python3 -m http.server", "python3 -m http.server 4001"),
            (
                "python manage.py runserver",
                "python manage.py runserver 4001",
            ),
            (
                "uv run uvicorn app:app --reload",
                "uv run uvicorn app:app --reload --port 4001",
            ),
            ("bundle exec rails s", "bundle exec rails s -p 4001"),
            ("ng.cmd serve", "ng.cmd serve --port 4001"),
        ] {
            assert_eq!(with(command, 4000).as_deref(), Some(changed), "{command}");
        }
        for command in [
            "node server.js",
            "vite build",
            "next build",
            "make dev",
            "./start",
            "cargo run",
            "vite | tee log",
            "vite > log",
            "vite &",
            "vite $FLAGS",
            "(cd web && vite)",
            "vite \"unfinished",
            "",
        ] {
            assert_eq!(with(command, 4000), None, "{command}");
        }
    }

    #[test]
    fn a_script_gets_the_port_only_when_its_program_is_known() {
        let npm = lines("\n> storefront@1.0.0 dev\n> vite --host\n\nError: Port 4000 is in use");
        let run = |command, lines: &[String], powershell| {
            with_port(command, lines, 4000, 4001, powershell)
        };
        let expect = |command, lines: &[String], changed: &str| {
            assert_eq!(run(command, lines, false).as_deref(), Some(changed));
        };
        expect("npm run dev", &npm, "npm run dev -- --port 4001");
        expect(
            "npm run dev -- --open",
            &npm,
            "npm run dev -- --open --port 4001",
        );
        assert_eq!(
            run("npm run dev", &npm, true).as_deref(),
            Some("npm.cmd run dev -- --port 4001")
        );
        assert_eq!(
            run("cd web; npm run dev", &npm, true).as_deref(),
            Some("npm.cmd run dev -- --port 4001")
        );
        let pnpm = lines("> storefront@1.0.0 dev D:\\Projects\\storefront\n> next dev -p 4000");
        expect("pnpm dev", &pnpm, "pnpm dev -p 4001");
        let yarn = lines("yarn run v1.22.22\n$ astro dev\nerror");
        expect("yarn dev", &yarn, "yarn dev --port 4001");
        let before = lines("> a@1 prestart\n> node check.js\n\n> a@1 start\n> tsc && vite");
        expect("npm start", &before, "npm start -- --port 4001");
        for script in [
            "node server.js",
            "vite --port 4100",
            "ng serve --port 4000",
            "concurrently \"vite\" \"node api.js\"",
            "vite & node api.js",
            "npm run serve",
        ] {
            let shown = lines(&format!("> a@1 dev\n> {script}\nfailed"));
            assert_eq!(run("npm run dev", &shown, false), None, "{script}");
        }
        // The script never showed its command.
        assert_eq!(
            run("npm run dev", &lines("Port 4000 is in use"), false),
            None
        );
    }

    #[test]
    fn a_message_without_a_number_needs_a_command_that_says_it() {
        for (command, port) in [
            ("python -m http.server", Some(8000)),
            ("python -m http.server 9000", Some(9000)),
            ("python manage.py runserver", Some(8000)),
            ("flask run --port 5050", Some(5050)),
            ("flask run", None),
            ("cargo run", None),
        ] {
            assert_eq!(own_port(command, &[]), port, "{command}");
        }
        let shown = lines("> a@1 dev\n> node server.js --port 7000");
        assert_eq!(own_port("npm run dev", &shown), Some(7000));
    }

    #[test]
    fn programs_that_show_the_words_of_others_are_known() {
        for command in [
            "cat server.log",
            "type server.log | more",
            "Get-Content .\\server.log -Tail 20",
            "cd web && git log -1",
            "\"C:\\Program Files\\Git\\bin\\git.exe\" log",
            "LC_ALL=C grep -n use server.log",
            "echo listening",
            "docker logs web",
            "ssh box npm run dev",
        ] {
            assert!(only_reads(command), "{command}");
        }
        for command in [
            "npm run dev",
            "docker run -p 80:80 nginx",
            "./cat-server",
            "node cat.js",
        ] {
            assert!(!only_reads(command), "{command}");
        }
    }
}
