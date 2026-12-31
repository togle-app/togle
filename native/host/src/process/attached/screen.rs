//! The prompt is below the suggestions and earlier turns. Only consider a
//! highlighted suggestion while the current editor contains a slash command.
use crate::cli::prompt;
use togle_session::{Frame, Provider};

#[derive(Clone, Default)]
pub(in crate::process) struct Editor {
    pub prompt: String,
    faint: bool,
    pub idle: bool,
    pub message: bool,
    pub dismissal: bool,
    pub highlighted: Option<String>,
}

impl Editor {
    pub fn read(frame: &Frame, provider: Provider) -> Self {
        Self::from_rows(&prompt::rows(frame), frame, provider)
    }

    /// The terminal drew something after this. The line counts as empty then,
    /// so that no key leaves the agent by mistake.
    pub fn outdated(mut self) -> Self {
        self.faint = true;
        self.message = false;
        self.dismissal = false;
        self
    }

    pub fn empty(&self) -> bool {
        self.prompt.is_empty() || self.faint || prompt::placeholder(&self.prompt)
    }

    fn from_rows(rows: &[String], frame: &Frame, provider: Provider) -> Self {
        // Require Claude's own menu title and footer together. Never
        // reclassify an ambiguous Escape or an active interrupt.
        let menu = provider == Provider::Claude && model_menu(rows);
        let Some((at, prompt)) = rows
            .iter()
            .enumerate()
            .rev()
            .find_map(|(at, line)| body(line, provider).map(|text| (at, text)))
        else {
            return Self {
                dismissal: menu,
                ..Self::default()
            };
        };
        let highlighted = if prompt.starts_with('/') {
            rows[..at]
                .iter()
                .rev()
                .take(14)
                .filter_map(|line| body(line, provider))
                .find_map(listed)
                .map(str::to_owned)
        } else {
            None
        };
        let faint = frame.rows[at]
            .iter()
            .skip_while(|cell| !matches!(cell.text.as_str(), "❯" | "›" | "λ" | ">"))
            .skip(1)
            .find(|cell| !cell.text.trim().is_empty())
            .is_some_and(|cell| cell.style.has(togle_session::CellStyle::FAINT));
        let (idle, message) = prompt::keyboard_editor(frame, provider);
        Self {
            faint,
            idle,
            message: message && !faint,
            dismissal: menu || idle && !faint && prompt.trim().is_empty(),
            prompt: prompt.to_owned(),
            highlighted,
        }
    }
}

fn model_menu(rows: &[String]) -> bool {
    let mut tail = rows
        .iter()
        .rev()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let Some(end) = tail.next() else {
        return false;
    };
    if !end.contains("esc to cancel") || !end.contains("enter") || end.contains("interrupt") {
        return false;
    }
    for line in tail.take(24) {
        if line.contains("esc to interrupt") || line.contains("esc to stop") {
            return false;
        }
        if line == "select model" || line == "choose model" || line == "select a model" {
            return true;
        }
    }
    false
}

fn body(line: &str, provider: Provider) -> Option<&str> {
    let start = line.trim_start_matches([' ', '│', '┃', '╎']);
    if line[..line.len() - start.len()].chars().count() > 4 {
        return None;
    }
    let mark = start.chars().next()?;
    let valid = matches!(mark, '❯' | '›')
        || (mark == '>' && provider != Provider::Codex)
        || (mark == 'λ' && provider == Provider::Hermes);
    valid.then(|| {
        start[mark.len_utf8()..]
            .trim()
            .trim_end_matches(['│', '┃'])
            .trim_end()
    })
}

// Claude can insert an alias or an argument hint before the description.
// A previous command with arguments separated by one space is not a menu.
fn listed(text: &str) -> Option<&str> {
    let end = text.find(char::is_whitespace)?;
    let command = &text[..end];
    if !command.starts_with('/') {
        return None;
    }
    let mut rest = &text[end..];
    loop {
        let next = rest.trim_start();
        if next.is_empty() {
            return None;
        }
        if rest.len() - next.len() >= 2 {
            return Some(command);
        }
        let close = match next.chars().next()? {
            '(' => ')',
            '[' => ']',
            '<' => '>',
            _ => return None,
        };
        rest = next.split_once(close)?.1;
    }
}
