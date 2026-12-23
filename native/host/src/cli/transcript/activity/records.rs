//! Reads the records of a file one by one. A long conversation is never in
//! memory as a whole.
use anyhow::Result;
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
};

/// A longer record is a picture or a whole file. No step needs it.
const RECORD: u64 = 8 * 1024 * 1024;

/// Every complete record that begins between these places. Returns where the
/// next one begins.
pub(super) fn each(
    file: &mut File,
    from: u64,
    until: u64,
    mut take: impl FnMut(u64, &[u8]),
) -> Result<u64> {
    file.seek(SeekFrom::Start(from))?;
    let mut rows = BufReader::with_capacity(64 * 1024, file);
    let mut at = from;
    let mut line = Vec::new();
    while at <= until {
        line.clear();
        let read = rows
            .by_ref()
            .take(RECORD + 1)
            .read_until(b'\n', &mut line)? as u64;
        if line.last() == Some(&b'\n') {
            take(at, &line);
            at += read;
        } else if read > RECORD {
            at += read + rows.skip_until(b'\n')? as u64;
        } else {
            // The file ends, or its agent is not done with this record.
            break;
        }
    }
    Ok(at)
}

/// The record that begins at this place, and nowhere else.
pub(super) fn one(file: &mut File, at: u64) -> Result<Option<Value>> {
    if at >= file.metadata()?.len() {
        return Ok(None);
    }
    if at > 0 {
        let mut before = [0];
        file.seek(SeekFrom::Start(at - 1))?;
        file.read_exact(&mut before)?;
        if before != *b"\n" {
            return Ok(None);
        }
    } else {
        file.rewind()?;
    }
    let mut line = Vec::new();
    BufReader::new(file.take(RECORD)).read_until(b'\n', &mut line)?;
    Ok(serde_json::from_slice(&line).ok())
}

/// When a record was written, in milliseconds.
pub(super) fn stamp(row: &Value) -> Option<u64> {
    let stamp = row["timestamp"].as_str()?;
    let stamp = chrono::DateTime::parse_from_rfc3339(stamp).ok()?;
    u64::try_from(stamp.timestamp_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn an_unfinished_record_waits_for_its_end() -> Result<()> {
        let mut file = tempfile::tempfile()?;
        file.write_all(b"{\"a\":1}\n{\"b\":2}\n{\"c\"")?;
        let mut seen = Vec::new();
        let next = each(&mut file, 0, u64::MAX, |at, line| {
            seen.push((at, line.len()));
        })?;
        assert_eq!((next, seen), (16, vec![(0, 8), (8, 8)]));
        file.seek(SeekFrom::End(0))?;
        file.write_all(b":3}\n")?;
        let mut seen = Vec::new();
        assert_eq!(each(&mut file, next, u64::MAX, |at, _| seen.push(at))?, 24);
        assert_eq!(seen, [16]);
        // Only up to one place, with the record that begins there.
        let mut seen = Vec::new();
        assert_eq!(each(&mut file, 0, 8, |at, _| seen.push(at))?, 16);
        assert_eq!(seen, [0, 8]);
        Ok(())
    }

    #[test]
    fn a_place_inside_a_record_leads_nowhere() -> Result<()> {
        let mut file = tempfile::tempfile()?;
        file.write_all(b"{\"a\":1}\n{\"b\":2}\nnot json\n")?;
        assert_eq!(one(&mut file, 0)?.unwrap()["a"], 1);
        assert_eq!(one(&mut file, 8)?.unwrap()["b"], 2);
        for at in [1, 9, 16, 25, 900] {
            assert!(one(&mut file, at)?.is_none(), "{at}");
        }
        Ok(())
    }

    #[test]
    fn a_record_that_is_too_long_is_left_out() -> Result<()> {
        let mut file = tempfile::tempfile()?;
        file.write_all(b"\"first\"\n")?;
        file.write_all(&vec![b'x'; RECORD as usize + 10])?;
        file.write_all(b"\n\"last\"\n")?;
        let mut seen = Vec::new();
        each(&mut file, 0, u64::MAX, |_, line| seen.push(line.to_vec()))?;
        assert_eq!(seen, [b"\"first\"\n".to_vec(), b"\"last\"\n".to_vec()]);
        Ok(())
    }
}
