//! The lock on the session table. Every request and the work of each second
//! share it. A build with the feature `table-trace` also writes down who held
//! it, for how long, and who waited behind whom. No package has that feature.

#[cfg(not(feature = "table-trace"))]
mod plain {
    pub(in crate::server) use std::sync::{Mutex, MutexGuard};

    pub(in crate::server) struct Doing;

    #[inline]
    pub(in crate::server) fn doing(_: &str) -> Doing {
        Doing
    }
}
#[cfg(not(feature = "table-trace"))]
pub(super) use plain::*;

#[cfg(feature = "table-trace")]
mod traced {
    use std::{
        cell::Cell,
        collections::{BTreeMap, BTreeSet},
        ops::{Deref, DerefMut},
        sync::{
            self, LazyLock, LockResult, PoisonError,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant},
    };

    /// Holding the table for this long is written down on its own.
    const LONG: Duration = Duration::from_millis(20);

    #[derive(Default)]
    struct Times(Vec<u32>);

    impl Times {
        fn add(&mut self, time: Duration) {
            self.0.push(time.as_micros().try_into().unwrap_or(u32::MAX));
        }

        fn show(&self) -> serde_json::Value {
            let mut all = self.0.clone();
            all.sort_unstable();
            let at = |part: usize| all.get((all.len() * part / 100).min(all.len().max(1) - 1));
            serde_json::json!({
                "count": all.len(), "sum": all.iter().map(|&t| u64::from(t)).sum::<u64>(),
                "median": at(50), "p95": at(95), "max": all.last(),
            })
        }
    }

    #[derive(Default)]
    struct Seen {
        /// How long it held the table.
        held: Times,
        /// How long it waited for the table, and who had it then.
        waited: Times,
        behind: BTreeMap<&'static str, u64>,
        /// From the request to its answer, or one part of a second's work.
        whole: Times,
    }

    #[derive(Default)]
    struct Book {
        seen: BTreeMap<&'static str, Seen>,
        long: Vec<(u64, &'static str, u64)>,
        names: BTreeSet<&'static str>,
    }

    static BOOK: LazyLock<sync::Mutex<Book>> = LazyLock::new(sync::Mutex::default);
    static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
    thread_local!(static NAME: Cell<&'static str> = const { Cell::new("other") });

    /// Names what this thread does from here on, until the value goes away.
    pub(in crate::server) struct Doing {
        before: &'static str,
        began: Instant,
    }

    pub(in crate::server) fn doing(name: &str) -> Doing {
        let name = {
            let mut book = BOOK.lock().unwrap();
            match book.names.get(name) {
                Some(name) => *name,
                None => {
                    let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
                    book.names.insert(name);
                    name
                }
            }
        };
        Doing {
            before: NAME.replace(name),
            began: Instant::now(),
        }
    }

    impl Drop for Doing {
        fn drop(&mut self) {
            let name = NAME.replace(self.before);
            let mut book = BOOK.lock().unwrap();
            let seen = book.seen.entry(name).or_default();
            seen.whole.add(self.began.elapsed());
        }
    }

    pub(in crate::server) struct Mutex<T> {
        table: sync::Mutex<T>,
        /// Place in `HOLDERS` of the one that has it, or 0.
        holder: AtomicUsize,
    }

    static HOLDERS: LazyLock<sync::Mutex<Vec<&'static str>>> =
        LazyLock::new(|| sync::Mutex::new(vec!["free"]));

    fn place(name: &'static str) -> usize {
        let mut all = HOLDERS.lock().unwrap();
        all.iter().position(|has| *has == name).unwrap_or_else(|| {
            all.push(name);
            all.len() - 1
        })
    }

    pub(in crate::server) struct MutexGuard<'a, T> {
        table: Option<sync::MutexGuard<'a, T>>,
        holder: &'a AtomicUsize,
        since: Instant,
    }

    impl<T> Mutex<T> {
        pub fn new(table: T) -> Self {
            LazyLock::force(&BEGAN);
            report();
            Self {
                table: sync::Mutex::new(table),
                holder: AtomicUsize::new(0),
            }
        }

        fn taken<'a>(&'a self, table: sync::MutexGuard<'a, T>) -> MutexGuard<'a, T> {
            self.holder.store(place(NAME.get()), Ordering::Relaxed);
            MutexGuard {
                table: Some(table),
                holder: &self.holder,
                since: Instant::now(),
            }
        }

        pub fn lock(&self) -> LockResult<MutexGuard<'_, T>> {
            let asked = Instant::now();
            let had = HOLDERS.lock().unwrap()[self.holder.load(Ordering::Relaxed)];
            let table = self.table.lock();
            let waited = asked.elapsed();
            {
                let mut book = BOOK.lock().unwrap();
                let seen = book.seen.entry(NAME.get()).or_default();
                seen.waited.add(waited);
                if waited > Duration::from_millis(1) {
                    *seen.behind.entry(had).or_default() += waited.as_micros() as u64;
                }
            }
            match table {
                Ok(table) => Ok(self.taken(table)),
                Err(error) => Err(PoisonError::new(self.taken(error.into_inner()))),
            }
        }

        pub fn try_lock(&self) -> Result<MutexGuard<'_, T>, sync::TryLockError<MutexGuard<'_, T>>> {
            match self.table.try_lock() {
                Ok(table) => Ok(self.taken(table)),
                Err(sync::TryLockError::WouldBlock) => Err(sync::TryLockError::WouldBlock),
                Err(sync::TryLockError::Poisoned(error)) => Err(sync::TryLockError::Poisoned(
                    PoisonError::new(self.taken(error.into_inner())),
                )),
            }
        }
    }

    impl<T> Deref for MutexGuard<'_, T> {
        type Target = T;
        fn deref(&self) -> &T {
            self.table.as_ref().unwrap()
        }
    }

    impl<T> DerefMut for MutexGuard<'_, T> {
        fn deref_mut(&mut self) -> &mut T {
            self.table.as_mut().unwrap()
        }
    }

    impl<T> Drop for MutexGuard<'_, T> {
        fn drop(&mut self) {
            let held = self.since.elapsed();
            self.holder.store(0, Ordering::Relaxed);
            drop(self.table.take());
            let mut book = BOOK.lock().unwrap();
            let name = NAME.get();
            book.seen.entry(name).or_default().held.add(held);
            if held >= LONG {
                let at = (Instant::now() - held).duration_since(*BEGAN);
                book.long
                    .push((at.as_millis() as u64, name, held.as_millis() as u64));
            }
        }
    }

    /// Writes the book twice a second into the file that `TOGLE_TABLE_TRACE` names.
    fn report() {
        let Some(path) = std::env::var_os("TOGLE_TABLE_TRACE") else {
            return;
        };
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let page = {
                    let book = BOOK.lock().unwrap();
                    let seen: BTreeMap<_, _> = book
                        .seen
                        .iter()
                        .map(|(name, seen)| {
                            let row = serde_json::json!({
                                "held": seen.held.show(), "waited": seen.waited.show(),
                                "whole": seen.whole.show(), "behind": seen.behind,
                            });
                            (*name, row)
                        })
                        .collect();
                    serde_json::json!({"seen": seen, "long": book.long})
                };
                let _ = std::fs::write(&path, page.to_string());
            }
        });
    }
}
#[cfg(feature = "table-trace")]
pub(super) use traced::*;

/// One part of the work of each second.
pub(super) fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let _doing = doing(name);
    work()
}
