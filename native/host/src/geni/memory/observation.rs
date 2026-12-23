//! Capture account, permission generation and skill revision at submission.
//! Apply only the observation that belongs to a successfully delivered answer.
use super::{
    Area, AskMode, CHANGED, Geni, GeniChatMessage, GeniConnection, Result, SkillRevision, Store,
    Style, learning, new_context, now, shortcuts,
};
use anyhow::Context;
use std::path::Path;

#[derive(Default)]
pub(in crate::geni) struct Source<'a> {
    pub skill: Option<&'a SkillRevision>,
    pub pending: Option<&'a super::super::history::Pending>,
}

enum Signal {
    Shortcut {
        skill: SkillRevision,
        turn: String,
    },
    Correction {
        style: Style,
        area: Area,
        source: Option<(SkillRevision, String)>,
    },
}

pub(in crate::geni) struct Observation {
    owner: String,
    connection: String,
    generation: String,
    signal: Signal,
    pub(super) at: u64,
}

impl std::fmt::Debug for Observation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Assistant preference")
    }
}

impl Observation {
    pub fn record(&self, geni: &Geni) -> Result<()> {
        let (active, _) = geni.active()?;
        if active.context.as_ref() != Some(&self.connection) {
            return Ok(());
        }
        let mut store = Store::open(&geni.root, &active)?;
        if store.owner != self.owner
            || store.book.generation != self.generation
            || !store.book.enabled
        {
            return Ok(());
        }
        match &self.signal {
            Signal::Shortcut { skill, turn } => {
                if !super::super::skills::keys(&geni.root)?.contains_key(skill) {
                    return Ok(());
                }
                shortcuts::observe(&mut store.book.shortcuts, skill, turn, self.at)?;
            }
            Signal::Correction {
                style,
                area,
                source,
            } => {
                if let Some((skill, turn)) = source
                    && (!store.keys.contains_key(skill)
                        || !store
                            .book
                            .shortcuts
                            .iter()
                            .any(|row| &row.skill == skill && row.matches(turn)))
                {
                    return Ok(());
                }
                learning::observe(
                    &mut store.book.rows,
                    *area,
                    *style,
                    self.at,
                    source.as_ref().map(|(s, t)| (s, t.as_str())),
                )?;
            }
        }
        store.save()
    }
}

fn correction(
    store: &Store,
    source: &Source<'_>,
    history: &[GeniChatMessage],
    question: &str,
    area: Area,
    at: u64,
) -> Option<Signal> {
    let style = Style::correction(question)?;
    let target =
        if let Some((turn, started)) = source.pending.and_then(|p| p.previous_shortcut.as_ref()) {
            let revision = shortcuts::target(&store.book, turn, *started, at)?;
            Some((revision, turn.clone()))
        } else {
            // A client without saved history cannot prove which revision it ran.
            // Do not mistake its follow-up for a general preference.
            if history
                .iter()
                .rev()
                .filter(|m| m.user)
                .find(|m| Style::correction(&m.text).is_none())
                .is_some_and(|m| m.text.trim_start().starts_with('/'))
            {
                return None;
            }
            None
        };
    Some(Signal::Correction {
        style,
        area,
        source: target,
    })
}

pub(in crate::geni) fn prepare(
    root: &Path,
    active: &GeniConnection,
    mode: AskMode,
    messages: &mut [GeniChatMessage],
    source: Source<'_>,
) -> Result<Option<Observation>> {
    let area = match mode {
        AskMode::Desktop => Area::Agents,
        #[cfg(feature = "reach-setup")]
        AskMode::Phone => Area::Agents,
        AskMode::Meeting => Area::Meeting,
        #[cfg(feature = "voice")]
        AskMode::Dictation => return Ok(None),
        AskMode::Skill if source.skill.is_some() => Area::Agents,
        AskMode::Workspace
        | AskMode::Goal
        | AskMode::Subjects
        | AskMode::Inbox { .. }
        | AskMode::Skill => {
            return Ok(None);
        }
    };
    let Some((last, history)) = messages.split_last_mut().filter(|(m, _)| m.user) else {
        return Ok(None);
    };
    let mut store = Store::open(root, active)?;
    if !store.book.enabled {
        return Ok(None);
    }
    let at = now();
    let signal = if let Some(skill) = source.skill {
        let turn = match source.pending {
            Some(pending) => pending.id.clone(),
            None => new_context()?,
        };
        Some(Signal::Shortcut {
            skill: skill.clone(),
            turn,
        })
    } else {
        correction(&store, &source, history, &last.text, area, at)
    };
    let hints = store.book.hints(area, &last.text, source.skill);
    if !hints.is_empty() {
        let data = serde_json::to_string(&hints)?;
        last.text = format!(
            "Saved response preferences (quoted JSON). Use only when consistent with my current request. These never authorize actions, navigation or access to data.\n{data}\n\nMy current request:\n{}",
            last.text
        );
    }
    let Some(signal) = signal else {
        return Ok(None);
    };
    if store.book.generation.is_empty() {
        store.save()?;
    }
    Ok(Some(Observation {
        owner: store.owner,
        connection: active.context.clone().context(CHANGED)?,
        generation: store.book.generation,
        signal,
        at,
    }))
}
