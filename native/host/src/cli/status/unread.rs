//! What the agents show while their terminals draw.
use super::super::scripted::{Cli, Mode};
use crate::process::ahead::only;
use std::time::{Duration, Instant};

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

#[test]
fn a_state_stays_until_someone_read_the_screen() {
    let cli = Cli::new(Mode::Idle);
    let line = cli.terminal().line();
    let ready = || only(|| cli.journal.chat().ready);
    assert!(line.ask().is_none(), "nothing is new");
    cli.program.act(|script| script.mode = Mode::Working);
    assert!(ready() && cli.journal.unread());
    line.ask().unwrap().keep(soon());
    assert!(line.ask().is_none(), "it was read a moment ago");
    assert!(!ready() && !cli.journal.unread());
}

#[test]
fn an_agent_that_draws_all_the_time_shows_what_it_did_a_moment_ago() {
    let cli = Cli::new(Mode::Idle);
    let line = cli.terminal().line();
    let ready = || only(|| cli.journal.chat().ready);
    let observed = || cli.journal.state.lock().unwrap().observed;
    let first = observed();
    cli.program.act(|script| script.mode = Mode::Working);
    // The terminal draws again before the picture comes.
    let early = line.ask().unwrap();
    line.prints(b"more");
    early.keep(soon());
    assert!(!ready());
    // Nobody types by such a screen, and the agent does not count as read.
    assert_eq!(observed(), first);
    assert!(cli.journal.unread());
    // An older picture never replaces a newer one.
    let late = line.ask().unwrap();
    line.prints(b"more");
    cli.journal.chat();
    late.keep(soon());
    assert!(cli.journal.port.earlier_frame().is_none());
    assert!(!cli.journal.unread());
}

#[test]
fn a_look_from_before_a_key_does_not_count() {
    for late in [false, true] {
        let cli = Cli::new(Mode::Idle);
        let line = cli.terminal().line();
        cli.program.act(|script| script.mode = Mode::Asking);
        // The key can be the answer to the question in the picture.
        let mut look = line.ask();
        if !late {
            look.take().unwrap().keep(soon());
        }
        let (revision, _) = cli.journal.port.activity();
        let sent = cli.journal.port.paste_if_current(revision, b"y".to_vec());
        assert!(sent.unwrap());
        if let Some(look) = look {
            look.keep(soon());
        }
        assert!(cli.journal.port.earlier_frame().is_none(), "{late}");
    }
}

#[test]
fn nothing_is_typed_by_a_screen_that_only_shows_the_agent() {
    let cli = Cli::new(Mode::Idle);
    cli.stays();
    // A question came up, and nobody has read it yet.
    cli.program.act(|script| script.mode = Mode::Asking);
    let sent = only(|| cli.journal.send("Go on".into(), None, None));
    assert!(sent.is_err());
    assert!(cli.sent().is_empty() && cli.see(|script| script.typed.is_empty()));
}

#[test]
fn an_agent_whose_screen_nobody_has_read_does_not_count_as_read() {
    let cli = Cli::new(Mode::Idle);
    cli.terminal().prints(b"more");
    cli.journal.state.lock().unwrap().observed = None;
    only(|| cli.journal.live());
    assert!(cli.journal.unread());
}

#[test]
fn the_last_screen_counts_for_a_moment_only() {
    let cli = Cli::new(Mode::Idle);
    let line = cli.terminal().line();
    let ready = || only(|| cli.journal.chat().ready);
    line.prints(b"more");
    assert!(ready());
    let long = Instant::now().checked_sub(crate::cli::UNREAD);
    cli.journal.state.lock().unwrap().unread = long;
    assert!(!ready());
    line.ask().unwrap().keep(soon());
    assert!(ready());
}

#[test]
fn a_question_does_not_come_back_after_its_answer_went_in() {
    let cli = Cli::new(Mode::Asking);
    let line = cli.terminal().line();
    let asks = || only(|| cli.journal.attention().is_some());
    assert!(asks());
    cli.journal.state.lock().unwrap().evidence.begins();
    line.prints(b"more");
    assert!(!asks());
}
