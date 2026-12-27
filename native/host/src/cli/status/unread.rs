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
fn a_look_from_before_the_last_change_does_not_count() {
    let cli = Cli::new(Mode::Idle);
    let line = cli.terminal().line();
    let ready = || only(|| cli.journal.chat().ready);
    cli.program.act(|script| script.mode = Mode::Working);
    // The terminal draws again before the picture comes, or before
    // someone uses it.
    let early = line.ask().unwrap();
    line.prints(b"more");
    early.keep(soon());
    assert!(ready());
    line.ask().unwrap().keep(soon());
    line.prints(b"more");
    assert!(ready());
    // Whoever types reads the screen of that moment.
    assert!(!cli.journal.chat().ready);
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
