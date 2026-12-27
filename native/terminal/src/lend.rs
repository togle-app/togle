//! Lends a part of its owner to the code that draws it. Such code often needs
//! the owner as well, so the part leaves it for that time. A frame that fails
//! in between is dropped, and the window goes on with the next one. The part
//! has to be back by then, or what someone wrote is gone.
use std::{
    mem,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Takes a part out of its owner, lets `draw` use both, and puts the part
/// back. A panic goes on after that, so the frame still fails. What `draw`
/// puts in the same place meanwhile is lost.
pub fn part<O: ?Sized, T: Default, R>(
    owner: &mut O,
    place: impl Fn(&mut O) -> &mut T,
    draw: impl FnOnce(&mut O, &mut T) -> R,
) -> R {
    let part = mem::take(place(owner));
    taken(owner, part, draw, |owner, part| *place(owner) = part)
}

/// The same for a part that leaves its owner and comes back in a way of its
/// own, such as an entry of a map. `back` runs after a panic too.
pub fn taken<O: ?Sized, T, R>(
    owner: &mut O,
    mut part: T,
    draw: impl FnOnce(&mut O, &mut T) -> R,
    back: impl FnOnce(&mut O, T),
) -> R {
    let drawn = catch_unwind(AssertUnwindSafe(|| draw(owner, &mut part)));
    back(owner, part);
    match drawn {
        Ok(drawn) => drawn,
        Err(panic) => resume_unwind(panic),
    }
}

/// The same for something that is open or not, such as a dialog. `draw` says
/// whether it stays. This returns the one that closes. Its place keeps what
/// `draw` put there then, so one dialog can open the next one. A panic closes
/// nothing.
pub fn open<O: ?Sized, T>(
    owner: &mut O,
    place: impl Fn(&mut O) -> &mut Option<T>,
    draw: impl FnOnce(&mut O, &mut T) -> bool,
) -> Option<T> {
    let mut open = place(owner).take()?;
    let drawn = catch_unwind(AssertUnwindSafe(|| draw(owner, &mut open)));
    if matches!(drawn, Ok(false)) {
        return Some(open);
    }
    *place(owner) = Some(open);
    if let Err(panic) = drawn {
        resume_unwind(panic);
    }
    None
}

/// Takes a lock, also after some code failed while it held it. Otherwise one
/// failure would end every later frame that needs the lock.
pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs the work of a thread that the window waits for, until a step says that
/// it is over. A panic ends only its own step. `failed` then tells everyone who
/// waits for that step, or they would wait forever. The work goes on also when
/// that fails.
pub fn steps<W>(worker: &mut W, step: impl Fn(&mut W) -> Option<()>, failed: impl Fn(&mut W)) {
    loop {
        match catch_unwind(AssertUnwindSafe(|| step(worker))) {
            Ok(Some(())) => {}
            Ok(None) => return,
            Err(_) => drop(catch_unwind(AssertUnwindSafe(|| failed(worker)))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Page {
        draft: String,
        dialog: Option<String>,
        frames: usize,
    }

    /// A frame that fails, as the window sees it.
    fn fails(draw: impl FnOnce()) -> bool {
        catch_unwind(AssertUnwindSafe(draw)).is_err()
    }

    #[test]
    fn a_part_is_back_after_a_good_frame_and_after_a_failed_one() {
        let mut page = Page {
            draft: "Hello".into(),
            ..Page::default()
        };
        let long = lend_draft(&mut page, |page, draft| {
            assert!(page.draft.is_empty(), "the page has it only once");
            page.frames += 1;
            draft.push_str(" there");
            draft.len()
        });
        assert_eq!((long, page.draft.as_str()), (11, "Hello there"));

        assert!(fails(|| {
            lend_draft(&mut page, |page, draft| {
                page.frames += 1;
                draft.push('!');
                panic!("made up");
            })
        }));
        assert_eq!((page.frames, page.draft.as_str()), (2, "Hello there!"));
    }

    fn lend_draft<R>(page: &mut Page, draw: impl FnOnce(&mut Page, &mut String) -> R) -> R {
        part(page, |page| &mut page.draft, draw)
    }

    fn lend_dialog(
        page: &mut Page,
        draw: impl FnOnce(&mut Page, &mut String) -> bool,
    ) -> Option<String> {
        open(page, |page| &mut page.dialog, draw)
    }

    #[test]
    fn an_entry_of_a_map_comes_back_after_a_failed_frame_too() {
        let mut drafts = BTreeMap::from([(7, "Hello".to_owned())]);
        let mut write = |fails: bool| {
            let draft = drafts.remove(&7).unwrap_or_default();
            taken(
                &mut drafts,
                draft,
                |drafts, draft| {
                    assert!(drafts.is_empty());
                    draft.push('!');
                    assert!(!fails, "made up");
                },
                |drafts, draft| {
                    drafts.insert(7, draft);
                },
            );
        };
        assert!(fails(|| write(true)));
        assert!(!fails(|| write(false)));
        assert_eq!(drafts, BTreeMap::from([(7, "Hello!!".to_owned())]));
    }

    #[test]
    fn a_dialog_stays_until_it_closes_and_a_failed_frame_closes_nothing() {
        let mut page = Page::default();
        lend_dialog(&mut page, |_, _| panic!("nothing is open"));
        page.dialog = Some("One".into());

        lend_dialog(&mut page, |_, dialog| {
            dialog.push('!');
            true
        });
        assert_eq!(page.dialog.as_deref(), Some("One!"));

        assert!(fails(|| {
            lend_dialog(&mut page, |page, _| {
                page.dialog = None;
                panic!("made up");
            });
        }));
        assert_eq!(page.dialog.as_deref(), Some("One!"));

        // One dialog opens the next one.
        let closed = lend_dialog(&mut page, |page, _| {
            page.dialog = Some("Two".into());
            false
        });
        assert_eq!(closed.as_deref(), Some("One!"));
        assert_eq!(page.dialog.as_deref(), Some("Two"));

        lend_dialog(&mut page, |_, _| false);
        assert_eq!(page.dialog, None);
    }

    #[test]
    fn a_step_that_fails_is_told_and_the_work_goes_on() {
        let mut log = Vec::new();
        steps(
            &mut log,
            |log| {
                log.push("step");
                assert!(log.len() != 2, "made up");
                (log.len() < 4).then_some(())
            },
            |log| log.push("failed"),
        );
        assert_eq!(log, ["step", "step", "failed", "step"]);
    }

    #[test]
    fn the_work_goes_on_when_nobody_can_be_told_either() {
        let mut count = 0;
        assert!(!fails(|| steps(
            &mut count,
            |count| {
                *count += 1;
                assert!(*count > 2, "made up");
                None
            },
            |_| panic!("made up"),
        )));
        assert_eq!(count, 3);
    }

    #[test]
    fn a_lock_opens_again_after_a_failure_while_it_was_held() {
        let count = Mutex::new(1);
        assert!(fails(|| {
            let _held = lock(&count);
            panic!("made up");
        }));
        assert!(count.is_poisoned());
        *lock(&count) += 1;
        assert_eq!(*lock(&count), 2);
    }
}
