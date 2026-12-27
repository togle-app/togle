use super::*;
use crate::cli::transcript::owner::{
    ask,
    pretend::{Agent, file, id},
    thread,
};
use anyhow::{Result, ensure};
use std::fs::File;

struct Rig {
    root: tempfile::TempDir,
    folder: PathBuf,
}

impl Rig {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("thread-writer-locks");
        fs::create_dir(&folder)?;
        Ok(Self { root, folder })
    }

    fn likely(&self, agent: &Agent) -> Option<String> {
        likely(&self.folder, agent.program()).0
    }

    fn proven(&self, agent: &Agent) -> Option<String> {
        proven(&self.folder, agent.program())
    }

    fn thread(&self, program: Program) -> Option<String> {
        thread(self.root.path(), program, &mut Vec::new(), Some)
    }

    /// How often Windows was asked since the last call.
    fn questions(&self) -> usize {
        questions(&self.folder)
    }

    /// What a look at this moment says. The test chooses the moment, so it
    /// doesn't matter how long the looks before really took.
    fn seems(&self, start: Instant, program: Program) -> Option<String> {
        let home = home(&self.folder);
        let locks = home.ask(&self.folder, start, KNOWN, |_| false)?;
        locks.only(program)
    }

    /// Every answer is from this moment.
    fn answered(&self, at: Instant) {
        let home = home(&self.folder);
        for lock in home.locks.lock().unwrap().held.values_mut() {
            if let Some((asked, _)) = &mut lock.answer {
                *asked = at;
            }
        }
    }

    /// So much time passes without a look.
    fn later(&self, by: Duration) {
        let home = home(&self.folder);
        for lock in home.locks.lock().unwrap().held.values_mut() {
            if let Some((asked, _)) = &mut lock.answer {
                *asked = asked.checked_sub(by).unwrap();
            }
        }
    }
}

#[test]
fn many_sessions_of_one_home_share_a_few_questions() -> Result<()> {
    let rig = Rig::new()?;
    let mut agents = [Agent::new(&rig.folder)?, Agent::new(&rig.folder)?];
    for number in 0..96 {
        File::create(file(&rig.folder, 100 + number))?;
    }
    agents[0].act("lock", 1)?;
    for worker in 2..7 {
        agents[1].act("lock", worker)?;
    }
    // All of them look at the same moment, and then again each second.
    let start = std::sync::Barrier::new(10);
    let now = Instant::now();
    std::thread::scope(|scope| {
        for session in 0..10 {
            let (rig, start, agent) = (&rig, &start, &agents[session % 2]);
            let expected = (session % 2 == 0).then(|| id(1));
            let program = agent.program();
            scope.spawn(move || {
                start.wait();
                for second in 0..5 {
                    let now = now + Duration::from_secs(second);
                    assert_eq!(rig.seems(now, program), expected);
                }
            });
        }
    });
    assert_eq!(rig.questions(), 6, "one for each lock");
    let now = Instant::now();
    rig.answered(now);
    for look in 1..=20 {
        for agent in &agents {
            rig.seems(now + KNOWN / 20 * look, agent.program());
        }
    }
    assert_eq!(rig.questions(), 0, "nothing changed");
    let old = now + KNOWN + Duration::from_millis(1);
    rig.seems(old, agents[0].program());
    assert_eq!(rig.questions(), 6, "the answers are old");
    // Only a program that seems to hold a single lock is worth more.
    assert_eq!(rig.thread(agents[1].program()), None);
    assert_eq!(rig.questions(), 0);
    assert_eq!(rig.thread(agents[0].program()), Some(id(1)));
    assert_eq!(rig.questions(), 6);
    Ok(())
}

#[test]
fn a_new_writer_is_found_at_the_next_look() -> Result<()> {
    let rig = Rig::new()?;
    let (mut first, mut second) = (Agent::new(&rig.folder)?, Agent::new(&rig.folder)?);
    first.act("lock", 1)?;
    assert_eq!(rig.likely(&first), Some(id(1)));
    assert_eq!(rig.likely(&second), None);
    second.act("lock", 2)?;
    assert_eq!(rig.likely(&second), Some(id(2)));
    assert_eq!(rig.questions(), 2, "nobody asks about the first again");
    // A worker makes it unclear which one a person sees.
    second.act("lock", 3)?;
    assert_eq!(rig.likely(&second), None);
    assert_eq!(rig.thread(second.program()), None);
    second.act("free", 3)?;
    assert_eq!(rig.proven(&second), Some(id(2)));
    Ok(())
}

#[test]
fn a_lock_that_goes_to_another_program_is_noticed() -> Result<()> {
    let rig = Rig::new()?;
    let (mut first, mut second) = (Agent::new(&rig.folder)?, Agent::new(&rig.folder)?);
    first.act("lock", 1)?;
    assert_eq!(rig.thread(first.program()), Some(id(1)));
    // Nobody looks while it is free. The first one still runs.
    first.act("free", 1)?;
    second.act("lock", 1)?;
    assert_eq!(rig.likely(&first), Some(id(1)), "an old answer");
    assert_eq!(rig.thread(first.program()), None, "which names nobody");
    assert_eq!(rig.thread(second.program()), Some(id(1)));
    // The same without a session that asks for the first one.
    second.act("free", 1)?;
    first.act("lock", 1)?;
    rig.later(KNOWN);
    assert_eq!(rig.thread(first.program()), Some(id(1)));
    // Somebody sees that it is free in between.
    first.act("free", 1)?;
    assert_eq!(rig.likely(&first), None);
    second.act("lock", 1)?;
    assert_eq!(rig.likely(&second), Some(id(1)));
    // An answer about a program that ended is no answer.
    drop(second);
    first.act("lock", 1)?;
    assert_eq!(rig.likely(&first), Some(id(1)));
    let ended = first.program();
    drop(first);
    assert_eq!(rig.thread(ended), None);
    Ok(())
}

#[test]
fn a_program_with_the_number_of_an_earlier_one_gets_nothing() -> Result<()> {
    let rig = Rig::new()?;
    let mut agent = Agent::new(&rig.folder)?;
    agent.act("lock", 1)?;
    let now = agent.program();
    let earlier = Program {
        began: now.began - 10_000_000,
        ..now
    };
    assert_eq!(rig.thread(earlier), None);
    assert_eq!(likely(&rig.folder, earlier).0, None);
    assert_eq!(proven(&rig.folder, earlier), None);
    // The answer is about the earlier one, and the number belongs to this one.
    let lock = Lock {
        asking: None,
        answer: Some((Instant::now(), Holder::One(earlier))),
    };
    home(&rig.folder)
        .locks
        .lock()
        .unwrap()
        .held
        .insert(id(1), lock);
    rig.questions();
    assert_eq!(rig.likely(&agent), Some(id(1)));
    assert_eq!(rig.questions(), 1, "the answer doesn't count any more");
    Ok(())
}

#[test]
fn a_file_that_several_have_open_names_nobody() -> Result<()> {
    let rig = Rig::new()?;
    let (mut writer, mut reader) = (Agent::new(&rig.folder)?, Agent::new(&rig.folder)?);
    writer.act("lock", 1)?;
    writer.act("lock", 2)?;
    reader.act("open", 2)?;
    reader.act("lock", 3)?;
    for agent in [&writer, &reader] {
        assert_eq!(rig.likely(agent), None);
        assert_eq!(rig.thread(agent.program()), None);
    }
    assert_eq!(super::writer(&rig.folder, &id(1), &HashSet::new()), None);
    writer.act("free", 1)?;
    reader.act("free", 2)?;
    rig.later(UNCLEAR);
    assert_eq!(rig.thread(writer.program()), Some(id(2)));
    assert_eq!(rig.thread(reader.program()), Some(id(3)));
    Ok(())
}

#[test]
fn the_writer_of_a_terminal_may_hold_only_its_workers_besides() -> Result<()> {
    let rig = Rig::new()?;
    let (mut agent, mut other) = (Agent::new(&rig.folder)?, Agent::new(&rig.folder)?);
    agent.act("lock", 1)?;
    agent.act("lock", 2)?;
    other.act("lock", 3)?;
    let none = HashSet::new();
    let workers = HashSet::from([id(2)]);
    let writer = |number, children| super::writer(&rig.folder, &id(number), children);
    assert_eq!(writer(1, &none), None);
    assert_eq!(writer(1, &workers), Some(agent.program()));
    assert_eq!(writer(3, &none), Some(other.program()));
    rig.questions();
    assert_eq!(writer(1, &workers), Some(agent.program()));
    assert_eq!(
        rig.questions(),
        2,
        "nobody needs to know who holds a worker"
    );
    // It moves to another terminal between two looks.
    agent.act("free", 1)?;
    assert_eq!(writer(1, &workers), None);
    other.act("lock", 1)?;
    assert_eq!(writer(1, &workers), None, "that one writes to another too");
    Ok(())
}

#[test]
fn a_second_conversation_from_another_running_terminal_counts_at_once() -> Result<()> {
    let rig = Rig::new()?;
    let (mut first, mut second) = (Agent::new(&rig.folder)?, Agent::new(&rig.folder)?);
    first.act("lock", 1)?;
    second.act("lock", 2)?;
    let program = first.program();
    let writer = || super::writer(&rig.folder, &id(1), &HashSet::new());
    assert_eq!(writer(), Some(program));
    assert_eq!(rig.thread(program), Some(id(1)));
    // Both go on, and nobody looks while the second lock is free.
    second.act("free", 2)?;
    first.act("lock", 2)?;
    assert_eq!(rig.likely(&first), Some(id(1)), "an old answer");
    assert_eq!(rig.thread(program), None, "which names nobody");
    first.act("free", 2)?;
    second.act("lock", 2)?;
    assert_eq!(writer(), Some(program));
    second.act("free", 2)?;
    first.act("lock", 2)?;
    assert_eq!(writer(), None, "it writes to both");
    Ok(())
}

#[test]
fn a_question_without_an_answer_holds_up_nobody_for_long() -> Result<()> {
    let rig = Rig::new()?;
    let (mut first, mut second) = (Agent::new(&rig.folder)?, Agent::new(&rig.folder)?);
    first.act("lock", 1)?;
    second.act("lock", 2)?;
    let program = first.program();
    assert_eq!(rig.thread(program), Some(id(1)));
    // Somebody asks about the second lock, and Windows never answers.
    let asked = Instant::now().checked_sub(PATIENCE - Duration::from_secs(1));
    let home = home(&rig.folder);
    home.locks
        .lock()
        .unwrap()
        .held
        .get_mut(&id(2))
        .unwrap()
        .asking = asked;
    let start = Instant::now();
    assert_eq!(rig.thread(program), None, "that lock can be its own");
    assert_eq!(super::writer(&rig.folder, &id(1), &HashSet::new()), None);
    // One second in all, and more on a busy computer.
    assert!(start.elapsed() < PATIENCE * 6);
    // Another lock of the same name is another question.
    second.act("free", 2)?;
    assert_eq!(rig.likely(&first), Some(id(1)));
    second.act("lock", 2)?;
    assert_eq!(rig.thread(program), Some(id(1)));
    Ok(())
}

#[test]
fn both_ways_to_ask_name_the_same_program_and_never_the_host() -> Result<()> {
    let rig = Rig::new()?;
    let mut agent = Agent::new(&rig.folder)?;
    agent.act("lock", 1)?;
    let path = file(&rig.folder, 1);
    let own = vec![agent.child.id()];
    ensure!(matches!(ask::direct(&path), ask::Direct::Told(pids) if pids == own));
    ensure!(ask::restart_manager(&path) == Some(own));
    assert_eq!(ask::holder(&path), Some(Holder::One(agent.program())));
    agent.act("free", 1)?;
    assert_eq!(ask::holder(&path), None, "nobody holds it");
    Ok(())
}
