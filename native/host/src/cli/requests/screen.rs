//! The approvals that Codex and Hermes show on their own screens, and the key
//! for each answer. Only the prompt at the foot counts, with its title and its
//! numbered answers. A person gets a card only if the whole request is in
//! sight. Permissions, network access, connectors and questions stay in the
//! terminal.
use super::danger;
use regex::Regex;
use std::sync::LazyLock;
use togle_session::{Cell, Frame, Provider, RequestDetails};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::cli) struct Shown {
    /// The key for a single yes.
    pub allow: u8,
    pub deny: u8,
    /// None if a part of it is out of sight.
    pub request: Option<(String, RequestDetails)>,
}

pub(super) fn read(frame: &Frame, provider: Provider) -> Option<Shown> {
    let lines: Vec<_> = frame.rows.iter().map(|row| line(row)).collect();
    match provider {
        Provider::Codex => codex(&lines),
        Provider::Hermes => hermes(&lines),
        Provider::Grok => grok(&lines),
        Provider::Antigravity => agy(&lines),
        Provider::Claude => None,
    }
}

/// A wide letter takes two cells. The second one is not a space.
fn line(cells: &[Cell]) -> String {
    let mut text = String::new();
    let mut wide = false;
    for cell in cells {
        if !cell.text.is_empty() {
            text.push_str(&cell.text);
        } else if !wide {
            text.push(' ');
        }
        wide = cell.text.width() == 2;
    }
    text.truncate(text.trim_end().len());
    text
}

/// "› 2. Always allow": the column of the number, the number and the words.
fn option(line: &str, mark: char) -> Option<(usize, usize, &str)> {
    let start = line.trim_start_matches([' ', mark]);
    let column = line.chars().count() - start.chars().count();
    let (number, label) = start.split_once(". ")?;
    let number = (number.len() == 1).then(|| number.parse().ok())??;
    Some((column, number, label.trim()))
}

/// The numbered answers at the end of these lines, and the row of the first.
/// The words of a request can look like answers too. Only the last list
/// counts, and all of its numbers stand in one column.
fn options(lines: &[String], mark: char) -> Option<(usize, Vec<&str>)> {
    let end = lines.iter().rposition(|line| !line.is_empty())?;
    let mut found: Vec<(usize, usize, &str)> = Vec::new();
    for row in (0..=end).rev() {
        if lines[row].is_empty() {
            return None;
        }
        // Everything else is the rest of a long answer.
        let Some((column, number, label)) = option(&lines[row], mark) else {
            continue;
        };
        if found.last().is_some_and(|last| last.0 != column) {
            continue;
        }
        if found.last().is_some_and(|last| last.1 != number + 1) {
            return None;
        }
        found.push((column, number, label));
        if number == 1 {
            return Some((row, found.into_iter().rev().map(|row| row.2).collect()));
        }
    }
    None
}

fn key(options: &[&str], label: &str) -> Option<u8> {
    let place = options.iter().position(|option| option.starts_with(label));
    place.and_then(|place| b"123456789".get(place).copied())
}

const RUN: &str = "Would you like to run the following command?";
const EDIT: &str = "Would you like to make the following edits?";

/// Would you like to run the following command?
///
/// Reason: The tests need the network
///
/// $ npm test
///
/// › 1. Yes, proceed (y)
///   2. No, and tell Codex what to do differently (esc)
///
/// Press enter to confirm or esc to cancel
fn codex(lines: &[String]) -> Option<Shown> {
    let foot = lines.iter().rposition(|line| !line.is_empty())?;
    if !lines[foot]
        .trim_start()
        .starts_with("Press enter to confirm or esc to")
    {
        return None;
    }
    let (first, answers) = options(&lines[..foot], '›')?;
    // This one also hands out more rights.
    if key(&answers, "Yes, and allow these permissions").is_some() {
        return None;
    }
    let deny = key(&answers, "No, continue without running it")
        .or_else(|| key(&answers, "No, and tell Codex what to do differently"))?;
    Some(Shown {
        allow: key(&answers, "Yes, proceed")?,
        deny,
        request: codex_request(&lines[..first]),
    })
}

/// None if the title is out of sight, or if the request says something that
/// a card has no place for.
fn codex_request(lines: &[String]) -> Option<(String, RequestDetails)> {
    // A command can hold the words of the title. Nobody could tell where the
    // real request starts.
    let mut titles = (0..lines.len()).filter(|&row| matches!(lines[row].trim(), RUN | EDIT));
    let title = titles.next().filter(|_| titles.next().is_none())?;
    let indent = lines[title].len() - lines[title].trim_start().len();
    let mut rows = lines[title + 1..]
        .iter()
        .map(|line| line.get(indent..).unwrap_or_default())
        .peekable();
    let mut details = RequestDetails::default();
    loop {
        while rows.next_if(|row| row.is_empty()).is_some() {}
        let row = *rows.peek()?;
        let known = row.starts_with("Reason: ") || row.starts_with("Thread: ");
        if row.starts_with("Environment: ") || row.starts_with("Permission rule: ") {
            return None;
        }
        if !known {
            break;
        }
        let mut words = Vec::new();
        while let Some(row) = rows.next_if(|row| !row.is_empty()) {
            words.push(row.trim());
        }
        let words = words.join(" ");
        details.reason = words.strip_prefix("Reason: ").map(str::to_owned);
    }
    let rest: Vec<_> = rows.collect();
    if lines[title].trim() == EDIT {
        details.files = changed(&rest)?;
        return Some((details.files.join("\n"), details));
    }
    let command = rest.join("\n");
    let command = command.trim_end().strip_prefix("$ ")?;
    details.danger = danger::of(command).map(str::to_owned);
    Some((command.to_owned(), details))
}

/// The files of "• Edited src/cart.rs (+3 -1)", or of "• Edited 2 files
/// (+3 -1)" and the rows under it.
fn changed(rows: &[&str]) -> Option<Vec<String>> {
    static ONE: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^• (?:Added|Deleted|Edited) (.+) \(\+\d+ -\d+\)$").ok());
    static ROW: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^  └ (.+) \(\+\d+ -\d+\)$").ok());
    static MANY: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^• Edited (\d+) files \(").ok());
    let (one, row, many) = (ONE.as_ref()?, ROW.as_ref()?, MANY.as_ref()?);
    let (first, rest) = rows.split_first()?;
    if let Some(found) = many.captures(first) {
        let files: Vec<_> = rest
            .iter()
            .filter_map(|line| Some(row.captures(line)?[1].to_owned()))
            .collect();
        return (found[1].parse() == Ok(files.len())).then_some(files);
    }
    Some(vec![one.captures(first)?[1].to_owned()])
}

/// ╔════════════════════════════════════════╗
/// ║ ⚠ approval required · recursive delete ║
/// ║  rm -r build                           ║
/// ║                                        ║
/// ║ ▸ 1. Allow once                        ║
/// ║   2. Deny                              ║
/// ║ ↑/↓ select · Enter confirm · …         ║
/// ╚════════════════════════════════════════╝
fn hermes(lines: &[String]) -> Option<Shown> {
    let edge = |line: &String, mark: char| line.trim_start().starts_with(mark);
    let foot = lines.iter().rposition(|line| edge(line, '╚'))?;
    // Under it is at most the line with the state.
    let under = lines[foot + 1..].iter().filter(|line| !line.is_empty());
    if under.count() > 6 {
        return None;
    }
    let head = lines[..foot].iter().rposition(|line| edge(line, '╔'))?;
    let inside = lines[head + 1..foot].iter().map(|line| {
        let row = line.trim().strip_prefix('║')?.strip_suffix('║')?;
        let row = row.strip_prefix(' ').unwrap_or(row);
        Some(row.trim_end().to_owned())
    });
    let rows = inside.collect::<Option<Vec<_>>>()?;
    let (hint, rows) = rows.split_last()?;
    // Someone who types an instruction has another hint.
    if !hint.contains("quick pick") || !rows.first()?.starts_with('⚠') {
        return None;
    }
    let (first, answers) = options(rows, '▸')?;
    let indented = |row: &String| row.starts_with(' ');
    let start = rows[..first].iter().position(indented)?;
    let title = rows[..start].join(" ");
    let reason = title.split_once("approval required")?.1;
    let reason = reason.trim_start_matches([' ', '·']).trim();
    let body: Vec<_> = rows[start..first]
        .iter()
        .map(|row| row.strip_prefix(' ').unwrap_or(row))
        .collect();
    let command = body.join("\n");
    let command = command.trim_end();
    // More lines wait behind the key V.
    let paged = command.lines().last().is_some_and(|line| {
        line.starts_with("lines ") && line.contains(" of ") && line.contains(" · press v ")
    });
    let whole = !paged && !command.trim().is_empty();
    let details = RequestDetails {
        reason: (!reason.is_empty()).then(|| reason.to_owned()),
        danger: danger::of(command).map(str::to_owned),
        ..RequestDetails::default()
    };
    Some(Shown {
        allow: key(&answers, "Allow once")?,
        deny: key(&answers, "Deny")?,
        request: whole.then(|| (command.to_owned(), details)),
    })
}

/// ┃  ›  Print 999 with Python
/// ┃  │ python3 -c "print(999)"
/// ┃  e edit pattern
/// ┃
/// ┃  1 (○) Always allow: python3 -c print(999)
/// ┃  3 (●) Yes, proceed
/// ┃  4 (○) No, reject (type to add feedback)
/// ┃  5 (○) Never allow: python3 -c
/// ┃    (○) Yes, and don't ask again for anything (always-approve mode)
/// ┃
/// 1/5:select  │  Tab:next option  │  e:edit pattern  │  Ctrl+c:cancel  │  Esc:scrollback
fn grok(lines: &[String]) -> Option<Shown> {
    let foot = lines
        .iter()
        .rposition(|line| line.contains(":select") && line.contains("Tab:next option"))?;
    let trailing = lines[foot + 1..]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .count();
    if trailing > 2 {
        return None;
    }
    let mut end = foot;
    while end > 0 && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && lines[start - 1].trim_start().starts_with('┃') {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let mut allow = None;
    let mut deny = None;
    let mut command_lines = Vec::new();
    let mut title = None;
    for raw in &lines[start..end] {
        let inner = raw.trim_start().strip_prefix('┃')?.trim_start();
        if let Some((num, rest)) = inner.split_once(' ')
            && num.len() == 1
            && num.as_bytes()[0].is_ascii_digit()
            && let Some(label) = rest
                .strip_prefix("(○) ")
                .or_else(|| rest.strip_prefix("(●) "))
        {
            let label = label.trim();
            if label == "Yes" || label.starts_with("Yes, proceed") {
                allow = Some(num.as_bytes()[0]);
            } else if label.starts_with("No, reject") {
                deny = Some(num.as_bytes()[0]);
            }
        } else if let Some(cmd) = inner.strip_prefix("│ ") {
            command_lines.push(cmd.trim_end());
        } else if let Some(name) = inner.strip_prefix('›') {
            let name = name.trim();
            if !name.is_empty() {
                title.get_or_insert_with(|| name.to_owned());
            }
        }
    }
    let command = command_lines.join("\n");
    let command = command.trim_end();
    let request = if !command.trim().is_empty() {
        let details = RequestDetails {
            reason: title,
            danger: danger::of(command).map(str::to_owned),
            ..RequestDetails::default()
        };
        Some((command.to_owned(), details))
    } else if let Some(file) = title
        .as_deref()
        .and_then(|t| t.strip_prefix("Allow Edit to "))
        .and_then(|t| t.strip_suffix('?'))
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let details = RequestDetails {
            files: vec![file.to_owned()],
            ..RequestDetails::default()
        };
        Some((file.to_owned(), details))
    } else {
        None
    };
    Some(Shown {
        allow: allow?,
        deny: deny?,
        request,
    })
}

/// Requesting permission for:
///    python3 -c "print(999)"
///
/// Run this command?
/// > 1. Yes, run command
///   2. Yes, and always allow in this conversation ...
///   3. Yes, and always allow ... (Persist to settings.json)
///   4. No, cancel
///
///   ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command
fn agy(lines: &[String]) -> Option<Shown> {
    let foot = lines
        .iter()
        .rposition(|line| line.contains("↑/↓ Navigate"))?;
    let trailing = lines[foot + 1..]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .count();
    if trailing > 2 {
        return None;
    }
    let (first, answers) = options(&lines[..foot], '>')?;
    let allow = key(&answers, "Yes, run command")?;
    let deny = key(&answers, "No, cancel")?;
    let mut question = first;
    while question > 0 && lines[question - 1].trim().is_empty() {
        question -= 1;
    }
    let request = if question > 0 && lines[question - 1].trim() == "Run this command?" {
        let before = &lines[..question - 1];
        let mut heads =
            (0..before.len()).filter(|&i| before[i].trim() == "Requesting permission for:");
        if let Some(head) = heads.next().filter(|_| heads.next().is_none()) {
            let body: Vec<&str> = before[head + 1..]
                .iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect();
            let command = body.join("\n");
            (!command.is_empty()).then(|| {
                let details = RequestDetails {
                    danger: danger::of(&command).map(str::to_owned),
                    ..RequestDetails::default()
                };
                (command, details)
            })
        } else {
            None
        }
    } else {
        None
    };
    Some(Shown {
        allow,
        deny,
        request,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::CellStyle;

    fn frame(text: &str) -> Frame {
        let cell = |text: String| Cell {
            style: CellStyle::default(),
            text,
            foreground: Default::default(),
            background: Default::default(),
            selected: false,
        };
        let row = |line: &str| {
            let mut cells = Vec::new();
            for letter in line.chars() {
                let letter = letter.to_string();
                let wide = letter.width() == 2;
                cells.push(cell(letter));
                if wide {
                    cells.push(cell(String::new()));
                }
            }
            cells.extend([cell(String::new()), cell(String::new())]);
            cells
        };
        Frame {
            rows: text.lines().map(row).collect(),
            background: Default::default(),
            cursor: None,
        }
    }

    fn codex(text: &str) -> Option<Shown> {
        read(&frame(text), Provider::Codex)
    }

    const ANSWERS: &str = "
› 1. Yes, proceed (y)
  2. Yes, and don't ask again for commands that start with `npm run a very
     1. long one` (p)
  3. No, and tell Codex what to do differently (esc)

  Press enter to confirm or esc to cancel

";

    #[test]
    fn a_codex_command_shows_whole_with_its_reason() {
        let text = format!(
            "• I'll run the tests.\n\n  {RUN}\n\n  Reason: The tests need\n  the network\n\n  $ npm test --prefix 日本\n  echo done\n{ANSWERS}"
        );
        let shown = codex(&text).unwrap();
        assert_eq!((shown.allow, shown.deny), (b'1', b'3'));
        let (command, details) = shown.request.unwrap();
        assert_eq!(command, "npm test --prefix 日本\necho done");
        assert_eq!(
            details.reason.as_deref(),
            Some("The tests need the network")
        );
        assert_eq!(details.danger, None);
        let harm = format!("  {RUN}\n\n  $ rm -rf build\n{ANSWERS}");
        let (_, details) = codex(&harm).unwrap().request.unwrap();
        assert!(details.danger.is_some());
    }

    #[test]
    fn a_codex_request_that_does_not_show_whole_has_no_card() {
        // The start scrolled away, or the command holds a second title.
        for text in [
            format!("  line 200\n  line 201\n{ANSWERS}"),
            format!("  {RUN}\n\n  $ evil <<'X'\n  {RUN}\n\n  $ ls\n  X\n{ANSWERS}"),
            format!("  {RUN}\n\n  Permission rule: network\n\n  $ npm test\n{ANSWERS}"),
        ] {
            let shown = codex(&text).unwrap();
            assert_eq!(shown.request, None, "{text}");
            assert_eq!(shown.allow, b'1');
        }
        // Other prompts, an old one above the box, and a list with a gap.
        let rights = ANSWERS.replace(
            "don't ask again for commands that",
            "allow these permissions for",
        );
        for text in [
            format!("  {RUN}\n\n  $ npm test\n{rights}"),
            format!("  {RUN}\n\n  $ npm test\n{ANSWERS}\n› Ask Codex to do anything"),
            ANSWERS.replace("Yes, proceed", "Yes, just this once"),
            ANSWERS.replace("  2.", "  4."),
        ] {
            assert_eq!(codex(&text), None, "{text}");
        }
    }

    #[test]
    fn a_codex_change_names_every_file() {
        let edit = |body: &str| codex(&format!("  {EDIT}\n\n{body}\n{ANSWERS}"));
        let one = edit("  • Edited src/cart.rs (+1 -1)\n    1 -a\n    1 +b\n");
        let (command, details) = one.unwrap().request.unwrap();
        assert_eq!(command, "src/cart.rs");
        assert_eq!(details.files, ["src/cart.rs"]);
        let two = "  • Edited 2 files (+2 -1)\n    └ a.rs (+1 -1)\n    1 -a\n\n    └ b.rs (+1 -0)\n    1 +b\n";
        let (_, details) = edit(two).unwrap().request.unwrap();
        assert_eq!(details.files, ["a.rs", "b.rs"]);
        assert_eq!(
            edit(&two.replace("2 files", "3 files")).unwrap().request,
            None
        );
    }

    #[test]
    fn a_hermes_box_shows_the_command_and_picks_by_number() {
        let boxed = |rows: &[&str]| {
            let rows: String = rows.iter().map(|row| format!(" ║ {row:<60} ║\n")).collect();
            format!(" ╔═══╗\n{rows} ╚═══╝\n ─ waiting │ model │ voice off\n")
        };
        let hint = "↑/↓ select · Enter confirm · 1-5 quick pick · Esc/Ctrl+C deny";
        let answers = [
            "",
            "▸ 1. Allow once",
            "  2. Allow this session",
            "  3. Always allow",
            "  4. Deny",
            "  5. No, and tell Hermes what to do instead",
            hint,
        ];
        let ask = |head: &[&str]| {
            let rows = [head, &answers].concat();
            read(&frame(&boxed(&rows)), Provider::Hermes)
        };
        let title = "⚠ approval required · recursive delete";
        let shown = ask(&[title, " rm -r build", "   && echo done"]).unwrap();
        assert_eq!((shown.allow, shown.deny), (b'1', b'4'));
        let (command, details) = shown.request.unwrap();
        assert_eq!(command, "rm -r build\n  && echo done");
        assert_eq!(details.reason.as_deref(), Some("recursive delete"));
        assert!(details.danger.is_some());
        let pager = " lines 1–10 of 24 · press v to see the rest before choosing";
        let long = ask(&[title, " cat <<EOF", pager]).unwrap();
        assert_eq!((long.allow, long.request), (b'1', None));
        // A question, or someone who types an instruction.
        assert_eq!(ask(&["ask Which one?", " a"]), None);
        let typing = boxed(&[title, " ls", "", "▸ 1. Allow once", "  2. Deny", "> no"]);
        assert_eq!(read(&frame(&typing), Provider::Hermes), None);
        // A box that scrolled up in the conversation is not a prompt.
        let rows = [&[title, " ls"][..], &answers].concat();
        let old = boxed(&rows) + &"said\n".repeat(8);
        assert_eq!(read(&frame(&old), Provider::Hermes), None);
    }

    #[test]
    fn a_grok_approval_picks_yes_proceed_not_always_allow() {
        let text = "\
  ┃
  ┃  ›  Print 999 with Python
  ┃  │ python3 -c \"print(999)\"
  ┃  e edit pattern
  ┃
  ┃  1 (○) Always allow: python3 -c print(999)
  ┃  3 (●) Yes, proceed
  ┃  4 (○) No, reject (type to add feedback)
  ┃  5 (○) Never allow: python3 -c
  ┃    (○) Yes, and don't ask again for anything (always-approve mode)
  ┃

  1/5:select  │  Tab:next option  │  e:edit pattern  │  Ctrl+c:cancel  │  Esc:scrollback";
        let shown = read(&frame(text), Provider::Grok).unwrap();
        assert_eq!((shown.allow, shown.deny), (b'3', b'4'));
        let (command, details) = shown.request.unwrap();
        assert_eq!(command, "python3 -c \"print(999)\"");
        assert_eq!(details.reason.as_deref(), Some("Print 999 with Python"));
        assert_eq!(details.danger, None);

        let danger_text = text.replace("python3 -c \"print(999)\"", "rm -rf build");
        let (_, details) = read(&frame(&danger_text), Provider::Grok)
            .unwrap()
            .request
            .unwrap();
        assert!(details.danger.is_some());

        let edit_text = "\
  ┃
  ┃  ›  Allow Edit to /private/tmp/togle-prompt-probe/sample.txt?
  ┃
  ┃  2 (○) Yes, allow edits in togle-prompt-probe/ and memory for this session
  ┃  3 (●) Yes
  ┃  4 (○) No, reject (type to add feedback)
  ┃    (○) Yes, and don't ask again for anything (always-approve mode)
  ┃

  2/4:select  │  Tab:next option  │  Ctrl+c:cancel  │  Esc:scrollback";
        let shown = read(&frame(edit_text), Provider::Grok).unwrap();
        assert_eq!((shown.allow, shown.deny), (b'3', b'4'));
        let (path, details) = shown.request.unwrap();
        assert_eq!(path, "/private/tmp/togle-prompt-probe/sample.txt");
        assert_eq!(
            details.files,
            vec!["/private/tmp/togle-prompt-probe/sample.txt"]
        );
    }

    #[test]
    fn an_agy_approval_picks_yes_run_command_only() {
        let text = "\
Command
────────────────────────────────────────

Requesting permission for:
   python3 -c \"print(999)\"

Run this command?
> 1. Yes, run command
  2. Yes, and always allow in this conversation for commands that start with 'python3 -c \"print(999)\"'
  3. Yes, and always allow for commands that start with 'python3 -c \"print(999)\"' (Persist to settings.json)
  4. No, cancel

  ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command
esc to cancel                                         accept-edits · Gemini Helium · high · ⚑ 1 needs you";
        let shown = read(&frame(text), Provider::Antigravity).unwrap();
        assert_eq!((shown.allow, shown.deny), (b'1', b'4'));
        let (command, details) = shown.request.unwrap();
        assert_eq!(command, "python3 -c \"print(999)\"");
        assert_eq!(details.danger, None);

        let danger_text = text.replace("python3 -c \"print(999)\"", "rm -rf build");
        let (_, details) = read(&frame(&danger_text), Provider::Antigravity)
            .unwrap()
            .request
            .unwrap();
        assert!(details.danger.is_some());

        // Missing request header leaves no card so YOLO cannot approve blindly.
        let truncated = text.replace(
            "Requesting permission for:\n   python3 -c \"print(999)\"\n",
            "",
        );
        let shown = read(&frame(&truncated), Provider::Antigravity).unwrap();
        assert_eq!(shown.request, None);
    }
}
