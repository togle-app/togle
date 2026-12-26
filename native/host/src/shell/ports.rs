//! A development server that found its port taken. Words alone prove nothing:
//! the command has to be over, and a program has to listen on that port.
use super::{Printed, command, listeners};
use regex::Regex;
use std::sync::LazyLock;
use togle_session::shell::{Conflict, Holder, Offer};

/// What programs put in front of such a message: a time, their name in
/// brackets, or the kind of the error.
const BEFORE: &str = r"^\W{0,4}(?:(?:\[[^\]]{1,24}\]|\d[\d/:.,tz+-]*|[ap]m|npm|err!|error|fatal|panic|critical|warn(?:ing)?|uncaught|unhandled|exception|oserror|osexception|runtimeerror|docker|java\.net\.bindexception|system\.io\.ioexception|error response from daemon|failed to start server|could not start|failed to start|bind)[:.\s]*\W{0,3})*";

/// The messages of common servers. The first group is the port.
static MESSAGES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // Node, and everything that runs on it.
        r"listen eaddrinuse(?:: address already in use)?:? \S*:(\d{1,5})\s*$",
        r"(?:the )?port (\d{1,5}) (?:is|was) (?:already |currently )?(?:in use|being used|taken|occupied|allocated)\b",
        r"something is already running on port (\d{1,5})\b",
        r"is port (\d{1,5}) in use\?",
        r"web server failed to start\. port (\d{1,5}) was already in use",
        r"that port is already in use",
        // Python and Ruby.
        r"\[?(?:errno|winerror) \d+\]? error while attempting to bind on address \(.*, (\d{1,5})\)",
        r"\[?(?:errno (?:98|48|10048)|winerror 10048)\]?:? (?:address already in use|only one usage of each socket address)",
        r"address already in use - bind\(2\) for .*\bport (\d{1,5})\b",
        r"address already in use(?: \(os error \d+\))?\.?\s*$",
        // Go, PHP, .NET and Docker.
        r"listen tcp[46]? \S*:(\d{1,5}): bind: (?:address already in use|only one usage of each socket address)",
        r"failed to listen on \S*:(\d{1,5}) \(reason: address already in use",
        r"failed to bind to address \S*:(\d{1,5}): address already in use",
        r".*\bbind for \S*:(\d{1,5}) failed: port is already allocated",
    ]
    .iter()
    .map(|message| Regex::new(&format!("(?i){BEFORE}{message}")).expect("checked by a test"))
    .collect()
});

/// The program says that it goes on with another port.
static SOLVED: LazyLock<Regex> = LazyLock::new(|| {
    let words =
        r"(?i)\b(?:trying|instead|switching|falling back|using (?:available )?port|will use)\b";
    Regex::new(words).expect("checked by a test")
});

/// A line of a program that wanted a taken port, with the number when it
/// says one.
fn busy(line: &str) -> Option<Option<u16>> {
    if line.len() > 2_000 || SOLVED.is_match(line) {
        return None;
    }
    let found = MESSAGES.iter().find_map(|message| message.captures(line))?;
    match found.get(1) {
        Some(port) => port
            .as_str()
            .parse()
            .ok()
            .filter(|port| *port > 0)
            .map(Some),
        None => Some(None),
    }
}

/// The port that the last command could not take, from what it printed.
fn wanted(printed: &Printed) -> Option<u16> {
    let command = printed.command.as_deref()?;
    // A command that holds the words itself only repeats them.
    if printed.over || command::only_reads(command) || togle_session::shell::may_say_busy(command) {
        return None;
    }
    let port = printed.lines.iter().rev().find_map(|line| busy(line))?;
    port.or_else(|| command::own_port(command, &printed.lines))
}

/// Which session of Togle runs a program.
pub(crate) type Shells<'a> = &'a dyn Fn(u32) -> Option<u64>;

/// `idle` says whether nothing runs in the shell, for a prompt that changes
/// from one command to the next.
pub(crate) fn conflict(
    printed: &Printed,
    idle: impl FnOnce() -> bool,
    session: Shells<'_>,
) -> Option<Conflict> {
    let port = wanted(printed)?;
    if !printed.ready && !idle() {
        return None;
    }
    let all = listeners::all()?;
    let pids: Vec<_> = all
        .iter()
        .filter(|listener| listener.port == port)
        .map(|listener| listener.pid)
        .collect();
    if pids.is_empty() {
        return None;
    }
    let pids: Vec<u32> = pids.into_iter().flatten().collect();
    let ours = pids.iter().find_map(|pid| session(*pid));
    let holder = match ours {
        Some(session) => Holder::Session(session),
        None => pids
            .iter()
            .find_map(|pid| listeners::name(*pid))
            .map_or(Holder::Unknown, Holder::Program),
    };
    let powershell = printed.prompt.starts_with("PS ");
    let offer = match listeners::next_free(port, &all) {
        None => Offer::Full,
        Some(free) => {
            let words = printed.command.as_deref().unwrap_or_default();
            match command::with_port(words, &printed.lines, port, free, powershell) {
                Some(command) => Offer::Command {
                    port: free,
                    command,
                },
                None => Offer::Unknown { port: Some(free) },
            }
        }
    };
    Some(Conflict {
        number: printed.number,
        port,
        holder,
        offer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener};

    fn printed(command: &str, lines: &str) -> Printed {
        Printed {
            number: 4,
            prompt: "PS D:\\Projects\\storefront>".into(),
            command: Some(command.into()),
            lines: lines.lines().map(str::to_owned).collect(),
            ready: true,
            ..Printed::default()
        }
    }

    #[test]
    fn the_messages_of_common_servers_name_the_port() {
        for (line, port) in [
            (
                "Error: listen EADDRINUSE: address already in use :::3000",
                Some(3000),
            ),
            (
                "Error: listen EADDRINUSE: address already in use 127.0.0.1:3000",
                Some(3000),
            ),
            (" ⨯ Failed to start server", None),
            ("Uncaught Error: listen EADDRINUSE :::3000", Some(3000)),
            (
                "[0] Error: listen EADDRINUSE: address already in use ::1:3000",
                Some(3000),
            ),
            ("error when starting dev server:", None),
            ("Error: Port 5173 is already in use", Some(5173)),
            (
                "Port 4200 is already in use. Use '--port' to specify a different port.",
                Some(4200),
            ),
            ("Something is already running on port 3000.", Some(3000)),
            (
                "error: Failed to start server. Is port 3000 in use?",
                Some(3000),
            ),
            (
                "ERROR:    [Errno 98] error while attempting to bind on address ('127.0.0.1', 8000): address already in use",
                Some(8000),
            ),
            (
                "Port 5000 is in use by another program. Either identify and stop that program, or start the server with a different port.",
                Some(5000),
            ),
            (
                "2026/12/25 10:11:12 listen tcp :8080: bind: address already in use",
                Some(8080),
            ),
            (
                "panic: listen tcp 0.0.0.0:8080: bind: Only one usage of each socket address (protocol/network address/port) is normally permitted.",
                Some(8080),
            ),
            (
                "Address already in use - bind(2) for \"127.0.0.1\" port 3000 (Errno::EADDRINUSE)",
                Some(3000),
            ),
            (
                "[Fri Dec 25 10:11:12 2026] Failed to listen on localhost:8000 (reason: Address already in use)",
                Some(8000),
            ),
            (
                "Failed to listen on localhost:8000 (reason: Address already in use)",
                Some(8000),
            ),
            (
                "Unhandled exception. System.IO.IOException: Failed to bind to address http://127.0.0.1:5000: address already in use.",
                Some(5000),
            ),
            (
                "Web server failed to start. Port 8080 was already in use.",
                Some(8080),
            ),
            (
                "docker: Error response from daemon: driver failed programming external connectivity on endpoint web (1f): Bind for 0.0.0.0:8080 failed: port is already allocated.",
                Some(8080),
            ),
        ] {
            assert_eq!(busy(line).flatten(), port, "{line}");
        }
        for line in [
            "OSError: [Errno 98] Address already in use",
            "OSError: [WinError 10048] Only one usage of each socket address (protocol/network address/port) is normally permitted",
            "Error: That port is already in use.",
        ] {
            assert_eq!(busy(line), Some(None), "{line}");
        }
    }

    #[test]
    fn words_that_only_look_like_that_error_name_nothing() {
        for line in [
            "Port 5173 is in use, trying another one...",
            "⚠ Port 3000 is in use by process 812, using available port 3001 instead.",
            "✓ says that port 3000 is already in use (4 ms)",
            "  it('fails with EADDRINUSE :::3000')",
            "// Error: listen EADDRINUSE: address already in use :::3000 comes from Node",
            "See the FAQ: address already in use",
            "Port 3000 is free",
            "Port 99999 is already in use",
            "Port 0 is already in use",
            "The seat 3000 is already in use",
            "Local: http://localhost:3000",
        ] {
            assert_eq!(busy(line).flatten(), None, "{line}");
        }
        let error = "Error: listen EADDRINUSE: address already in use :::3000";
        for command in [
            "cat server.log",
            "echo \"Error: listen EADDRINUSE: address already in use :::3000\"",
            "node -e \"console.log('Port 3000 is already in use')\"",
        ] {
            assert_eq!(wanted(&printed(command, error)), None, "{command}");
        }
        assert_eq!(wanted(&printed("npm run dev", error)), Some(3000));
        let over = Printed {
            over: true,
            ..printed("npm run dev", error)
        };
        assert_eq!(wanted(&over), None);
        let nameless = Printed {
            command: None,
            ..printed("", error)
        };
        assert_eq!(wanted(&nameless), None);
    }

    #[test]
    fn a_program_has_to_listen_there_and_the_command_has_to_be_over() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let line = format!("Error: Port {port} is already in use");
        let run = printed(&format!("vite --port {port}"), &line);
        let nobody = |_| None;
        let found = conflict(&run, || false, &nobody).unwrap();
        assert_eq!((found.number, found.port), (4, port));
        assert!(matches!(&found.holder, Holder::Program(name) if name.starts_with("togle")));
        let Offer::Command {
            port: free,
            command,
        } = found.offer
        else {
            panic!("{:?}", found.offer);
        };
        assert!(free > port);
        assert_eq!(command, format!("vite --port {free}"));
        let ours = |pid| (pid == std::process::id()).then_some(12);
        let found = conflict(&run, || false, &ours).unwrap();
        assert_eq!(found.holder, Holder::Session(12));
        let unknown = printed("node server.js", &line);
        let found = conflict(&unknown, || false, &nobody).unwrap();
        assert!(matches!(found.offer, Offer::Unknown { port: Some(_) }));
        let runs = Printed {
            ready: false,
            ..run.clone()
        };
        assert_eq!(conflict(&runs, || false, &nobody), None);
        assert!(conflict(&runs, || true, &nobody).is_some());
        drop(server);
        assert_eq!(conflict(&run, || true, &nobody), None);
    }
}
