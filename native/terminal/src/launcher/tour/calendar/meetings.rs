//! Steps through live meetings: the account, a call without an invitation, a
//! second call, the private record, a linked follow-up, and a transcript that
//! this computer writes itself.
use super::super::{Page, Tour};
use super::steps::{asked, asks_for_nothing, begin, change, press_beside};

/// Starts notes for the release review and ends them again.
fn record(tour: &mut Tour) {
    tour.press("Release review");
    tour.press("Start notes");
    press_beside(tour, "Start notes", "Cancel");
    tour.see("Meeting notes in progress");
    tour.press("Open live meeting");
    tour.see("Local notes · Default microphone");
    tour.press("Finish");
    tour.see("Write down what you agreed on.");
}

fn starts(tour: &Tour) -> usize {
    tour.host.asked("start_meeting_capture").len()
}

/// The speech recognition isn't there yet. It comes only after a click, can
/// be stopped, and a lost connection keeps the recording.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_meeting_gets_speech_recognition_after_a_click() {
    let Some(mut tour) = begin() else {
        return;
    };
    change(&tour, |calendar| {
        calendar.alone = true;
        calendar.computer.lacks = true;
        calendar.computer.fails = Some("The download broke off.");
    });
    tour.account_says(None);
    record(&mut tour);
    tour.see("It needs speech recognition for that: Parakeet and Whisper small (868 MB).");
    tour.see("The recording stays on this computer.");
    asks_for_nothing(&tour);
    assert!(tour.host.asked("meeting_transcript").is_empty());
    tour.picture("words-offer");
    tour.press("Download 868 MB");
    asked(&tour, "meeting_transcript", "\"command\":\"download\"");
    tour.see("Downloading speech recognition");
    tour.picture("words-download");
    tour.see("The download broke off.");
    tour.picture("words-broke-off");
    tour.press("Try again");
    tour.see("Downloading speech recognition");
    tour.press("Stop");
    asked(&tour, "meeting_transcript", "\"command\":\"stop\"");
    tour.press("Download 868 MB");
    // The transcript follows by itself.
    tour.see("Writing the transcript");
    tour.press("Transcript on this computer");
    tour.see("I’ll write the release notes.");
    assert!(tour.host.asked("transcribe_meeting_clip").is_empty());
    asks_for_nothing(&tour);
    tour.picture("words-there");
}

/// With an account someone chooses first. A failure keeps the recording, and
/// the meeting's own page shows the same as the panel.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_meeting_is_transcribed_on_this_computer() {
    let Some(mut tour) = begin() else {
        return;
    };
    change(&tour, |calendar| {
        calendar.computer.fails = Some("Speech recognition stopped");
    });
    tour.account_says(None);
    record(&mut tour);
    tour.see("The recording stays on this computer unless you choose OpenAI.");
    tour.see("Transcribe with OpenAI");
    tour.rest(2.);
    assert!(tour.host.asked("meeting_transcript").is_empty());
    tour.picture("words-choice");
    tour.press("Transcribe locally");
    tour.see("Writing the transcript");
    tour.see("The transcript failed. Speech recognition stopped.");
    tour.see("You still have the recording.");
    tour.picture("words-failed");
    tour.press("Try again");
    tour.see("Writing the transcript");
    tour.press("Stop");
    tour.see("Transcribe locally");

    // The page of the meeting has the same, with each recording below it.
    tour.press("Private session");
    tour.press("Open Calendar");
    tour.see("Recordings · This device");
    tour.picture("words-page");
    tour.press("Transcribe locally");
    tour.see("I’ll write the release notes.");
    assert!(tour.host.asked("transcribe_meeting_clip").is_empty());
    tour.picture("words-page-done");
}

/// A recording of a whole day is one row, its transcript has pages, and a
/// disk that is almost full says so while the meeting still runs.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_meeting_of_a_whole_day() {
    let Some(mut tour) = begin() else {
        return;
    };
    change(&tour, |calendar| calendar.long = true);
    tour.account_says(None);
    tour.press("Release review");
    tour.press("Start notes");
    press_beside(&mut tour, "Start notes", "Cancel");
    tour.press("Open live meeting");
    tour.see("Local notes · Default microphone · 346 MB an hour");
    tour.see("The recording stops in about 12 minutes and stays saved.");
    tour.picture("day-disk");
    tour.press("Finish");
    tour.press("Transcribe with OpenAI");
    tour.see("OpenAI writes the transcript");
    tour.picture("day-online");
    tour.press("Transcript on this computer");
    tour.see("Good morning. We start with the roadmap.");
    tour.see("Part 1 of 3");
    tour.press("Later part");
    tour.see("After lunch we look at the budget.");
    asked(&tour, "meeting_transcript_page", "\"page\":1");
    tour.press("Later part");
    tour.see("Part 3 of 3");
    tour.picture("day-pages");

    // The page of the meeting has one recording, not one for each file.
    tour.press("Private session");
    tour.press("Open Calendar");
    tour.see("Recording 1 · 8 h 14 min · 2.8 GB");
    // It stays where the person stopped reading.
    tour.see("Part 3 of 3");
    tour.press("Play");
    tour.see("00:00 of 8:14:00");
    tour.press("Forward 5 min");
    tour.see("05:00 of 8:14:00");
    asked(&tour, "play_meeting_clip", "\"from\":300");
    tour.picture("day-page");
    tour.press("Stop playback");
    // Someone can keep it, and only the second press removes it.
    tour.press("Remove recording 1");
    tour.see("This removes the recording and its transcript from this computer.");
    tour.picture("day-remove");
    tour.press("Keep recording");
    tour.press("Remove recording 1");
    tour.press("Remove recording");
    tour.see("The recording is removed.");
    asked(&tour, "planner", "\"remove_recording\"");
    assert!(!tour.offers("Remove recording 1"));
    asks_for_nothing(&tour);
}

/// Nobody spoke, and the page says so in place of a button.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_meeting_without_a_word_says_so() {
    let Some(mut tour) = begin() else {
        return;
    };
    change(&tour, |calendar| {
        calendar.alone = true;
        calendar.computer.silent = true;
    });
    record(&mut tour);
    tour.see("Nobody spoke in this recording.");
    tour.picture("words-silent");
}

/// LIV-01: the account for the captions comes first, and connecting it starts
/// no call.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_live_account_starts_no_call() {
    let Some(mut tour) = begin() else {
        return;
    };
    change(&tour, |calendar| calendar.alone = true);
    tour.account_says(Some(true));
    tour.press("Release review");
    // The window looks at the accounts every five seconds.
    tour.rest(6.);
    tour.press("Start live support");
    tour.see("Connect a meeting AI account to use them.");
    tour.see("You can start notes without an account.");
    tour.picture("liv01-connect");
    tour.press("Connect an OpenAI account");
    tour.rest(1.);
    tour.picture("liv01-accounts");
    // Someone connected it there.
    change(&tour, |calendar| calendar.alone = false);
    tour.see("write the transcripts of recordings without one.");
    tour.press("Close dialog");
    tour.open(Page::Meetings);
    tour.rest(6.);
    assert_eq!(starts(&tour), 0);
    tour.press("Start live support");
    tour.see("Start live support?");
    tour.see("Live captions send microphone audio to OpenAI.");
    tour.picture("liv01-consent");
    tour.press("Cancel");
    tour.rest(1.);
    assert_eq!(starts(&tour), 0);
    tour.press("Start live support");
    press_beside(&mut tour, "Start live support", "Cancel");
    tour.see("Live support in progress");
    assert_eq!(starts(&tour), 1);
}

/// LIV-02: a call without an invitation stays here and puts no event into a
/// calendar.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_live_call_without_an_invitation() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.account_says(Some(true));
    // The recordings of a meeting tell that this computer has a microphone.
    tour.press("Release review");
    tour.see("Start live support");
    tour.press("Close meeting");
    tour.window.geni.open = true;
    tour.press("Live meeting");
    tour.press("Meeting:");
    tour.press("Unscheduled meeting");
    tour.see("No event will be added.");
    tour.picture("liv02-ready");
    tour.press("Start live support");
    tour.see("Start live support?");
    press_beside(&mut tour, "Start live support", "Cancel");
    tour.see("Let’s keep the release on Friday.");
    tour.press("Finish");
    tour.see("The release stays on Friday.");
    tour.press("Save recap");
    tour.see("Unscheduled meeting");
    tour.picture("liv02-recap");
    // It is a record of this computer. No calendar heard of it.
    asked(&tour, "save_meeting", "\"title\":\"Unscheduled meeting\"");
    asked(&tour, "save_meeting", "\"calendar\":null");
    let planned = tour.host.asked("planner");
    let changes: Vec<_> = planned
        .iter()
        .filter(|one| one.contains("\"change\""))
        .collect();
    assert!(changes.is_empty(), "{changes:#?}");
    // It opens again from the history.
    tour.press("Private session");
    tour.press("All live sessions");
    tour.see("Live sessions");
    tour.picture("liv02-history");
}

/// LIV-05: a second call can't start or take over the notes of the first.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_live_call_stays_the_only_one() {
    let Some(mut tour) = begin() else {
        return;
    };
    tour.account_says(Some(true));
    tour.press("Release review");
    tour.press("Start live support");
    press_beside(&mut tour, "Start live support", "Cancel");
    tour.press("Open live meeting");
    tour.see("Let’s keep the release on Friday.");
    tour.press("Notes");
    tour.type_in("Ask Leo about the export");
    tour.press("Close meeting");
    tour.press("Roadmap planning");
    tour.see("Finish the current meeting before starting another.");
    assert!(!tour.offers("Start live support") && !tour.offers("Start notes"));
    tour.picture("liv05-second");
    tour.window.geni.open = false;
    tour.rest(0.5);
    tour.press("Return to meeting");
    tour.see("Release review");
    tour.see("Ask Leo about the export");
    assert_eq!(starts(&tour), 1);
    tour.picture("liv05-first");
}

/// LIV-07 and LIV-08 on the desktop: the shared recap leads to the private
/// record, and a follow-up goes to the task that is already there.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_live_recap_leads_to_the_record_and_one_task() {
    let Some(mut tour) = begin() else {
        return;
    };
    change(&tour, |calendar| {
        calendar.knows("Publish the release notes")
    });
    tour.account_says(Some(true));
    tour.press("Release review");
    tour.press("Start live support");
    press_beside(&mut tour, "Start live support", "Cancel");
    tour.press("Open live meeting");
    tour.see("Let’s keep the release on Friday.");
    tour.press("Catch me up");
    tour.see("Leo fixes the export today.");
    tour.press("Notes");
    tour.type_in("Ask Leo about the export");
    tour.press("Finish");
    tour.see("The release stays on Friday.");
    tour.press("Save recap");
    tour.window.geni.open = false;
    tour.rest(1.);
    // The recap of the event has none of the private words. The page shows
    // the notes too, as something that only this device has.
    tour.see("The release stays on Friday.");
    tour.picture("liv07-shared");
    tour.scroll_over([1200., 600.], 4000.);
    tour.see("Private notes · This device");
    let saved = tour.host.asked("save_meeting_recap").join("\n");
    for private in [
        "Catch me up",
        "Leo fixes the export",
        "Ask Leo about the export",
    ] {
        assert!(!saved.contains(private), "{saved}");
    }
    assert_eq!(tour.count("Catch me up"), 0);
    tour.picture("liv07-recap");
    tour.press("Private session");
    tour.see("Catch me up");
    tour.see("Ask Leo about the export");
    tour.picture("liv07-record");
    tour.press("All live sessions");
    press_beside(&mut tour, "Release review", "Release review");
    tour.see("Ask Leo about the export");
    tour.press("Close dialog");

    // LIV-08.
    let tasks = tour.host.asked("resolve_task_suggestion").len();
    tour.press("Link to Publish the release notes");
    tour.see("Open task");
    asked(&tour, "planner", "\"follow_up\"");
    assert_eq!(tour.host.asked("resolve_task_suggestion").len(), tasks);
    assert!(!tour.offers("Link to Publish the release notes"));
    tour.picture("liv08-linked");
    tour.press("Open task");
    tour.see("Publish the release notes");
    tour.picture("liv08-task");
}
