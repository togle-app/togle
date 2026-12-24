//! The active editor and its controls are the last resort when a terminal
//! agent has no structured state channel. Never scan scrollback for keywords.
use std::{
    hash::{BuildHasher, RandomState},
    sync::LazyLock,
};
use togle_session::{Cell, CellStyle, Frame};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Adapter {
    Antigravity,
    Gemini,
    OpenCode,
    Copilot,
    Cursor,
    Goose,
    Aider,
    Grok,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Evidence {
    Working,
    Question(u64),
    Prompt(Option<u64>),
    Draft(Option<u64>),
    Interrupted,
    Failed(u64),
    Unknown,
}

// A process-local comparison key lets us ignore a repeated old answer or
// error while the next turn starts. Never save the line or the editor text.
fn cue(line: &str) -> u64 {
    static KEYS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    KEYS.hash_one(line)
}

const MARKERS: [char; 4] = ['>', '❯', '›', '➜'];

impl Adapter {
    pub(super) fn for_program(executable: &str) -> Self {
        match executable {
            "agy" | "antigravity-cli" => Self::Antigravity,
            // Qwen Code shares the Gemini CLI input editor.
            "gemini" | "qwen" => Self::Gemini,
            "opencode" => Self::OpenCode,
            "copilot" => Self::Copilot,
            "cursor-agent" => Self::Cursor,
            "goose" => Self::Goose,
            "aider" => Self::Aider,
            "grok" => Self::Grok,
            _ => Self::Custom,
        }
    }

    fn editor(self, line: &str, cursor: bool) -> bool {
        let marker = line.starts_with(MARKERS);
        let body = line.trim_start_matches(['>', '❯', '›', '➜', ' ']);
        if marker && body.is_empty() && cursor {
            return true;
        }
        match self {
            Self::Gemini => marker && body.starts_with("type your message"),
            Self::Antigravity => {
                marker
                    && (body.starts_with("ask anything")
                        || body.starts_with("type a prompt")
                        || body.contains("mode:") && body.ends_with("(shift+tab to cycle)"))
            }
            Self::Copilot | Self::Grok => {
                marker
                    && (body.starts_with("ask copilot")
                        || body.starts_with("ask grok")
                        || body.starts_with("type a prompt")
                        || body.starts_with("type your message"))
            }
            Self::OpenCode => body.starts_with("ask anything"),
            Self::Cursor => body.starts_with("add a follow-up") || body.starts_with("ask anything"),
            Self::Aider => {
                cursor && matches!(line, "architect>" | "code>" | "ask>" | "help>" | "editor>")
            }
            Self::Goose => cursor && line == "( o)>",
            Self::Custom => false,
        }
    }

    fn choice(self, line: &str) -> bool {
        let choice = line.trim_start_matches(['●', '○', '›', '❯', '>', ' ']);
        let label = choice.strip_prefix("1. ").unwrap_or(choice);
        // A selected or numbered option is a control. An unadorned mention
        // of the same wording in an assistant response is not.
        if line == label {
            return false;
        }
        match self {
            Self::Gemini => matches!(
                label,
                "yes, allow once" | "yes, allow this time" | "yes, trust folder"
            ),
            Self::Antigravity
                if matches!(label, "yes, accept this change" | "yes, allow creation") =>
            {
                true
            }
            Self::Antigravity | Self::Copilot | Self::Cursor | Self::Grok | Self::OpenCode => {
                matches!(
                    label,
                    "allow once" | "allow this time" | "yes, allow once" | "approve once"
                )
            }
            _ => false,
        }
    }

    pub(super) fn inspect(self, frame: &Frame) -> Evidence {
        use Evidence::*;
        if self == Self::Custom {
            return Unknown;
        }
        let cursor = frame.cursor.map(|(_, row)| row as usize);
        let mut rows = frame
            .rows
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(row, cells)| visible(cells).map(|line| (row, line)))
            .take(7)
            .peekable();
        // Cross known footer decorations and the remaining menu choices.
        // An opaque footer can only be crossed to reach the active cursor.
        let mut only_cursor = false;
        let mut editor_footer = false;
        let mut depth = 0;
        while let Some((row, line)) = rows.next() {
            depth += 1;
            let here = cursor == Some(row) || cursor.is_none() && editor_footer;
            if only_cursor && !here {
                if depth >= 3 {
                    break;
                }
                continue;
            }
            if self.choice(&line) {
                return Question(cue(&line));
            }
            // Antigravity shows the same cancel hint during a turn and
            // beneath a pending file diff. The menu takes priority.
            if self == Self::Antigravity
                && (menu_entry(&line)
                    || shortcut(&line)
                        && rows.peek().is_some_and(|(_, above)| {
                            approval(above) || self.choice(above) || menu_entry(above)
                        }))
            {
                continue;
            }
            let marker = line.starts_with(MARKERS);
            let prompt = self.editor(&line, here);
            if prompt || here && marker {
                // A spinner may be next to a draft or occupy the input row.
                if marker && spinning(line.trim_start_matches(MARKERS).trim_start()) {
                    return Working;
                }
                let previous = rows.next();
                return self.editor_state(prompt, previous.as_ref().map(|(_, text)| text.as_str()));
            }
            if only_cursor || marker {
                break;
            }
            if approval(&line) {
                return Question(cue(&line));
            }
            if let Some(signal) = outcome(&line) {
                return signal;
            }
            if spinning(&line) || progress(&line) || shortcut(&line) {
                return Working;
            }
            // In block-cursor mode some CLIs draw the caret as a cell.
            // Their shortcut footer still anchors the empty editor above it.
            editor_footer |= line.starts_with("? for shortcuts");
            if !decoration(&line) && !menu_entry(&line) {
                if depth >= 3 || cursor.is_none_or(|at| at >= row) {
                    break;
                }
                only_cursor = true;
            }
        }
        Unknown
    }

    fn editor_state(self, prompt: bool, above: Option<&str>) -> Evidence {
        use Evidence::*;
        if let Some(above) = above {
            if spinning(above) || progress(above) {
                return Working;
            }
            if let Some(signal) = outcome(above) {
                return signal;
            }
        }
        // The echoed user input and old menu controls are not an answer.
        let answer = above
            .filter(|text| {
                !text.starts_with(MARKERS)
                    && !text.starts_with("you:")
                    && !busy_control(text)
                    && !approval(text)
                    && !self.choice(text)
                    && !menu_entry(text)
                    && !decoration(text)
            })
            .map(cue);
        if prompt {
            Prompt(answer)
        } else {
            Draft(answer)
        }
    }
}

fn shortcut(line: &str) -> bool {
    let first = line.trim_start_matches(['(', '·', '•', '|', ' ']);
    (first.starts_with("esc ") || first.starts_with("ctrl+") || decoration(first))
        && busy_control(line)
}

fn decoration(line: &str) -> bool {
    line.starts_with("workspace · ")
        || line.starts_with("? for shortcuts")
        || line.starts_with("shift+tab ")
        || line.contains("ctrl+p commands")
        || line.contains("context left)")
        || line.contains("context remaining)")
        || line.contains("no sandbox (")
        || line.starts_with("tab agent")
}

fn menu_entry(line: &str) -> bool {
    let body = line.trim_start_matches(['●', '○', '›', '❯', '>', ' ']);
    matches!(body.as_bytes(), [b'2'..=b'9', b'.', b' ', ..])
        && (body != line || body[3..].starts_with("no, ") || body[3..].starts_with("yes, "))
}

fn outcome(line: &str) -> Option<Evidence> {
    let body = line.trim_start_matches(['✖', '✗', '×', '⚠', ' ', '✘', '■', '[']);
    if matches!(
        body.trim_end_matches(['.', ']']),
        "interrupted"
            | "request cancelled"
            | "request canceled"
            | "operation cancelled"
            | "operation canceled"
            | "generation stopped"
    ) {
        Some(Evidence::Interrupted)
    } else if [
        "api error:",
        "request failed:",
        "authentication failed:",
        "rate limit exceeded",
        "model error:",
        "connection failed:",
    ]
    .iter()
    .any(|prefix| body.starts_with(prefix))
    {
        Some(Evidence::Failed(cue(body)))
    } else {
        None
    }
}

fn spinning(line: &str) -> bool {
    let Some(body) = line.strip_prefix(|c| {
        matches!(
            c,
            '⠀'..='⣿' | '✻' | '✶' | '✳' | '✢' | '✽' | '◐' | '◑' | '◒' | '◓'
        )
    }) else {
        return false;
    };
    busy_control(body) || activity_word(body.trim_start())
}

fn activity_word(line: &str) -> bool {
    matches!(
        line.split([' ', '.', '…', '(']).next(),
        Some(
            "working"
                | "thinking"
                | "generating"
                | "reasoning"
                | "running"
                | "processing"
                | "waiting"
        )
    )
}

fn progress(line: &str) -> bool {
    activity_word(line.trim_start_matches(['•', ' ', '✦'])) && busy_control(line)
}

fn visible(cells: &[Cell]) -> Option<String> {
    let last = cells
        .iter()
        .rposition(|cell| !cell.text.trim().is_empty())?;
    let mut line = String::new();
    for cell in &cells[..=last] {
        if cell.text.is_empty() || cell.style.has(CellStyle::HIDDEN) {
            line.push(' ');
        } else {
            line.push_str(&cell.text);
        }
    }
    let body = line.trim_matches([
        ' ', '│', '┃', '╎', '║', '╭', '╮', '╰', '╯', '─', '━', '▀', '▄',
    ]);
    (!body.is_empty()).then(|| body.to_ascii_lowercase())
}

fn approval(line: &str) -> bool {
    if line.starts_with("↑/↓ navigate")
        && (line.contains("tab amend") || line.contains("f full diff"))
    {
        return true;
    }
    let confirm = [
        "enter to confirm",
        "enter to select",
        "enter to approve",
        "enter to submit answer",
        "↵ confirm",
        "↵ select",
    ];
    confirm.iter().any(|hint| {
        line == *hint
            || line
                .strip_prefix(hint)
                .is_some_and(|rest| rest.contains("esc") || rest.contains("cancel"))
    }) || [
        "(y/n)",
        "(y/n)?",
        "[y/n]",
        "[y/n]:",
        "(y)es/(n)o [yes]:",
        "(y)es/(n)o [no]:",
    ]
    .iter()
    .any(|end| line.ends_with(end))
        || matches!(
            line,
            "choose a login method"
                | "select an authentication method"
                | "allow once"
                | "permission required"
        )
}

fn busy_control(line: &str) -> bool {
    // Match the control itself, not an explanation like "press esc to stop".
    let controls = [
        "esc to interrupt",
        "esc to cancel",
        "esc to stop",
        "esc interrupt",
        "ctrl+c to interrupt",
        "ctrl+c to cancel",
        "ctrl+c to stop",
    ];
    line.split(['(', '·', '•', '|'])
        .flat_map(|part| part.split("  "))
        .any(|segment| {
            let segment = segment.trim();
            controls.iter().any(|hint| {
                segment
                    .strip_prefix(hint)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with([')', ',']))
            })
        })
}
