//! Meetings that have a recording on this computer. A recording is reached
//! through its meeting alone, so the meeting stays as long as the sound does.
use super::Workspace;
use anyhow::Result;
use std::{collections::BTreeSet, fs, path::Path};
use togle_session::Meeting;

const TITLE: &str = "Recorded meeting";

impl Workspace {
    /// The meetings with sound in the data folder.
    pub fn recorded(&self) -> BTreeSet<u64> {
        let folders = fs::read_dir(self.folder().join("meeting-audio"));
        let folders = folders.into_iter().flatten().flatten();
        let number = |folder: fs::DirEntry| {
            let number = folder.file_name().to_str()?.parse::<u64>().ok()?;
            (number > 0 && has_sound(&folder.path())).then_some(number)
        };
        folders.filter_map(number).collect()
    }

    /// Someone who deletes a meeting deletes its sound first. Sound without
    /// a meeting is left from a damaged file, or from a calendar that took
    /// the meeting along. It gets a meeting again.
    pub(super) fn bring_back_recorded(&mut self) -> Result<()> {
        let known: BTreeSet<_> = self.records.meetings.iter().map(|row| row.id).collect();
        let lost: Vec<_> = self.recorded().difference(&known).copied().collect();
        let Some(last) = lost.last() else {
            return Ok(());
        };
        let mut records = self.records.clone();
        records.next_meeting = records.next_meeting.max(*last);
        records.meetings.extend(lost.iter().map(|id| Meeting {
            cancelled: true,
            ..Meeting::new(*id, TITLE.into(), None)
        }));
        self.replace(records)
    }
}

fn has_sound(folder: &Path) -> bool {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files = files.map(|file| file.path());
    files.any(|file| file.extension().is_some_and(|kind| kind == "tma"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_without_a_meeting_gets_one_again() -> Result<()> {
        let root = tempfile::tempdir()?;
        for (folder, file) in [("7", "1.tma"), ("8", "1.words"), ("0", "1.tma")] {
            let folder = root.path().join("meeting-audio").join(folder);
            fs::create_dir_all(&folder)?;
            fs::write(folder.join(file), "sound")?;
        }
        let mut workspace = Workspace::open(root.path())?;
        let [found] = &workspace.meetings()[..] else {
            panic!("{} meetings", workspace.meetings().len());
        };
        assert_eq!((found.id, found.title.as_str()), (7, TITLE));
        assert!(found.cancelled && found.starts_at.is_none());
        // The next meeting has a number of its own.
        let next = workspace.save_meeting(None, None, "Price".into(), None, None)?;
        assert_eq!(next.id, 8);
        // Once is enough.
        drop(workspace);
        assert_eq!(Workspace::open(root.path())?.meetings().len(), 2);
        Ok(())
    }
}
