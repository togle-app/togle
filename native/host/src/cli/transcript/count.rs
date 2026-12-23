//! The figures of the records that nobody has counted yet: an archive from an
//! earlier version has none, and a long conversation opens at its end. They
//! are counted once, from the newest to the oldest, so the model and the
//! context come first. Each read takes one part, so new records never wait.
use super::{Cursor, Provider, ResumeRecord, jsonl};
use crate::cli::found::usage::Figures;
use anyhow::Result;
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read as _, Seek, SeekFrom},
};

const PART: u64 = if cfg!(test) {
    16 * 1024
} else {
    32 * 1024 * 1024
};

/// Counts the part right before what is counted already.
pub(super) fn earlier(source: &ResumeRecord, cursor: &mut Cursor) -> Result<()> {
    let Some(end) = cursor.usage.earlier() else {
        return Ok(());
    };
    let mut file = File::open(source.file()?)?;
    let back = end.saturating_sub(PART);
    // One record can be longer than a part. It has no figures.
    let start = Some(jsonl::record_from(&mut file, back)?).filter(|&start| start < end);
    let mut part = Figures::default();
    if let Some(start) = start {
        file.seek(SeekFrom::Start(start))?;
        let mut rows = BufReader::new(file.take(end - start));
        let mut line = Vec::new();
        let provider = source.binding.provider;
        while rows.read_until(b'\n', &mut line)? > 0 {
            if line.len() <= jsonl::RECORD
                && Figures::mentions(provider, &line)
                && let Ok(row) = serde_json::from_slice::<Value>(&line)
            {
                part.record(provider, &source.thread, &row);
            }
            line.clear();
        }
    }
    cursor.usage.follow(part, start.unwrap_or(back));
    Ok(())
}

/// How much context the model takes, as the account of this record has it.
pub(super) fn size(source: &ResumeRecord, cursor: &mut Cursor) {
    // <account>/projects/<project>/<conversation>.jsonl
    if source.binding.provider == Provider::Claude
        && let Ok(path) = source.file()
        && let Some(home) = path.ancestors().nth(3)
    {
        cursor.usage.size(home);
    }
}
