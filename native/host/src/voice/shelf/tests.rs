use super::super::transcripts::tests::{MadeUp, capture, marks, open, record, step, until, write};
use super::*;
use crate::voice::store::fixture_key;
use anyhow::anyhow;
use std::io::{Seek, SeekFrom, Write};
use std::sync::Mutex;
use togle_session::MeetingAudio;
use togle_session::transcripts::{TranscriptCommand, WritingStep};

/// A file of whole seconds that nobody can hear: only its frames count.
fn blank(voice: &Voice, meeting: u64, clip: u64, seconds: u64) {
    let folder = voice.directory(meeting);
    fs::create_dir_all(&folder).unwrap();
    let mut file = File::create(audio_path(&folder, clip)).unwrap();
    store::header(&mut file, 8_000).unwrap();
    for _ in 0..seconds {
        file.write_all(&16_016_u32.to_le_bytes()).unwrap();
        file.write_all(&[0; 12]).unwrap();
        file.seek(SeekFrom::Current(16_015)).unwrap();
        file.write_all(&[0]).unwrap();
    }
}

fn words(voice: &Voice, meeting: u64, clip: u64, text: &str) {
    let folder = voice.directory(meeting);
    let save = super::super::transcripts::save_words;
    save(&folder, &fixture_key(), meeting, clip, text).unwrap();
}

/// One wrong bit in the sound of its last second.
fn damage(voice: &Voice, meeting: u64, clip: u64) {
    let path = audio_path(&voice.directory(meeting), clip);
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 9;
    bytes[last] ^= 1;
    fs::write(&path, &bytes).unwrap();
}

fn done(audio: &MeetingAudio) -> bool {
    audio.clips.iter().all(|clip| clip.transcript.is_some()) && step(audio).is_none()
}

/// The folder has to be quiet for a while before anyone trusts its clock.
fn settle() {
    std::thread::sleep(QUIET + Duration::from_millis(100));
}

#[test]
fn eight_hours_are_one_recording_beside_the_ones_from_before() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    for clip in 1..=3 {
        blank(&voice, 7, clip, 2);
    }
    words(&voice, 7, 2, "From an earlier version.");
    for clip in 1_000..1_240 {
        blank(&voice, 7, clip, 5);
    }
    blank(&voice, 7, 2_000, 4);
    let audio = voice.status(1, 7)?;
    let rows: Vec<_> = audio
        .clips
        .iter()
        .map(|row| (row.id, row.seconds))
        .collect();
    assert_eq!(rows, [(1, 2), (2, 2), (3, 2), (1_000, 1_200), (2_000, 4)]);
    let early = &audio.clips[1];
    assert_eq!(
        early.transcript.as_deref(),
        Some("From an earlier version.")
    );
    assert!(audio.clips[3].transcript.is_none() && audio.clips[3].so_far.is_none());
    let size = |clip| {
        audio_path(&voice.directory(7), clip)
            .metadata()
            .unwrap()
            .len()
    };
    assert_eq!(audio.clips[3].size, 240 * size(1_000));
    #[cfg(feature = "geni-api")]
    assert_eq!(voice.recordings()?.len(), 5);

    // The next one has a number behind all of these, also when one is gone.
    assert_eq!(voice.next_recording(7)?, 3_000);
    let files = voice.files(7, 3_000);
    assert_eq!(files.len() as u64 * PART_SECONDS, 16 * 3_600);
    assert!(files.iter().all(|(path, scope)| {
        whole(scope.clip) == 3_000 && !path.exists() && scope.meeting == 7
    }));
    assert_eq!(voice.next_recording(8)?, 1_000);

    #[cfg(feature = "geni-api")]
    {
        voice.remove_recording(7, 1_000)?;
        let left = voice.status(1, 7)?.clips;
        assert_eq!(
            left.iter().map(|row| row.id).collect::<Vec<_>>(),
            [1, 2, 3, 2_000]
        );
        let files = fs::read_dir(voice.directory(7))?.count();
        assert_eq!(files, 5);
        assert_eq!(voice.next_recording(7)?, 3_000);
    }
    Ok(())
}

#[test]
fn a_long_meeting_is_read_once_and_then_only_what_is_new() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    for clip in 1_000..1_100 {
        blank(&voice, 7, clip, 2);
        words(
            &voice,
            7,
            clip,
            &format!("What {clip} said. {}", "And more. ".repeat(40)),
        );
    }
    settle();
    let audio = voice.status(1, 7)?;
    assert_eq!(voice.shelf.read, 100);
    assert!(done(&audio) && audio.clips[0].seconds == 200);
    // The window gets the start of the words, and learns how many there are.
    let text = audio.clips[0].transcript.clone().unwrap();
    assert!(text.starts_with("What 1000 said.") && text.len() <= PAGE);
    let whole = voice.meeting_transcript(7, 1_000)?;
    assert!(whole.contains("What 1099 said.") && whole.starts_with(&text));
    let pages = whole.len().div_ceil(PAGE) as u32;
    assert_eq!(audio.clips[0].pages, pages);
    for _ in 0..50 {
        voice.status(1, 7)?;
    }
    assert_eq!(voice.shelf.read, 100);
    // Another file: only that one is new.
    blank(&voice, 7, 1_100, 2);
    let audio = voice.status(1, 7)?;
    assert_eq!((voice.shelf.read, audio.clips[0].seconds), (101, 202));
    assert!(audio.clips[0].transcript.is_none());
    assert_eq!(audio.clips[0].so_far.as_ref(), Some(&text));
    // Another file at the same place is another one.
    settle();
    blank(&voice, 7, 1_100, 3);
    assert_eq!(voice.status(1, 7)?.clips[0].seconds, 203);
    // Someone empties the folder by hand.
    fs::remove_dir_all(voice.directory(7))?;
    assert!(voice.status(1, 7)?.clips.is_empty());
    Ok(())
}

#[test]
fn the_size_of_a_full_file_is_enough() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    for clip in 1_000..1_006 {
        blank(&voice, 7, clip, PART_SECONDS);
    }
    blank(&voice, 7, 1_006, 30);
    assert_eq!(voice.status(1, 7)?.clips[0].seconds, 6 * 120 + 30);
    // The first one tells the rate, and the last one isn't full.
    assert_eq!(voice.shelf.read, 2);
    let path = audio_path(&voice.directory(7), 1_000);
    assert_eq!(full(8_000), (path.metadata()?.len(), 120_000));
    // 192 kHz fill a file after a good minute, in the middle of a second.
    assert_eq!(full(192_000), (8 + MAX_BYTES + 62 * 32, 61_197));
    Ok(())
}

#[test]
fn a_long_transcript_comes_page_by_page() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    for clip in 1_000..1_060 {
        blank(&voice, 7, clip, 1);
        // Some speak in short lines, some without a pause, and some don't.
        let text = match clip % 4 {
            0 => format!("{clip} – ja\n").repeat(200).trim_end().to_owned(),
            1 => "č".repeat(9_000),
            2 => String::new(),
            _ => format!("{clip} said so."),
        };
        words(&voice, 7, clip, &text);
    }
    // Nobody can read these any more: one never could be written down, and
    // the words of the other one are damaged.
    fs::remove_file(transcript_path(&voice.directory(7), 1_004))?;
    fs::write(audio_path(&voice.directory(7), 1_004), "nothing")?;
    let path = transcript_path(&voice.directory(7), 1_008);
    let mut sealed = fs::read(&path)?;
    sealed[40] ^= 1;
    fs::write(&path, sealed)?;

    let whole = voice.meeting_transcript(7, 1_000)?;
    assert!(whole.len() > 300_000 && whole.contains(GAP) && whole.contains(LOST));
    let count = voice.status(1, 7)?.clips[0].pages;
    let mut read = Vec::new();
    for page in 0..count {
        let one = voice.transcript_page(7, 1_000, page)?;
        assert_eq!((one.page, one.pages), (page, count));
        assert!(!one.text.is_empty() && one.text.len() <= 2 * PAGE);
        read.push(one.text);
    }
    let plain = |text: &str| text.replace('\n', "");
    assert!(plain(&read.concat()) == plain(&whole));
    // Lines stay whole. Only those without a pause are cut.
    let cut = |text: &String| text.starts_with('č') || !text.lines().next().unwrap().contains(' ');
    let lines = read
        .iter()
        .filter(|text| !cut(text))
        .flat_map(|text| text.lines());
    let known: std::collections::BTreeSet<_> = whole.lines().collect();
    assert!(
        lines
            .filter(|line| !line.contains('č'))
            .all(|line| known.contains(line))
    );
    // A page behind the end is the last one.
    let last = voice.transcript_page(7, 1_000, u32::MAX)?;
    assert_eq!((last.page, Some(&last.text)), (count - 1, read.last()));
    assert!(voice.transcript_page(7, 1_001, 0).is_err());
    Ok(())
}

#[test]
fn a_restart_and_a_damaged_file_leave_the_rest_of_a_long_transcript() -> Result<()> {
    let root = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(root.path(), &engine);
    for clip in 1_000..1_040 {
        record(&voice, 7, clip, 2, false);
    }
    damage(&voice, 7, 1_020);
    // The start of this one is gone, so nobody knows how long it was.
    fs::write(audio_path(&voice.directory(7), 1_030), "nothing")?;
    let works = |audio: &MeetingAudio| match step(audio) {
        Some(WritingStep::Working(part)) => *part,
        _ => 0,
    };
    write(&mut voice, 7)?;
    until(&mut voice, 7, |audio| works(audio) > 20);
    // One recording waits, whatever number of files it has.
    assert_eq!(marks(&voice, 7), 1);
    engine.shut(true);
    let before = voice.status(1, 7)?;
    assert!(before.clips[0].transcribing && before.clips[0].so_far.is_some());
    drop(voice);
    engine.shut(false);

    let engine = MadeUp::new();
    let mut voice = open(root.path(), &engine);
    let audio = until(&mut voice, 7, done);
    assert_eq!((audio.clips.len(), audio.clips[0].seconds), (1, 78));
    assert!(engine.heard() < 38);
    assert_eq!(marks(&voice, 7), 0);
    let text = voice.meeting_transcript(7, 1_000)?;
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("Phrase"))
            .count(),
        38
    );
    let gaps = lines.iter().enumerate().filter(|(_, line)| **line == GAP);
    let gaps: Vec<_> = gaps.map(|(at, _)| at).collect();
    assert_eq!(gaps, [20, 30]);
    assert_eq!(voice.said_after(7, 24)?, text);
    assert!(voice.said_after(7, 1_000)?.is_empty());
    assert!(write(&mut voice, 7).is_err());
    Ok(())
}

#[test]
fn a_recording_that_nobody_can_read_is_a_failure() -> Result<()> {
    let root = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(root.path(), &engine);
    for clip in 1_000..1_003 {
        record(&voice, 7, clip, 2, false);
    }
    // The key of this computer is another one now.
    voice.key = Some(crate::voice::store::Key::temporary()?);
    write(&mut voice, 7)?;
    let audio = until(&mut voice, 7, |audio| {
        matches!(step(audio), Some(WritingStep::Failed(_)))
    });
    assert!(audio.clips[0].transcript.is_none() && audio.clips[0].so_far.is_none());
    // With the right one everything can still be written down.
    voice.key = Some(fixture_key());
    write(&mut voice, 7)?;
    until(&mut voice, 7, done);
    assert_eq!(engine.heard(), 3);
    Ok(())
}

/// Stands in for an account: it hears nothing and counts what it gets.
#[derive(Default)]
struct Account {
    got: Mutex<Vec<usize>>,
    refuses: Mutex<Option<usize>>,
}

fn account(voice: &mut Voice) -> Arc<Account> {
    let account = Arc::new(Account::default());
    let asked = account.clone();
    voice.online = Some(Arc::new(move |sound: Vec<u8>| {
        let mut got = asked.got.lock().unwrap();
        if *asked.refuses.lock().unwrap() == Some(got.len()) {
            return Err(anyhow!("The AI connection reached its usage limit"));
        }
        assert_eq!(&sound[..4], b"RIFF");
        got.push(sound.len());
        Ok(format!(" Heard {} \n", got.len()))
    }));
    account
}

#[test]
fn an_account_gets_a_long_recording_in_parts_and_nothing_twice() -> Result<()> {
    let root = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(root.path(), &engine);
    for clip in 1_000..1_010 {
        record(&voice, 7, clip, 2, false);
    }
    damage(&voice, 7, 1_004);
    let account = account(&mut voice);
    *account.refuses.lock().unwrap() = Some(3);
    voice.transcribe(7, 1_000, false)?;
    assert!(voice.transcribe(7, 1_000, false).is_err());
    let idle = |audio: &MeetingAudio| !audio.clips[0].transcribing;
    let audio = until(&mut voice, 7, idle);
    // The hour before the failure was not for nothing.
    assert!(audio.notice.unwrap().contains("usage limit"));
    assert_eq!(
        audio.clips[0].so_far.as_deref(),
        Some("Heard 1\nHeard 2\nHeard 3")
    );
    *account.refuses.lock().unwrap() = None;
    voice.transcribe(7, 1_000, false)?;
    let audio = until(&mut voice, 7, idle);
    let text = audio.clips[0].transcript.clone().unwrap();
    let mut lines: Vec<_> = (1..=9).map(|at| format!("Heard {at}")).collect();
    lines.insert(4, GAP.into());
    assert_eq!(text, lines.join("\n"));
    assert_eq!(account.got.lock().unwrap().len(), 9);
    assert!(audio.notice.is_none() && voice.transcribe(7, 1_000, false).is_err());

    // Someone stops it. What is there stays, and this computer can go on.
    for clip in 2_000..2_200 {
        record(&voice, 7, clip, 1, false);
    }
    voice.transcribe(7, 2_000, false)?;
    let far = |audio: &MeetingAudio| audio.clips[1].online.is_some_and(|part| part > 0);
    until(&mut voice, 7, far);
    voice.meeting_transcripts(7, TranscriptCommand::Stop)?;
    until(&mut voice, 7, |audio| !audio.clips[1].transcribing);
    let sent = account.got.lock().unwrap().len();
    assert!((10..209).contains(&sent), "{sent}");
    voice.transcribe(7, 2_000, true)?;
    let audio = until(&mut voice, 7, done);
    assert_eq!(account.got.lock().unwrap().len(), sent);
    assert_eq!(engine.heard() + sent - 9, 200);
    assert_eq!(audio.clips[1].seconds, 200);
    Ok(())
}

#[test]
fn captions_cover_only_what_they_heard() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    let live = |clip| {
        let (end, result) = std::sync::mpsc::sync_channel(1);
        let live = crate::voice::LiveCaptions {
            meeting: 7,
            clip,
            captions: Arc::new(Mutex::new(crate::voice::realtime::Caption::said(
                "We ship.",
            ))),
            key: fixture_key(),
            result,
        };
        (live, end)
    };
    for clip in 1_000..1_004 {
        record(&voice, 7, clip, 2, false);
    }
    let over = capture(&mut voice, 7);
    let at = &voice.recording.as_ref().unwrap().clip;
    at.store(1_002, Ordering::Release);
    let (row, end) = live(1_000);
    voice.live = Some(row);
    end.send(Err(anyhow!("OpenAI could not continue live transcription")))?;
    // They ended in the third file, and the meeting went on.
    let audio = voice.status(1, 7)?;
    assert!(audio.capturing && audio.clips.is_empty());
    voice
        .recording
        .as_ref()
        .unwrap()
        .clip
        .store(1_003, Ordering::Release);
    over.send(Ok(()))?;
    let audio = until(&mut voice, 7, done);
    assert!(audio.clips[0].live_caption);
    let text = audio.clips[0].transcript.as_deref();
    assert_eq!(text, Some("We ship.\nPhrase 1\nPhrase 2"));

    // Captions until the end are all of the words.
    for clip in 2_000..2_003 {
        record(&voice, 7, clip, 2, false);
    }
    let (row, end) = live(2_000);
    voice.live = Some(row);
    end.send(Ok(()))?;
    let audio = voice.status(1, 7)?;
    assert_eq!(audio.clips[1].transcript.as_deref(), Some("We ship."));
    assert!(voice.transcribe(7, 2_000, true).is_err());
    // Captions from an earlier version belong to one file.
    record(&voice, 7, 3, 2, false);
    let folder = voice.directory(7);
    fs::copy(captions_path(&folder, 2_000, 2_479), folder.join("3.tml"))?;
    let audio = voice.status(1, 7)?;
    assert!(audio.clips[0].live_caption && audio.clips[0].id == 3);
    #[cfg(feature = "geni-api")]
    {
        voice.remove_recording(7, 2_000)?;
        assert!(!captions_path(&folder, 2_000, 2_479).exists());
    }
    Ok(())
}

#[test]
fn a_crash_in_the_middle_costs_at_most_a_second() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    for clip in 1_000..1_005 {
        record(&voice, 7, clip, 3, false);
    }
    let over = capture(&mut voice, 7);
    voice
        .recording
        .as_ref()
        .unwrap()
        .clip
        .store(1_005, Ordering::Release);
    // The last block was on its way to the disk.
    record(&voice, 7, 1_005, 3, false);
    let path = audio_path(&voice.directory(7), 1_005);
    let file = File::options().write(true).open(&path)?;
    file.set_len(path.metadata()?.len() - 100)?;
    drop(file);
    assert!(voice.status(1, 7)?.clips.is_empty());
    drop((voice, over));

    let mut voice = open(root.path(), &MadeUp::new());
    let audio = voice.status(1, 7)?;
    assert_eq!((audio.clips.len(), audio.clips[0].seconds), (1, 17));
    assert_eq!(voice.next_recording(7)?, 2_000);
    write(&mut voice, 7)?;
    until(&mut voice, 7, done);
    Ok(())
}

#[test]
fn a_recording_plays_from_any_second() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    for clip in 1_000..1_005 {
        record(&voice, 7, clip, 3, false);
    }
    damage(&voice, 7, 1_002);
    let entries = voice.shelf(7)?;
    let entry = Voice::entry(&entries, 1_000).unwrap();
    let mut places = |from| -> Result<Vec<_>> {
        let waves = std::iter::from_fn(voice.waves(7, entry, from)?);
        Ok(waves
            .map(|wave| wave.ok().map(|wave| wave.place()))
            .collect())
    };
    // Where each file starts in milliseconds, and how many are left of it.
    let all = [
        Some((0, 3_000)),
        Some((3_000, 3_000)),
        None,
        Some((9_000, 3_000)),
        Some((12_000, 3_000)),
    ];
    assert_eq!(places(0)?, all);
    assert_eq!(places(4)?, [Some((4_000, 2_000)), None, all[3], all[4]]);
    assert_eq!(places(9)?, all[3..]);
    assert!(places(15)?.is_empty());
    assert!(voice.play(1, 7, 1_001, 0).is_err());
    Ok(())
}

#[test]
fn the_length_of_a_file_is_what_a_full_look_finds() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("1.tma");
    let key = fixture_key();
    let scope = Scope {
        meeting: 1,
        clip: 1,
        rate: 8_000,
    };
    let build = |blocks: &[usize]| {
        let mut bytes = Vec::new();
        store::header(&mut bytes, 8_000).unwrap();
        for (block, size) in blocks.iter().enumerate() {
            key.seal(&mut bytes, scope, block as u32, &vec![7; *size])
                .unwrap();
        }
        bytes
    };
    let full = [16_000; 5];
    let mut shapes = vec![
        build(&[]),
        build(&full),
        build(&[16_000, 16_000, 400]),
        build(&[400]),
        // Not from the recorder, but still a recording.
        build(&[400, 16_000, 400, 2]),
        build(&[16_000, 400, 16_000]),
    ];
    let whole = build(&full);
    for cut in [1, 17, 16_000, 16_015, 16_020, 16_032, 40_000] {
        shapes.push(whole[..whole.len() - cut].to_vec());
    }
    let mut longer = whole.clone();
    longer.extend([0; 40]);
    shapes.push(longer);
    shapes.push(b"TMA1\0\0\0\0".to_vec());
    shapes.push(b"TM".to_vec());
    for (nth, bytes) in shapes.iter().enumerate() {
        fs::write(&path, bytes)?;
        let quick = store::length(File::open(&path)?, scope).ok();
        let slow = store::scan(File::open(&path)?, scope, None).ok();
        assert_eq!(quick, slow, "shape {nth}");
    }
    Ok(())
}

/// A file that the recorder filled, as far as its size can tell.
fn filled(voice: &Voice, meeting: u64, clip: u64) {
    let folder = voice.directory(meeting);
    fs::create_dir_all(&folder).unwrap();
    let mut file = File::create(audio_path(&folder, clip)).unwrap();
    store::header(&mut file, 8_000).unwrap();
    file.set_len(full(8_000).0).unwrap();
}

/// Prints how long a meeting of eight hours takes beside a short one. The
/// times depend on the computer, so the test itself counts the files that
/// somebody had to open.
#[test]
fn a_status_of_eight_hours_costs_what_a_short_one_does() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut voice = open(root.path(), &MadeUp::new());
    blank(&voice, 1, 1_000, PART_SECONDS);
    for clip in 1_000..1_240 {
        match clip {
            1_000 => blank(&voice, 2, clip, PART_SECONDS),
            _ => filled(&voice, 2, clip),
        }
        words(
            &voice,
            2,
            clip,
            &"What someone said in two minutes. ".repeat(50),
        );
    }
    let time = |voice: &mut Voice, meeting, times: u32| -> Result<Duration> {
        let since = std::time::Instant::now();
        for _ in 0..times {
            voice.status(1, meeting)?;
        }
        Ok(since.elapsed() / times)
    };
    println!("first status, 1 file: {:?}", time(&mut voice, 1, 1)?);
    println!("first status, 240 files: {:?}", time(&mut voice, 2, 1)?);
    settle();
    println!("after a change, 240 files: {:?}", time(&mut voice, 2, 1)?);
    println!("later, 1 file: {:?}", time(&mut voice, 1, 200)?);
    println!("later, 240 files: {:?}", time(&mut voice, 2, 200)?);
    let hours = voice.status(1, 2)?.clips[0].seconds;
    assert_eq!(hours, 8 * 3_600);
    // One file of each meeting, however often somebody looked.
    assert_eq!(voice.shelf.read, 2);
    let since = std::time::Instant::now();
    let said = voice.said_after(2, 0)?.len();
    println!("{said} bytes of words: {:?}", since.elapsed());
    #[cfg(feature = "geni-api")]
    {
        let since = std::time::Instant::now();
        let rows = voice.recordings()?.len();
        println!("list of {rows}: {:?}", since.elapsed());
        let since = std::time::Instant::now();
        voice.remove_recording(2, 1_000)?;
        println!("removed: {:?}", since.elapsed());
        assert!(voice.status(1, 2)?.clips.is_empty());
    }
    Ok(())
}
