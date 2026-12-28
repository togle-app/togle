//! Commands that run on after someone stopped the agent. Codex can end its
//! turn and leave the command it started at work. A second press ends that
//! command and everything it started.
use std::{
    collections::BTreeSet,
    time::{Duration, Instant, SystemTime},
};

/// How often the programs of a stopped agent are looked through.
const LOOK: Duration = Duration::from_secs(2);
const HELPERS: Duration = Duration::from_secs(12);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Process {
    pid: u32,
    parent: u32,
    name: String,
    started: SystemTime,
}

/// Agents run a command through a shell. Their other helpers are programs of
/// their own, and they start with the agent.
fn shell(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.trim_start_matches('-');
    matches!(
        name.strip_suffix(".exe").unwrap_or(name),
        "powershell" | "pwsh" | "cmd" | "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish"
    )
}

/// Everything below `root`, parents before the programs they started.
fn below(all: &[Process], root: u32) -> Vec<&Process> {
    let mut seen = BTreeSet::from([root]);
    let mut found: Vec<&Process> = Vec::new();
    let mut next = vec![(root, SystemTime::UNIX_EPOCH)];
    while let Some((parent, since)) = next.pop() {
        for child in all {
            // Windows gives the number of an ended program to a new one.
            if child.parent == parent && child.started >= since && seen.insert(child.pid) {
                found.push(child);
                next.push((child.pid, child.started));
            }
        }
    }
    found
}

/// The outermost shells that the agent started between two moments. The one
/// that started a command also holds what the command started.
fn commands(all: &[Process], agent: u32, from: SystemTime, to: SystemTime) -> Vec<&Process> {
    let slack = Duration::from_secs(2);
    let from = from.checked_sub(slack).unwrap_or(from);
    let found = below(all, agent);
    let shells = found
        .iter()
        .filter(|p| shell(&p.name) && (from..=to + slack).contains(&p.started));
    let shells: Vec<_> = shells.copied().collect();
    let inside: BTreeSet<u32> = shells
        .iter()
        .flat_map(|shell| below(all, shell.pid))
        .map(|process| process.pid)
        .collect();
    let outermost = |shell: &&Process| !inside.contains(&shell.pid);
    shells.into_iter().filter(outermost).collect()
}

fn same(a: &Process, b: &Process) -> bool {
    // macOS tells whole seconds only.
    let apart = a.started.duration_since(b.started);
    let apart = apart.unwrap_or_else(|error| error.duration());
    a.pid == b.pid && apart <= Duration::from_secs(2)
}

/// Ends a program with everything it started, and says whether it is gone.
/// Outside Windows the program can close by itself first.
pub(crate) fn end_tree(pid: u32, patience: Duration) -> bool {
    let all = system::list();
    let Some(program) = all.iter().find(|process| process.pid == pid) else {
        return true;
    };
    let gone = |limit: Duration| {
        let since = Instant::now();
        while system::list().iter().any(|process| same(process, program)) {
            if since.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    };
    #[cfg(unix)]
    if i32::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(pid, libc::SIGTERM) } == 0) {
        gone(patience / 2);
    }
    let now = system::list();
    // The program goes first, so that it cannot start the next one.
    for process in std::iter::once(program).chain(below(&all, pid)) {
        if now.iter().any(|left| same(left, process)) {
            system::end(process);
        }
    }
    gone(patience)
}

/// Whether a program runs that has started another one.
pub(crate) fn has_started(pid: u32) -> bool {
    !below(&system::list(), pid).is_empty()
}

#[cfg(target_os = "macos")]
pub(crate) fn started_millis(pid: u32) -> Option<u64> {
    let start = system::one(pid)?.started;
    start
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .ok()
}

/// The file of a program of this user, or at least its name.
pub(crate) fn program(pid: u32) -> Option<String> {
    let mut all = system::list().into_iter();
    all.find(|process| process.pid == pid)
        .map(|process| process.name)
}

/// A program with the ones that started it, from the last to the first that
/// still runs. Empty when nobody can say anything about it.
pub(crate) fn above(pid: u32) -> Vec<Above> {
    #[cfg(windows)]
    let all = system::list();
    #[cfg(windows)]
    let find = |pid| all.iter().find(|process| process.pid == pid).cloned();
    #[cfg(unix)]
    let find = system::one;
    chain(find, pid)
}

/// One program of such a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Above {
    pub pid: u32,
    pub name: String,
}

fn chain(find: impl Fn(u32) -> Option<Process>, pid: u32) -> Vec<Above> {
    let mut row: Vec<Above> = Vec::new();
    let mut next = find(pid);
    while let Some(process) = next {
        row.push(Above {
            pid: process.pid,
            name: process.name,
        });
        // Windows gives the number of an ended program to a new one, and macOS
        // tells whole seconds only.
        let latest = process.started + Duration::from_secs(2);
        next = find(process.parent)
            .filter(|parent| parent.started <= latest)
            .filter(|parent| row.iter().all(|known| known.pid != parent.pid));
    }
    row
}

/// The words that a program was started with.
pub(crate) fn words(pid: u32) -> Option<Vec<String>> {
    system::words(pid)
}

/// Splits a command line the way a person reads it.
#[cfg(not(target_os = "linux"))]
fn split(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut quoted = false;
    for letter in line.chars() {
        match letter {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            _ if letter.is_whitespace() && !quoted => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

/// The last turn that someone stopped, while commands of it may still run.
#[derive(Default)]
pub(crate) struct Stopped {
    /// Since when the agent works, and the keys that had stopped it before.
    turn: Option<(SystemTime, u64)>,
    /// The stopped turn, from its start to the key.
    stopped: Option<(SystemTime, SystemTime)>,
    looked: Option<(Instant, bool)>,
}

impl Stopped {
    /// Follows the agent. `presses` counts the keys that stop it. `asked` is
    /// when the last request went in, in case nobody looked at that time.
    pub fn watch(&mut self, working: bool, presses: u64, asked: Option<SystemTime>) {
        self.see(working, presses, asked, SystemTime::now());
    }

    fn see(&mut self, working: bool, presses: u64, asked: Option<SystemTime>, now: SystemTime) {
        match &mut self.turn {
            Some((since, before)) => {
                if *before != presses {
                    *before = presses;
                    let from = asked.map_or(*since, |asked| asked.min(*since));
                    self.stopped = Some((from, now));
                    self.looked = None;
                }
                if !working {
                    self.turn = None;
                }
            }
            None if working => {
                *self = Self {
                    turn: Some((now, presses)),
                    ..Self::default()
                };
            }
            None => {}
        }
    }

    /// Whether a command of the stopped turn still runs.
    pub fn left(&mut self, agent: u32) -> bool {
        let Some((from, to)) = self.stopped else {
            return false;
        };
        if let Some((at, left)) = self.looked
            && at.elapsed() < LOOK
        {
            return left;
        }
        let all = system::list();
        let left = !commands(&all, agent, settled(&all, agent, from), to).is_empty();
        self.looked = Some((Instant::now(), left));
        if !left {
            // It does not start again without another turn.
            self.stopped = None;
        }
        left
    }

    /// Ends them and says how many there were. With `since`, the agent said
    /// itself that a command of any turn from then on still runs.
    pub fn end(&mut self, agent: u32, since: Option<SystemTime>) -> usize {
        let stopped = self.stopped.take();
        let turn = since.map(|since| (since, SystemTime::now())).or(stopped);
        let Some((from, to)) = turn else {
            return 0;
        };
        let all = system::list();
        end(&all, agent, settled(&all, agent, from), to)
    }
}

/// An agent starts its own helpers through a shell too, right after it opens.
fn settled(all: &[Process], agent: u32, from: SystemTime) -> SystemTime {
    let opened = all.iter().find(|process| process.pid == agent);
    opened.map_or(from, |agent| from.max(agent.started + HELPERS))
}

fn end(all: &[Process], agent: u32, from: SystemTime, to: SystemTime) -> usize {
    let commands = commands(all, agent, from, to);
    for command in &commands {
        // The shell goes first, so that it cannot start the next program.
        for process in std::iter::once(*command).chain(below(all, command.pid)) {
            system::end(process);
        }
    }
    commands.len()
}

#[cfg(windows)]
mod system {
    use super::Process;
    use std::{
        mem::size_of,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        time::{Duration, SystemTime},
    };
    use windows_sys::Win32::{
        Foundation::{FILETIME, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
                TerminateProcess,
            },
        },
    };

    fn open(pid: u32, rights: u32) -> Option<OwnedHandle> {
        let raw = unsafe { OpenProcess(rights, 0, pid) };
        (!raw.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    fn started(process: &OwnedHandle) -> Option<SystemTime> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut made, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
        let raw = process.as_raw_handle();
        // The handle is open, and each value belongs to this call.
        let read =
            unsafe { GetProcessTimes(raw, &mut made, &mut exit, &mut kernel, &mut user) } != 0;
        let ticks = u64::from(made.dwHighDateTime) << 32 | u64::from(made.dwLowDateTime);
        // From 1601 to 1970, in steps of 100 ns.
        let ticks = ticks.checked_sub(116_444_736_000_000_000)?;
        read.then(|| SystemTime::UNIX_EPOCH + Duration::from_micros(ticks / 10))
    }

    pub fn list() -> Vec<Process> {
        let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if raw == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
        let raw = snapshot.as_raw_handle();
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut all = Vec::new();
        let mut more = unsafe { Process32FirstW(raw, &mut entry) } != 0;
        while more {
            let pid = entry.th32ProcessID;
            // Programs of other people and of the system stay out.
            let open = open(pid, PROCESS_QUERY_LIMITED_INFORMATION);
            if let Some(started) = open.as_ref().and_then(started) {
                let end = entry.szExeFile.iter().position(|c| *c == 0);
                let name = &entry.szExeFile[..end.unwrap_or(entry.szExeFile.len())];
                all.push(Process {
                    pid,
                    parent: entry.th32ParentProcessID,
                    name: String::from_utf16_lossy(name),
                    started,
                });
            }
            more = unsafe { Process32NextW(raw, &mut entry) } != 0;
        }
        all
    }

    pub fn words(pid: u32) -> Option<Vec<String>> {
        use windows_sys::{
            Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
            Win32::Foundation::UNICODE_STRING,
        };
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        // The answer is a UNICODE_STRING that points at the letters behind it.
        let mut answer = vec![0_u64; 16 * 1024];
        let mut size = 0;
        let status = unsafe {
            NtQueryInformationProcess(
                process.as_raw_handle(),
                ProcessCommandLineInformation,
                answer.as_mut_ptr().cast(),
                (answer.len() * size_of::<u64>()) as u32,
                &mut size,
            )
        };
        if status < 0 {
            return None;
        }
        let bytes: Vec<u8> = answer.iter().flat_map(|part| part.to_ne_bytes()).collect();
        let length = usize::from(u16::from_ne_bytes([bytes[0], bytes[1]]));
        let letters = bytes.get(size_of::<UNICODE_STRING>()..)?.get(..length)?;
        let (words, []) = letters.as_chunks::<2>() else {
            return None;
        };
        let letters = words.iter().copied().map(u16::from_ne_bytes);
        Some(super::split(&String::from_utf16_lossy(
            &letters.collect::<Vec<_>>(),
        )))
    }

    pub fn end(process: &Process) {
        let rights = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
        if let Some(open) = open(process.pid, rights)
            && started(&open) == Some(process.started)
        {
            unsafe { TerminateProcess(open.as_raw_handle(), 1) };
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::Process;
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    fn read(pid: u32, boot: u64, rate: u64) -> Option<Process> {
        let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name stands in brackets and can hold any letter.
        let (start, end) = (text.find('(')?, text.rfind(')')?);
        let mut rest = text[end + 1..].split_whitespace();
        // An ended program stays listed until its parent has asked for it.
        let state = rest.next()?;
        let parent = rest.next().filter(|_| state != "Z")?.parse().ok()?;
        let ticks: u64 = rest.nth(17)?.parse().ok()?;
        let since = Duration::from_secs(boot) + Duration::from_millis(ticks * 1000 / rate);
        Some(Process {
            pid,
            parent,
            name: text[start + 1..end].to_owned(),
            started: SystemTime::UNIX_EPOCH + since,
        })
    }

    fn clock() -> Option<(u64, u64)> {
        let stat = fs::read_to_string("/proc/stat").ok()?;
        let boot = stat.lines().find_map(|line| line.strip_prefix("btime "))?;
        let rate = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        Some((
            boot.trim().parse().ok()?,
            u64::try_from(rate).ok().filter(|r| *r > 0)?,
        ))
    }

    pub fn list() -> Vec<Process> {
        let Some((boot, rate)) = clock() else {
            return Vec::new();
        };
        let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
        let pids = entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok());
        pids.filter_map(|pid| read(pid, boot, rate)).collect()
    }

    pub fn one(pid: u32) -> Option<Process> {
        let (boot, rate) = clock()?;
        read(pid, boot, rate)
    }

    pub fn words(pid: u32) -> Option<Vec<String>> {
        let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let words = line
            .split(|byte| *byte == 0)
            .filter(|word| !word.is_empty());
        let words = words.map(|word| String::from_utf8_lossy(word).into_owned());
        Some(words.collect())
    }

    pub fn end(process: &Process) {
        let now = clock().and_then(|(boot, rate)| read(process.pid, boot, rate));
        if now.is_some_and(|now| now.started == process.started) {
            unsafe { libc::kill(process.pid as i32, libc::SIGKILL) };
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::Process;
    use std::{
        process::Command,
        time::{Duration, SystemTime},
    };

    /// `[[days-]hours:]minutes:seconds`
    fn age(text: &str) -> Option<Duration> {
        let (days, clock) = text.split_once('-').unwrap_or(("0", text));
        let seconds = clock.split(':').try_fold(0_u64, |sum, part| {
            Some(sum * 60 + part.parse::<u64>().ok()?)
        })?;
        Some(Duration::from_secs(
            days.parse::<u64>().ok()? * 86_400 + seconds,
        ))
    }

    pub fn list() -> Vec<Process> {
        let mut ps = Command::new("/bin/ps");
        ps.args(["-A", "-o", "state=,pid=,ppid=,etime=,comm="]);
        let Ok(output) = ps.output() else {
            return Vec::new();
        };
        let now = SystemTime::now();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let row = |line: &str| {
            let mut words = line.split_whitespace();
            // An exited child stays in ps until its parent calls wait.
            // That parent may itself be waiting for takeover to finish.
            if words.next()?.starts_with('Z') {
                return None;
            }
            Some(Process {
                pid: words.next()?.parse().ok()?,
                parent: words.next()?.parse().ok()?,
                started: now.checked_sub(age(words.next()?)?)?,
                name: words.collect::<Vec<_>>().join(" "),
            })
        };
        text.lines().filter_map(row).collect()
    }

    pub fn one(pid: u32) -> Option<Process> {
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // The system writes at most `size` bytes. Zeros are a valid value.
        let info = unsafe {
            let read = libc::proc_pidinfo(
                pid.try_into().ok()?,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            );
            (read == size).then(|| info.assume_init())?
        };
        if info.pbi_status == libc::SZOMB {
            return None;
        }
        let long = info.pbi_name.iter().take_while(|letter| **letter != 0);
        let short = info.pbi_comm.iter().take_while(|letter| **letter != 0);
        let name: Vec<u8> = long.map(|letter| *letter as u8).collect();
        let name = if name.is_empty() {
            short.map(|letter| *letter as u8).collect()
        } else {
            name
        };
        Some(Process {
            pid,
            parent: info.pbi_ppid,
            started: SystemTime::UNIX_EPOCH + Duration::from_secs(info.pbi_start_tvsec),
            name: String::from_utf8_lossy(&name).into_owned(),
        })
    }

    pub fn words(pid: u32) -> Option<Vec<String>> {
        let mut ps = Command::new("/bin/ps");
        ps.args(["-ww", "-o", "args=", "-p", &pid.to_string()]);
        let output = ps.output().ok().filter(|output| output.status.success())?;
        Some(super::split(&String::from_utf8_lossy(&output.stdout)))
    }

    pub fn end(process: &Process) {
        unsafe { libc::kill(process.pid as i32, libc::SIGKILL) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, thread::sleep};

    fn at(second: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(second)
    }

    #[test]
    fn only_the_outermost_shells_of_the_stopped_turn_count() {
        let process = |pid, parent, name: &str, second| Process {
            pid,
            parent,
            name: name.into(),
            started: at(second),
        };
        let all = [
            process(10, 1, "codex.exe", 100),
            // A helper that starts with the agent, through a shell too.
            process(11, 10, "cmd.exe", 101),
            process(12, 11, "node.exe", 101),
            // The command of the stopped turn and what it started.
            process(20, 10, "PowerShell.exe", 205),
            process(21, 20, "cmd.exe", 206),
            process(22, 21, "ping.exe", 206),
            // A program that is not a command, and a later turn.
            process(30, 10, "rg.exe", 207),
            process(40, 10, "bash", 400),
            // Another program got the number of an ended parent.
            process(50, 22, "bash", 90),
            process(60, 1, "powershell.exe", 205),
        ];
        let found = |from, to| -> Vec<u32> {
            let found = commands(&all, 10, at(from), at(to));
            found.iter().map(|process| process.pid).collect()
        };
        assert_eq!(found(200, 220), [20]);
        assert_eq!(found(390, 410), [40]);
        assert!(found(300, 310).is_empty());
        let tree: BTreeSet<u32> = below(&all, 20).iter().map(|p| p.pid).collect();
        assert_eq!(tree, BTreeSet::from([21, 22]));
        let above = |pid| -> Vec<u32> {
            let find = |pid| all.iter().find(|process| process.pid == pid).cloned();
            let above = chain(find, pid).into_iter();
            above.map(|process| process.pid).collect()
        };
        assert_eq!(above(22), [22, 21, 20, 10]);
        assert_eq!(above(50), [50], "Its parent began later.");
        assert!(above(99).is_empty());
        for name in ["/bin/zsh", "-bash", "C:\\Windows\\cmd.exe", "pwsh"] {
            assert!(shell(name), "{name}");
        }
        assert!(!shell("bashful") && !shell("node.exe"));
    }

    #[test]
    fn a_running_command_ends_with_what_it_started() {
        let before = SystemTime::now();
        // The outer shell stands for the agent.
        #[cfg(windows)]
        let mut agent = {
            use std::os::windows::process::CommandExt;
            let mut agent = Command::new("cmd.exe");
            agent.raw_arg("/d /s /c \"cmd.exe /d /c \"ping -n 60 127.0.0.1 >nul & rem\" & rem\"");
            agent
        };
        #[cfg(unix)]
        let mut agent = {
            let mut agent = Command::new("/bin/sh");
            agent.args(["-c", "/bin/sh -c 'sleep 60; true'; true"]);
            agent
        };
        let mut agent = agent.spawn().unwrap();
        let limit = Instant::now() + Duration::from_secs(20);
        let started = |all: &[Process]| {
            let below = below(all, agent.id());
            below.len() >= 2 && below.iter().any(|process| !shell(&process.name))
        };
        while !started(&system::list()) {
            assert!(Instant::now() < limit, "the command did not start");
            sleep(Duration::from_millis(50));
        }
        let now = SystemTime::now();
        let count = |from, to| commands(&system::list(), agent.id(), from, to).len();
        assert_eq!(count(before, now), 1);
        let hour = Duration::from_secs(3600);
        assert_eq!(count(before - 2 * hour, before - hour), 0);
        assert_eq!(end(&system::list(), agent.id(), before, now), 1);
        // Nothing holds the outer shell any more.
        while agent.try_wait().unwrap().is_none() {
            assert!(Instant::now() < limit, "the command still runs");
            sleep(Duration::from_millis(50));
        }
        let left = commands(&system::list(), agent.id(), before, now).len();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_key_during_a_turn_marks_it_as_stopped() {
        let mut turn = Stopped::default();
        turn.see(true, 4, None, at(100));
        turn.see(true, 4, None, at(110));
        assert_eq!(turn.stopped, None, "nobody pressed a key");
        turn.see(false, 5, Some(at(98)), at(120));
        assert_eq!(turn.stopped, Some((at(98), at(120))));
        // Escape at the prompt closes a list there. It stops nothing.
        turn.see(false, 6, Some(at(98)), at(130));
        assert_eq!(turn.stopped, Some((at(98), at(120))));
        turn.see(true, 6, Some(at(140)), at(141));
        assert_eq!(turn.stopped, None, "a new turn started");
        turn.see(false, 6, Some(at(140)), at(150));
        assert_eq!(turn.stopped, None, "it ended by itself");
    }

    #[test]
    fn helpers_that_open_with_the_agent_are_not_its_commands() {
        let agent = Process {
            pid: 10,
            parent: 1,
            name: "claude.exe".into(),
            started: at(100),
        };
        assert_eq!(settled(&[agent], 10, at(101)), at(112));
        assert_eq!(settled(&[], 10, at(101)), at(101));
    }
}
