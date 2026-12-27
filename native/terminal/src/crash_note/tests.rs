//! A real panic needs a process of its own. Each window here is this test
//! program again, with a made-up data folder.
use super::*;
use std::process::{Child, Command, Output, Stdio};

const WINDOW: &str = "crash_note::tests::a_window_that_ends";
/// How such a window ends, and the words in its panic.
const END: &str = "TOGLE_NOTE_END";
const SECRET: &str = "TOGLE_NOTE_SECRET";
const WORDS: &str = "meet Mara at the blue door";
/// No system gives out this number.
const NOBODY: u32 = 4_294_967_294;

#[inline(never)]
fn the_place_of_the_fault() {
    let words = std::env::var(SECRET).unwrap_or_default();
    std::hint::black_box(&words);
    panic!("no answer to {words}");
}

#[test]
#[ignore = "a test of the notes starts it"]
fn a_window_that_ends() {
    let end = std::env::var(END).expect("a test of the notes");
    let open = watch();
    let folder = togle_native_host::dev_home().unwrap();
    match end.as_str() {
        "ordinary" => {}
        "panic" => the_place_of_the_fault(),
        "none" => {
            let nothing: Option<u32> = std::hint::black_box(None);
            std::hint::black_box(nothing.unwrap());
        }
        "thread" => {
            let thread = std::thread::Builder::new().name("togle-beside".into());
            let thread = thread.spawn(the_place_of_the_fault).unwrap();
            assert!(thread.join().is_err());
        }
        "threads" => {
            let places: [fn(); 2] = [|| panic!("one"), || panic!("two")];
            let threads = places.map(std::thread::spawn);
            assert!(threads.into_iter().all(|thread| thread.join().is_err()));
        }
        // A page that fails in each frame, while the window goes on.
        "frames" => {
            let mut longest = Duration::ZERO;
            for _ in 0..25 {
                let since = Instant::now();
                assert!(std::panic::catch_unwind(the_place_of_the_fault).is_err());
                longest = longest.max(since.elapsed());
                std::thread::sleep(Duration::from_millis(100));
            }
            std::fs::write(folder.join("longest"), longest.as_millis().to_string()).unwrap();
        }
        "graphics" => {
            for _ in 0..3 {
                graphics("the device is lost");
                graphics("no memory");
            }
        }
        "error" => {
            let error = Error::AppCreation(std::env::var(SECRET).unwrap().into());
            open.as_ref().unwrap().failed(&error);
        }
        "wait" => {
            std::fs::write(folder.join("here"), "").unwrap();
            while !folder.join("go").exists() {
                std::thread::sleep(AGAIN);
            }
        }
        // It runs none of the last steps, like a stack overflow.
        code => std::process::exit(code.parse::<u32>().unwrap() as i32),
    }
}

fn window(folder: &Path, end: &str) -> Command {
    let mut window = Command::new(std::env::current_exe().unwrap());
    window
        .args(["--exact", WINDOW, "--ignored", "--nocapture"])
        .env("TOGLE_NATIVE_DEV_DATA", folder)
        .env(END, end)
        .env(SECRET, WORDS)
        .env_remove("RUST_BACKTRACE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    window
}

fn run(folder: &Path, end: &str) -> Output {
    window(folder, end).output().unwrap()
}

fn data() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn notes(folder: &Path) -> Notes {
    Notes {
        folder: folder.to_owned(),
        build: "a made-up build".to_owned(),
    }
}

fn written(folder: &Path) -> String {
    let text = fs::read_to_string(folder.join(FILE)).unwrap_or_default();
    // The file has the notes and one empty line between two, nothing else.
    let notes = notes(folder).read().unwrap();
    let whole = notes.join("\n\n");
    assert_eq!(text.strip_suffix('\n').unwrap_or_default(), whole);
    text
}

fn marks(folder: &Path) -> Vec<Mark> {
    let files = fs::read_dir(folder.join(MARKS));
    let files = files.into_iter().flatten();
    files
        .filter_map(|file| Mark::read(file.unwrap().path()))
        .collect()
}

fn leave_mark(folder: &Path, pid: u32, began: u64, text: &str) {
    let mark = folder.join(MARKS).join(format!("{pid}-{began}"));
    save_desktop_setting(&mark, text).unwrap();
}

fn wait_for(what: &str, mut there: impl FnMut() -> bool) {
    let late = Instant::now() + Duration::from_secs(30);
    while !there() {
        assert!(Instant::now() < late, "never came: {what}");
        std::thread::sleep(AGAIN);
    }
}

/// A window that is open now.
fn open(folder: &Path) -> Child {
    let window = window(folder, "wait").spawn().unwrap();
    wait_for("the window", || folder.join("here").exists());
    window
}

#[test]
fn a_panic_leaves_its_place_and_none_of_its_words() {
    let data = data();
    let ended = run(data.path(), "panic");
    assert_eq!(ended.status.code(), Some(101));
    // The launcher keeps what the window prints. The words stay out of it too.
    let said = String::from_utf8_lossy(&ended.stderr).into_owned();
    let place = "panicked at terminal\\src\\crash_note\\tests.rs:";
    assert!(said.replace('/', "\\").contains(place), "{said}");
    assert!(!said.contains(WORDS), "{said}");
    let mut asked = window(data.path(), "panic");
    let asked = asked.env("RUST_BACKTRACE", "0").output().unwrap();
    assert!(String::from_utf8_lossy(&asked.stderr).contains(WORDS));

    let text = written(data.path());
    for word in WORDS.split(' ').filter(|word| word.len() > 3) {
        assert!(!text.contains(word), "{word} in {text}");
    }
    assert!(text.contains(": a panic\n"), "{text}");
    let place = "\n  place: terminal/src/crash_note/tests.rs:";
    assert!(text.contains(place), "{text}");
    assert!(text.contains(&format!("\n  kind: {OTHER_KIND}\n")));
    let checks = if cfg!(debug_assertions) { "on" } else { "off" };
    let level = env!("TOGLE_OPT_LEVEL");
    let build = format!("\n  build: debug assertions {checks}, optimization level {level}\n");
    assert!(text.contains(&build), "{text}");
    // The first name is the function with the fault, not the panic itself.
    let (_, names) = text.split_once("\n  way: ").unwrap();
    let first = names.lines().next().unwrap();
    assert!(first.ends_with("the_place_of_the_fault"), "{text}");
    assert!(names.contains("a_window_that_ends"), "{text}");
}

#[test]
fn a_kind_that_is_the_same_for_everyone_is_named() {
    let data = data();
    assert_eq!(run(data.path(), "none").status.code(), Some(101));
    let text = written(data.path());
    let kind = "\n  kind: called `Option::unwrap()` on a `None` value\n";
    assert!(text.contains(kind), "{text}");

    let known = |text| kind_of(text) != OTHER_KIND;
    assert_eq!(
        kind_of("byte index 1 is not a char boundary; it is inside 'é' of `my secret`"),
        "byte index"
    );
    assert_eq!(
        kind_of("called `Result::unwrap()` on an `Err` value: Os { message: \"my file\" }"),
        "called `Result::unwrap()` on an `Err` value"
    );
    assert_eq!(kind_of("wgpu error: Validation Error\n\nmy label"), {
        "wgpu error: Validation Error"
    });
    // A wider kind never hides a more exact one.
    for kind in KINDS {
        assert_eq!(kind_of(kind), *kind);
    }
    assert!(!known("my attempt to add with overflow"));
    assert_eq!(super::kind(None), OTHER_KIND);
}

fn kind_of(text: &str) -> &'static str {
    super::kind(Some(text))
}

/// The texts of Rust itself, as this version of Rust writes them.
#[test]
fn the_kinds_have_the_texts_of_this_rust() {
    use std::{cell::RefCell, hint::black_box, panic::catch_unwind};
    let texts: [(&str, fn()); 8] = [
        ("index out of bounds", || {
            black_box(black_box(&[1, 2][..])[black_box(5)]);
        }),
        ("range end index", || {
            black_box(&black_box(&[1, 2][..])[..black_box(5)]);
        }),
        ("attempt to divide by zero", || {
            black_box(1 / black_box(0));
        }),
        ("min > max", || {
            black_box(1_f32.clamp(black_box(2.), black_box(1.)));
        }),
        ("min > max", || {
            black_box(1.clamp(black_box(2), black_box(1)));
        }),
        ("RefCell already", || {
            let cell = RefCell::new(1);
            let _first = cell.borrow_mut();
            drop(black_box(&cell).borrow_mut());
        }),
        ("byte index", || {
            black_box(&black_box("é")[..black_box(1)]);
        }),
        (
            "called `Result::unwrap()` on an `Err` value: PoisonError",
            || {
                let lock = std::sync::Mutex::new(1);
                let _ = catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let _held = lock.lock().unwrap();
                    std::panic::resume_unwind(Box::new(()));
                }));
                drop(lock.lock().unwrap());
            },
        ),
    ];
    for (expected, work) in texts {
        let panic = catch_unwind(work).unwrap_err();
        let text = panic.downcast_ref::<String>().map(String::as_str);
        let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
        let found = super::kind(text);
        assert!(found != OTHER_KIND, "{text:?}");
        assert!(found.contains(expected), "{text:?} is {found}");
    }
}

#[test]
fn a_panic_on_another_thread_names_that_thread() {
    let data = data();
    // The window goes on, and ends in an ordinary way.
    assert_eq!(run(data.path(), "thread").status.code(), Some(0));
    let text = written(data.path());
    assert!(text.contains("\n  thread: togle-beside\n"), "{text}");
    assert!(text.contains("the_place_of_the_fault"), "{text}");
    assert!(!text.contains("blue"), "{text}");
    assert!(marks(data.path()).is_empty());
}

#[test]
fn windows_that_write_at_once_lose_no_note() {
    let data = data();
    let start = || window(data.path(), "threads").spawn().unwrap();
    let windows: Vec<_> = (0..3).map(|_| start()).collect();
    for window in windows {
        assert!(window.wait_with_output().unwrap().status.success());
    }
    let text = written(data.path());
    let notes: Vec<_> = text.split("\n\n").collect();
    assert_eq!(notes.len(), 6, "{text}");
    for note in &notes {
        assert_eq!(note.matches(": a panic\n").count(), 1, "{note}");
    }
    // Of two that come at once in a window, one at least has its names.
    let named = notes.iter().filter(|note| note.contains("\n  way: "));
    assert!(named.count() >= 3, "{text}");
}

#[test]
fn a_window_that_goes_on_after_a_panic_has_one_note_and_no_end() {
    let data = data();
    assert!(run(data.path(), "frames").status.success());
    let text = written(data.path());
    assert_eq!(text.matches(": a panic\n").count(), 1, "{text}");
    assert_eq!(text.matches("\n  way: ").count(), 1, "{text}");
    assert_eq!(text.matches(AGAIN_AT).count(), 1, "{text}");
    assert!(!text.contains("ended"), "{text}");
    assert!(marks(data.path()).is_empty());
    // The search for the names does not hold up the window.
    let longest = fs::read_to_string(data.path().join("longest")).unwrap();
    println!("The longest frame with a panic took {longest} ms.");
    assert!(longest.parse::<u128>().unwrap() < 1_500, "{longest} ms");
}

#[test]
fn the_same_place_on_another_way_has_a_note_of_its_own() {
    let data = data();
    let notes = notes(data.path());
    let first = note("now", 7, "a panic", &[("place", "ui.rs:1:2")]);
    for way in ["today", "tasks", "today", "tasks", "today"] {
        notes.begin(&first).unwrap();
        let whole = format!("{first}\n  way: {way}");
        notes.complete(&first, &whole).unwrap();
    }
    let text = written(data.path());
    assert_eq!(text.matches("\n  way: today\n").count(), 1, "{text}");
    assert_eq!(text.matches("\n  way: tasks\n").count(), 1, "{text}");
    assert_eq!(text.matches(AGAIN_AT).count(), 2, "{text}");
    assert_eq!(text.matches(": a panic\n").count(), 2, "{text}");
    // Another window with the same fault.
    let other = note("now", 8, "a panic", &[("place", "ui.rs:1:2")]);
    notes.begin(&other).unwrap();
    assert_eq!(written(data.path()).matches(": a panic\n").count(), 3);
}

#[test]
fn errors_of_the_graphics_have_their_kind_and_no_end() {
    let data = data();
    assert!(run(data.path(), "graphics").status.success());
    let text = written(data.path());
    assert_eq!(text.matches(": an error of the graphics\n").count(), 2);
    for kind in ["the device is lost", "no memory"] {
        let line = format!("\n  kind: {kind}\n");
        assert_eq!(text.matches(&line).count(), 1, "{text}");
    }
    assert!(!text.contains("ended"), "{text}");
    // Without a window that is watched it does nothing.
    graphics("a test");
}

#[test]
fn an_open_window_is_left_alone_while_another_one_ends() {
    let data = data();
    let mut first = open(data.path());
    assert_eq!(marks(data.path()).len(), 1);
    // Another window comes and goes. The first one is still open.
    assert!(run(data.path(), "ordinary").status.success());
    assert_eq!(written(data.path()), "");
    let left = marks(data.path());
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].pid, first.id());
    // A window that is ended from outside.
    first.kill().unwrap();
    first.wait().unwrap();
    assert_eq!(marks(data.path()).len(), 1);
    assert!(run(data.path(), "ordinary").status.success());
    let text = written(data.path());
    let line = format!("window {}: ended without closing\n", first.id());
    assert_eq!(text.matches(&line).count(), 1, "{text}");
    assert!(text.contains("\n  exit code: not known."), "{text}");
    assert!(marks(data.path()).is_empty());
    // It is told once.
    assert!(run(data.path(), "ordinary").status.success());
    assert_eq!(written(data.path()), text);
}

#[test]
fn an_ordinary_end_leaves_nothing() {
    let data = data();
    let ended = run(data.path(), "ordinary");
    assert!(ended.status.success());
    assert!(String::from_utf8_lossy(&ended.stderr).trim().is_empty());
    assert!(!data.path().join(FILE).exists());
    assert!(marks(data.path()).is_empty());
}

#[test]
fn an_error_of_the_window_has_its_kind_only() {
    let data = data();
    assert!(run(data.path(), "error").status.success());
    let text = written(data.path());
    assert!(text.contains(": an error of the window\n"), "{text}");
    let kind = "\n  kind: the app could not start in its window\n";
    assert!(text.contains(kind), "{text}");
    assert!(!text.contains("blue"), "{text}");
    assert!(marks(data.path()).is_empty());
}

#[test]
fn a_mark_of_a_process_that_is_gone_becomes_a_note() {
    let data = data();
    let began = 1_766_829_600_123;
    let end = "a build\nended 1766833200000 -1073741571\n";
    leave_mark(data.path(), NOBODY, began, end);
    notes(data.path()).settle().unwrap();
    let text = written(data.path());
    let at = time(1_766_833_200_000);
    let expected = format!(
        "{at}, window {NOBODY}: ended without closing\n  exit code: 0xC00000FD, stack overflow\n  build: a build\n  open since: {}, process {NOBODY}\n",
        time(began)
    );
    assert_eq!(text, expected);
    assert!(marks(data.path()).is_empty());
    // A mark that could not be removed is not written down twice.
    leave_mark(data.path(), NOBODY, began, end);
    notes(data.path()).settle().unwrap();
    assert_eq!(written(data.path()), expected);
}

#[test]
fn a_process_number_that_another_program_has_now_is_not_the_window() {
    let data = data();
    let own = std::process::id();
    let began = togle_native_host::program_began(own).unwrap();
    // macOS does not tell when a program began.
    if began == 0 {
        return;
    }
    leave_mark(data.path(), own, began, "a build");
    leave_mark(data.path(), own, began - 3_600_000, "a build");
    notes(data.path()).settle().unwrap();
    let text = written(data.path());
    assert_eq!(text.matches("ended without closing").count(), 1, "{text}");
    assert!(text.contains(&time(began - 3_600_000)), "{text}");
    let left = marks(data.path());
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].began, began);
}

#[test]
fn a_folder_that_nobody_can_write_does_not_stop_the_window() {
    let data = data();
    // A file has the place of the folder.
    let folder = data.path().join("data");
    fs::write(&folder, "").unwrap();
    assert!(run(&folder, "ordinary").status.success());
    let ended = run(&folder, "panic");
    assert_eq!(ended.status.code(), Some(101));
    // The place still goes to the log of the launcher.
    let said = String::from_utf8_lossy(&ended.stderr).into_owned();
    assert!(
        said.contains("panicked at ") && !said.contains(WORDS),
        "{said}"
    );
    assert!(notes(&folder).complete("", "a note").is_err());
    // Other files in the folder with the marks are no marks.
    let folder = data.path().join("other");
    fs::create_dir_all(folder.join(MARKS).join("12-34-56")).unwrap();
    fs::write(folder.join(MARKS).join("notes.txt"), "").unwrap();
    notes(&folder).settle().unwrap();
    assert_eq!(written(&folder), "");
}

#[test]
fn the_file_keeps_the_last_fifty_notes() {
    let data = data();
    let notes = notes(data.path());
    for number in 0..MOST + 5 {
        let line = [("kind", format!("number {number}."))];
        let line = line.each_ref().map(|(name, value)| (*name, value.as_str()));
        notes
            .complete("", &note("now", 7, "a panic", &line))
            .unwrap();
    }
    let text = written(data.path());
    assert_eq!(text.matches(": a panic\n").count(), MOST);
    assert!(!text.contains("number 4."));
    assert!(text.starts_with("now, window 7: a panic\n  kind: number 5.\n\nnow"));
    assert!(text.ends_with("number 54.\n"));
}

#[test]
fn a_place_has_no_folders_of_the_computer_that_built_it() {
    for (file, expected) in [
        (
            r"C:\Users\Mara\.cargo\registry\src\index.crates.io-19\egui-0.33.3\src\ui.rs",
            "egui-0.33.3/src/ui.rs",
        ),
        (
            "/home/mara/.cargo/git/checkouts/winit-cb/f22b/src/event.rs",
            "winit-cb/f22b/src/event.rs",
        ),
        (
            "/rustc/58cf8f/library/core/src/option.rs",
            "library/core/src/option.rs",
        ),
        (r"terminal\src\main.rs", "terminal/src/main.rs"),
    ] {
        assert_eq!(in_the_code(file), expected);
    }
}

#[test]
fn a_stack_has_names_without_files_and_without_the_panic() {
    let stack = "   0: std::backtrace::Backtrace::force_capture
             at C:\\Users\\Mara\\backtrace.rs:12:3
   1: std::panicking::panic_with_hook
   2: core::panicking::panic_fmt
   3: togle::draw::h0123456789abcdef
             at ./src/draw.rs:7:1
      togle::inside
   4: <unknown>
   5: std::panicking::catch_unwind
   6: main
";
    let names = way(stack);
    assert_eq!(
        names,
        [
            "togle::draw",
            "togle::inside",
            "std::panicking::catch_unwind",
            "main"
        ]
    );
    let deep: String = (0..90).map(|n| format!("  {n}: again\n")).collect();
    assert_eq!(way(&deep).len(), WAY);
}

/// `dev.ps1` waits for the window and knows its exit code.
#[cfg(windows)]
#[test]
fn the_launcher_adds_the_exit_code() {
    let data = data();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dev.ps1");
    let run_through = |end: &str| {
        let words = "
            $ErrorActionPreference = 'Stop'
            $ast = [Management.Automation.Language.Parser]::ParseFile($env:TOGLE_NOTE_SCRIPT, [ref]$null, [ref]$null)
            $function = $ast.Find({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Add-DevWindowEnd' }, $true)
            . ([scriptblock]::Create($function.Extent.Text))
            $window = Start-Process -FilePath $env:TOGLE_NOTE_PROGRAM -ArgumentList $env:TOGLE_NOTE_ARGUMENTS -PassThru -NoNewWindow
            $null = $window.Handle
            $window.WaitForExit()
            Add-DevWindowEnd $window
            exit 0";
        let ended = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", words])
            .env("TOGLE_NOTE_SCRIPT", &script)
            .env("TOGLE_NOTE_PROGRAM", std::env::current_exe().unwrap())
            .env(
                "TOGLE_NOTE_ARGUMENTS",
                format!("--exact {WINDOW} --ignored"),
            )
            .env("TOGLE_NATIVE_DEV_DATA", data.path())
            .env(END, end)
            .env(SECRET, WORDS)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ended.stderr).into_owned();
        assert!(ended.status.success(), "{said}");
        // A code that could not be written down is only a warning.
        print!("{}", String::from_utf8_lossy(&ended.stdout));
    };
    // The code of a stack overflow. A real one would leave a crash report of
    // Windows for each run of this test.
    run_through("3221225725");
    let left = marks(data.path());
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].ended.map(|(_, code)| code), Some(0xC000_00FD));
    // The next window ends with a panic. It tells of the one before it.
    run_through("panic");
    let text = written(data.path());
    let code = "\n  exit code: 0xC00000FD, stack overflow\n";
    assert_eq!(text.matches(code).count(), 1, "{text}");
    assert_eq!(text.matches(": a panic\n").count(), 1, "{text}");
    run_through("ordinary");
    let text = written(data.path());
    assert!(text.contains("\n  exit code: 101, a panic\n"), "{text}");
    assert!(marks(data.path()).is_empty());
}
