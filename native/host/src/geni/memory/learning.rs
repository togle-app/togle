//! Learn answer style only from explicit, complete corrections. Do not
//! retain the text of the prompt, model replies or meeting context.
use super::{Area, Habit, Result, new_context};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub(super) const WINDOW: u64 = 90 * 86_400_000;
pub(super) const MAX_SAMPLES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Style {
    Short,
    Detailed,
    Bullets,
    Prose,
}

impl Style {
    fn length(self) -> bool {
        matches!(self, Self::Short | Self::Detailed)
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Short => "Use brief answers.",
            Self::Detailed => "Give more detail in explanations.",
            Self::Bullets => "Use bullet points for summaries.",
            Self::Prose => "Write in short paragraphs instead of lists.",
        }
    }

    pub(super) fn correction(text: &str) -> Option<Self> {
        static POLITE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^please[ ,]+|[ ,]+please$").unwrap());
        static QUESTION: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(?:can|could|would) you (?:please )?").unwrap());
        static STYLES: LazyLock<[(Style, Regex); 4]> = LazyLock::new(|| {
            [
            (Style::Short,Regex::new(r"^(?:shorter|more concise|too (?:long|verbose)|(?:make|keep) (?:this|it|that|your answers?|your replies|the summary) (?:short(?:er)?|brief|(?:more )?concise))$").unwrap()),
            (Style::Detailed,Regex::new(r"^(?:more detail(?:s)?|too (?:brief|short)|(?:add|give me|include) more details?|(?:make (?:this|it|that) more detailed|explain (?:that|it|this) in more detail))$").unwrap()),
            (Style::Bullets,Regex::new(r"^(?:use |as |in |put (?:that|it) in )?bullet(?: point)?s$").unwrap()),
            (Style::Prose,Regex::new(r"^(?:(?:no|avoid) bullet(?: point)?s|(?:use|write in) (?:short )?paragraphs)$").unwrap()),
        ]
        });
        let words = super::normalize(text);
        let words = POLITE.replace_all(words.trim_end_matches(['.', '?', '!']), "");
        let words = QUESTION.replace(&words, "");
        STYLES
            .iter()
            .find_map(|(style, pattern)| pattern.is_match(&words).then_some(*style))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    style: Style,
    at: u64,
    // Multiple corrections to the same skill answer count once per aspect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pattern {
    pub id: String,
    pub area: Area,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<super::SkillRevision>,
    pub muted: bool,
    pub length: bool,
    samples: Vec<Sample>,
}

impl Pattern {
    pub fn valid(&self) -> bool {
        let mut turns = std::collections::BTreeSet::new();
        self.area != Area::All
            && self.skill.as_ref().is_none_or(|s| {
                self.area == Area::Agents && s.version > 0 && super::valid_id(&s.id)
            })
            && self.samples.iter().all(|s| match &s.turn {
                Some(turn) => self.skill.is_some() && super::valid_id(turn) && turns.insert(turn),
                None => self.skill.is_none(),
            })
            && !self.samples.is_empty()
            && self.samples.len() <= MAX_SAMPLES
            && self.samples.iter().all(|s| s.style.length() == self.length)
            && self.samples.windows(2).all(|p| p[0].at >= p[1].at)
    }

    pub fn latest(&self) -> u64 {
        self.samples[0].at
    }
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn prune(&mut self, now: u64) -> bool {
        self.samples.retain(|s| now.saturating_sub(s.at) < WINDOW);
        !self.samples.is_empty()
    }

    pub fn same(&self, other: &Self) -> bool {
        self.area == other.area && self.length == other.length && self.skill == other.skill
    }

    pub fn join(&mut self, later: Self) {
        self.muted |= later.muted;
        for sample in later.samples {
            if !self.samples.iter().any(|kept| {
                kept.turn == sample.turn && (kept.turn.is_some() || kept.at == sample.at)
            }) {
                self.samples.push(sample);
            }
        }
        self.samples.sort_by_key(|s| std::cmp::Reverse(s.at));
        self.samples.truncate(MAX_SAMPLES);
    }

    fn repeated(&self) -> Option<Style> {
        match &*self.samples {
            [first, second, ..] if first.style == second.style => Some(first.style),
            _ => None,
        }
    }

    pub fn hint(&self, area: Area) -> Option<String> {
        if self.muted || self.area != area {
            return None;
        }
        let hint = self.repeated()?.hint();
        Some(format!(
            "Inferred only when consistent with explicit preferences. {hint}"
        ))
    }

    pub fn view(&self, key: Option<&str>) -> Habit {
        let area = if self.area == Area::Agents {
            "Agent updates"
        } else {
            "Meeting help"
        };
        let aspect = if self.length {
            "Answer length"
        } else {
            "Format"
        };
        Habit {
            id: self.id.clone(),
            title: format!(
                "{}{area} · {aspect}",
                key.map(|k| format!("/{k} · ")).unwrap_or_default()
            ),
            detail: self
                .repeated()
                .map(|style| format!("{} You asked for this twice.", style.hint()))
                .unwrap_or_else(|| {
                    "Geni waits for two matching corrections before adapting.".into()
                }),
            count: self.samples.len(),
            at: self.samples[0].at,
            muted: self.muted,
        }
    }
}

pub(super) fn observe(
    rows: &mut Vec<Pattern>,
    area: Area,
    style: Style,
    at: u64,
    source: Option<(&super::SkillRevision, &str)>,
) -> Result<()> {
    let length = style.length();
    let skill = source.map(|(skill, _)| skill);
    let turn = source.map(|(_, id)| id.to_owned());
    let mut row = if let Some(index) = rows
        .iter()
        .position(|p| p.area == area && p.length == length && p.skill.as_ref() == skill)
    {
        if rows[index].muted {
            return Ok(());
        }
        rows.remove(index)
    } else {
        Pattern {
            id: new_context()?,
            area,
            skill: skill.cloned(),
            length,
            muted: false,
            samples: vec![],
        }
    };
    if turn.is_some() {
        if row.samples.iter().any(|s| s.turn == turn && s.at > at) {
            rows.push(row);
            rows.sort_by_key(|r| std::cmp::Reverse(r.latest()));
            return Ok(());
        }
        row.samples.retain(|s| s.turn != turn);
    }
    row.samples.insert(0, Sample { style, at, turn });
    row.samples.sort_by_key(|s| std::cmp::Reverse(s.at));
    row.samples.truncate(MAX_SAMPLES);
    rows.insert(0, row);
    rows.sort_by_key(|r| std::cmp::Reverse(r.samples[0].at));
    Ok(())
}
