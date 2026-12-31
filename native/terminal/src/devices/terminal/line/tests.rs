//! A paired terminal behind a slow connection, with a made-up CLI that draws
//! like Codex or like Claude Code. Keys, the wheel, a selection and a paste go
//! through the whole pane, as in the window.
use super::super::Terminals;
use super::*;
use crate::made_up_cli::{Cli, Felt, PASTE};
use eframe::egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, pos2, vec2};
use togle_session::{PairedTerminalScreen, PairedTerminalView, SharedTerminalPane, Wheel};

const SHELL: &str = "pane/AAAAAAAAAAAAAAAAAAAAAA";
/// How much later than the connection alone something may come.
const LATE: Duration = Duration::from_millis(500);

fn screen(cli: &Cli, (cols, rows): (u16, u16), history: u32, whole: bool) -> PairedTerminalScreen {
    let (prompt, col) = cli.prompt(whole);
    let mut all = cli.lines.clone();
    all.extend([String::new(), prompt, "ready".into()]);
    let above = all.len().saturating_sub(rows.into());
    let history = (history as usize).min(above);
    let mut ansi = String::from("\x1b[?2004h\x1b[?25l");
    let shown = &all[above - history..all.len() - history];
    for (row, words) in shown.iter().enumerate() {
        ansi += &format!("\x1b[{};1H{words}", row + 1);
    }
    ansi += &format!("\x1b[{};{}H", shown.len() - 1, col + 1);
    if whole && history == 0 && cli.codex {
        ansi += "\x1b[?25h";
    }
    PairedTerminalScreen {
        fills: false,
        cols,
        rows,
        history: history as u32,
        taken: Some(cli.got.len() as u64),
        scrolled: above as u64,
        kept: Some(above as u64),
        wheel: Wheel::History,
        drawing: None,
        clicks: None,
        ansi,
        marks: Default::default(),
    }
}

enum Way {
    Keys(String),
    Size(u16, u16),
}

/// One terminal over there, and what is on its way there and back.
struct Far {
    pane: Option<String>,
    cli: Cli,
    /// How many bytes it had before this connection.
    before: usize,
    size: (u16, u16),
    handle: Option<u64>,
    asked_size: Option<(u16, u16)>,
    there: VecDeque<(Instant, Way)>,
    back: VecDeque<(Instant, PairedTerminalView)>,
    /// When its keys arrived.
    keys: Vec<Instant>,
}

impl Far {
    fn view(&self, history: u32, whole: bool) -> PairedTerminalView {
        let mut screen = screen(&self.cli, self.size, history, whole);
        screen.taken = screen.taken.map(|taken| taken - self.before as u64);
        PairedTerminalView {
            handle: self.handle.unwrap_or_default(),
            taken: screen.taken,
            screen: Some(screen),
            live: true,
            ..Default::default()
        }
    }
}

struct Net {
    delay: Duration,
    /// This computer's own host takes that long for each answer.
    slow: Duration,
    far: Vec<Far>,
    last: u64,
    tickets: BTreeMap<u64, (Instant, Action)>,
    /// The earlier rows as they were when the device got the question.
    pages: BTreeMap<u64, PairedTerminalView>,
    broken: bool,
    /// What goes there is still on its way.
    holds: bool,
    mended: Instant,
    /// Someone types over there.
    refuses: bool,
    /// It writes a line this often.
    writes: Option<Duration>,
    wrote: Instant,
}

impl Net {
    fn new(delay: u64, far: Vec<(Option<&str>, Cli)>) -> Self {
        let far = far.into_iter().map(|(pane, cli)| Far {
            pane: pane.map(str::to_owned),
            cli,
            before: 0,
            size: (80, 24),
            handle: None,
            asked_size: None,
            there: VecDeque::new(),
            back: VecDeque::new(),
            keys: Vec::new(),
        });
        Self {
            delay: Duration::from_millis(delay),
            slow: Duration::ZERO,
            far: far.collect(),
            last: 4,
            tickets: BTreeMap::new(),
            pages: BTreeMap::new(),
            broken: false,
            holds: false,
            mended: Instant::now(),
            refuses: false,
            writes: None,
            wrote: Instant::now(),
        }
    }

    /// What was on its way is gone, in both directions.
    fn cut(&mut self) {
        self.broken = true;
        self.holds = false;
        for far in &mut self.far {
            far.handle = None;
            far.asked_size = None;
            far.there.clear();
            far.back.clear();
        }
    }

    fn mend(&mut self) {
        self.broken = false;
        self.mended = Instant::now();
    }

    /// Everything that happened over there until now.
    fn run(&mut self) {
        let now = Instant::now();
        while let Some(every) = self.writes.filter(|every| self.wrote + *every <= now) {
            self.wrote += every;
            let far = &mut self.far[0];
            let line = far.cli.lines.len();
            far.cli.lines.push(format!("line {line}."));
            let view = far.view(0, true);
            far.back.push_back((self.wrote + self.delay, view));
        }
        for (ticket, (asked, action)) in &self.tickets {
            let Action::PairedTerminal {
                handle,
                request: PairedTerminalRequest::History { rows, printed, .. },
            } = action
            else {
                continue;
            };
            if *asked + self.delay > now || self.pages.contains_key(ticket) {
                continue;
            }
            if let Some(far) = self.far.iter().find(|far| far.handle == Some(*handle)) {
                let scrolled = far.view(0, true).screen.unwrap().scrolled;
                let more = printed.map_or(0, |printed| scrolled - printed) as u32;
                self.pages.insert(*ticket, far.view(rows + more, true));
            }
        }
        for far in &mut self.far {
            while let Some((at, way)) = far.there.pop_front() {
                if at > now || self.holds {
                    far.there.push_front((at, way));
                    break;
                }
                let home = at + self.delay;
                match way {
                    Way::Keys(_) if self.refuses => {
                        let view = PairedTerminalView {
                            input_refused: true,
                            input_notice: Some("Someone types there. Wait a moment.".into()),
                            screen: None,
                            ..far.view(0, true)
                        };
                        far.back.push_back((home, view));
                    }
                    Way::Keys(keys) => {
                        far.keys.push(at);
                        far.cli.take(&keys);
                        if far.cli.codex {
                            let part = far.view(0, false);
                            far.back.push_back((home, part));
                        }
                        let whole = far.view(0, true);
                        far.back.push_back((home + Duration::from_millis(9), whole));
                    }
                    Way::Size(cols, rows) => {
                        far.size = (cols, rows);
                        let view = far.view(0, true);
                        far.back.push_back((home, view));
                    }
                }
            }
        }
    }

    fn call(&mut self, action: Action) -> Reply {
        self.run();
        let now = Instant::now();
        let there = now + self.delay;
        let gone = || Reply::Error("The other computer disconnected".into());
        let (handle, request) = match action {
            Action::DeviceRead { ticket } => return self.answer(ticket),
            Action::PairedTerminal { handle, request } => (handle, request),
            action => return self.ask(action),
        };
        let Some(far) = self.far.iter_mut().find(|far| far.handle == Some(handle)) else {
            return gone();
        };
        match request {
            PairedTerminalRequest::Follow { size } => {
                assert!(size.is_none(), "a passive view must not send a size");
                let mut news = None;
                while far.back.front().is_some_and(|(at, _)| *at <= now) {
                    news = far.back.pop_front().map(|(_, view)| view);
                    if news.as_ref().is_some_and(|view| view.input_refused) {
                        break;
                    }
                }
                news.map_or(Reply::DeviceReadPending, Reply::PairedTerminal)
            }
            PairedTerminalRequest::Input { text, size } => {
                if let Some((cols, rows)) = size.filter(|_| size != far.asked_size && !self.refuses)
                {
                    far.asked_size = size;
                    far.there.push_back((there, Way::Size(cols, rows)));
                }
                far.there.push_back((there, Way::Keys(text)));
                Reply::Ok
            }
            PairedTerminalRequest::Close => {
                far.handle = None;
                Reply::Ok
            }
            request @ PairedTerminalRequest::History { .. } => {
                self.ask(Action::PairedTerminal { handle, request })
            }
            request => panic!("Unexpected {request:?}"),
        }
    }

    fn ask(&mut self, action: Action) -> Reply {
        self.last += 1;
        self.tickets.insert(self.last, (Instant::now(), action));
        Reply::DeviceReadTicket(self.last)
    }

    fn answer(&mut self, ticket: u64) -> Reply {
        let Some((asked, _)) = self.tickets.get(&ticket) else {
            return Reply::Error("The ticket is gone".into());
        };
        if self.broken || Instant::now() < self.mended.max(*asked) + self.delay * 2 {
            return Reply::DeviceReadPending;
        }
        let (_, action) = self.tickets.remove(&ticket).unwrap();
        self.last += 1;
        let handle = self.last;
        match action {
            Action::OpenPairedTerminal { pane, .. } => {
                let shells = self.far.iter().filter_map(|far| far.pane.clone());
                let shells = shells.map(|id| SharedTerminalPane {
                    id,
                    label: String::new(),
                });
                let shells = pane.is_none().then(|| shells.collect());
                let far = self.far.iter_mut().find(|far| far.pane == pane);
                let far = far.expect("a terminal that is there");
                far.handle = Some(handle);
                far.before = far.cli.got.len();
                Reply::PairedTerminal(PairedTerminalView {
                    panes: shells,
                    ..far.view(0, true)
                })
            }
            Action::PairedTerminal { .. } => match self.pages.remove(&ticket) {
                Some(page) => Reply::PairedTerminal(page),
                None => Reply::Error("The other computer disconnected".into()),
            },
            action => panic!("Unexpected {action:?}"),
        }
    }
}

/// The window with this terminal.
struct Scene {
    net: Arc<Mutex<Net>>,
    line: Line,
    group: Terminals,
    ctx: egui::Context,
    size: egui::Vec2,
    focused: bool,
    began: Instant,
    library: PathBuf,
    /// The words of the last frame, and where each stands.
    painted: Vec<(String, egui::Rect)>,
    copied: Option<String>,
    slowest: Duration,
}

impl Scene {
    fn open(delay: u64, far: Vec<(Option<&str>, Cli)>) -> Option<Self> {
        let library = std::env::var_os("TOGLE_GHOSTTY_VT")?.into();
        let net = Arc::new(Mutex::new(Net::new(delay, far)));
        let host = net.clone();
        let line = Line::to(Box::new(move || {
            let host = host.clone();
            Ok(Box::new(move |action| {
                let slow = host.lock().unwrap().slow;
                std::thread::sleep(slow);
                Ok(host.lock().unwrap().call(action))
            }))
        }));
        let ctx = egui::Context::default();
        // The scenes of a test change the size of the letters. That stays here.
        togle_native_terminal::theme::apply_desktop_style(&ctx);
        ctx.set_theme(egui::Theme::Dark);
        let mut scene = Self {
            net,
            line,
            group: Terminals::default(),
            ctx,
            size: vec2(900., 560.),
            focused: true,
            began: Instant::now(),
            library,
            painted: Vec::new(),
            copied: None,
            slowest: Duration::ZERO,
        };
        scene.until("the first screen", |scene| {
            let panes = &scene.group.panes;
            panes.len() == scene.net().far.len() && panes.values().all(|p| p.screen.frame.is_some())
        });
        scene.until("measured panes", |scene| {
            scene.group.panes.values().all(|pane| pane.size.is_some())
        });
        assert!(scene.net().far.iter().all(|far| far.asked_size.is_none()));
        scene.rest(Duration::from_millis(2 * delay + 100));
        scene.click(pos2(200., 200.));
        Some(scene)
    }

    fn one(codex: bool, delay: u64, lines: usize) -> Option<Self> {
        Self::open(delay, vec![(None, Cli::new(codex, lines))])
    }

    fn net(&self) -> MutexGuard<'_, Net> {
        self.net.lock().unwrap()
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.began.elapsed().as_secs_f64()),
            focused: self.focused,
            events,
            ..Default::default()
        };
        let at = Instant::now();
        let output = self.ctx.clone().run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (group, line) = (&mut self.group, &mut self.line);
                group.update(ctx, line, &self.library, "far", "7", true);
                group.show(ui, None, &mut Default::default());
                group.send_keys(line);
            });
        });
        self.slowest = self.slowest.max(at.elapsed());
        let words = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => {
                Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
            }
            _ => None,
        });
        self.painted = words.collect();
        for command in output.platform_output.commands {
            if let egui::OutputCommand::CopyText(words) = command {
                self.copied = Some(words);
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    }

    fn rest(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.frame(Vec::new());
        }
    }

    fn until(&mut self, what: &str, there: impl Fn(&Self) -> bool) -> Duration {
        let began = Instant::now();
        while !there(self) {
            self.frame(Vec::new());
            if began.elapsed() > Duration::from_secs(12) {
                self.panic_about(what);
            }
        }
        began.elapsed()
    }

    fn panic_about(&self, what: &str) -> ! {
        for (id, pane) in &self.group.panes {
            let left = (&pane.input, pane.position(), pane.handle, pane.ticket);
            println!("{:#?}", self.rows(id.as_deref()));
            println!("{:?} {left:?} {}", pane.fault, pane.live.on);
        }
        let far = &self.net().far[0];
        panic!(
            "{what}: got {:?}, on the way {} and {}",
            far.cli.got,
            far.there.len(),
            far.back.len()
        );
    }

    fn pointer(&mut self, pos: Pos2, pressed: bool) {
        let button = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), button]);
    }

    fn click(&mut self, pos: Pos2) {
        self.pointer(pos, true);
        self.pointer(pos, false);
    }

    fn wheel(&mut self, lines: f32) {
        self.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., lines),
            modifiers: Modifiers::NONE,
        }]);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }

    fn write(&mut self, words: &str) {
        for letter in words.chars() {
            self.frame(vec![Event::Text(letter.to_string())]);
        }
    }

    /// The screen that came from the device, without what the window foresees.
    fn rows(&self, pane: Option<&str>) -> Vec<String> {
        let pane = self.group.panes.get(&pane.map(str::to_owned));
        let frame = pane.and_then(|pane| pane.screen.frame.as_ref());
        let rows = frame.into_iter().flat_map(|frame| &frame.rows).map(|row| {
            let row: String = row.iter().map(|cell| cell.text.as_str()).collect();
            row.trim_end().to_owned()
        });
        rows.collect()
    }

    fn place(&self, words: &str) -> egui::Rect {
        let found = self.painted.iter().find(|(text, _)| text.contains(words));
        found
            .unwrap_or_else(|| panic!("{words}: {:#?}", self.painted))
            .1
    }

    /// The row of the prompt as the last frame painted it, without blanks.
    fn prompt(&self) -> String {
        let y = self.place("›").center().y;
        let row = self
            .painted
            .iter()
            .filter(|(_, at)| at.y_range().contains(y));
        let mut row: Vec<_> = row.collect();
        row.sort_by(|(_, a), (_, b)| a.left().total_cmp(&b.left()));
        // The cursor paints the letter below it once more.
        row.dedup();
        let letters = row.iter().flat_map(|(text, _)| text.chars());
        letters.filter(|letter| !letter.is_whitespace()).collect()
    }

    fn got(&self, terminal: usize) -> String {
        self.net().far[terminal].cli.got.clone()
    }

    fn position(&self) -> u32 {
        self.group.panes[&None].position()
    }
}

/// The thread fails with a key and later with a request in its hands. All
/// terminals of this window share it, so it has to go on.
#[test]
fn a_thread_that_fails_tells_its_panes_and_serves_the_next_question() {
    use crate::made_up_host::Held;
    let typed = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&typed);
    let mut line = Line::to(Box::new(move || {
        let typed = Arc::clone(&kept);
        Ok(Box::new(move |action| match action {
            Action::Tasks => panic!("made up"),
            Action::PairedTerminal {
                request: PairedTerminalRequest::Input { text, .. },
                ..
            } => {
                typed.lock().unwrap().push(text);
                panic!("made up")
            }
            Action::PairedTerminal { .. } => Ok(Reply::DeviceReadPending),
            _ => Ok(Reply::Ok),
        }))
    }));
    let pane = |request| Action::PairedTerminal { handle: 7, request };
    let follow = || pane(PairedTerminalRequest::Follow { size: None });
    assert!(matches!(line.call(follow()), Ok(Reply::DeviceReadPending)));
    let key = pane(PairedTerminalRequest::Input {
        text: "a".into(),
        size: None,
    });
    assert!(matches!(line.call(key), Ok(Reply::Ok)));
    Held::until(|| line.arrived(7).then_some(()));
    assert!(line.call(follow()).is_err(), "the pane connects again");
    assert_eq!(line.unsent(7), Err(UNSURE.to_owned()));
    assert!(!line.sending(7));

    let answer = |line: &mut Line, action: Action| {
        let Ok(Reply::DeviceReadTicket(ticket)) = line.call(action) else {
            panic!("no ticket");
        };
        Held::until(|| match line.call(Action::DeviceRead { ticket }) {
            Ok(Reply::DeviceReadPending) => None,
            answer => Some(answer),
        })
    };
    assert!(answer(&mut line, Action::Tasks).is_err());
    assert!(matches!(answer(&mut line, Action::List), Ok(Reply::Ok)));
    assert_eq!(*typed.lock().unwrap(), ["a"], "no key goes out twice");
}

/// Nobody types and no pane asks again. The window still wakes up when
/// something comes.
#[test]
fn a_quiet_terminal_in_view_wakes_the_window_by_itself() {
    use crate::made_up_host::Held;
    let far = Arc::new(Mutex::new((0, None)));
    let host = Arc::clone(&far);
    let mut line = Line::to(Box::new(move || {
        let host = Arc::clone(&host);
        Ok(Box::new(move |_| {
            let (looks, news) = &mut *host.lock().unwrap();
            *looks += 1;
            Ok(news
                .take()
                .map_or(Reply::DeviceReadPending, Reply::PairedTerminal))
        }))
    }));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        let _ = ctx.run(egui::RawInput::default(), |_| {});
    }
    line.wakes(&ctx);
    let size = Some((80, 24));
    let request = PairedTerminalRequest::Follow { size };
    let answer = line.call(Action::PairedTerminal { handle: 7, request });
    assert!(matches!(answer, Ok(Reply::DeviceReadPending)));
    // The look that the pane asked for is over.
    Held::until(|| (far.lock().unwrap().0 > 0).then_some(()));
    assert!(!ctx.has_requested_repaint());
    far.lock().unwrap().1 = Some(PairedTerminalView {
        handle: 7,
        live: true,
        ..Default::default()
    });
    Held::until(|| line.arrived(7).then_some(()));
    assert!(ctx.has_requested_repaint());
    // Then the thread rests until the pane takes it.
    let looks = far.lock().unwrap().0;
    std::thread::sleep(OUTPUT * 5);
    assert_eq!(far.lock().unwrap().0, looks);
}

/// How often the thread asks the host of this computer in one second.
#[test]
fn looks_get_rare_when_nobody_types_and_end_when_nobody_sees_the_terminal() {
    let start = Instant::now() + Duration::from_secs(3_600);
    let ago = |seconds| Some(start - Duration::from_secs(seconds));
    let lease = |typed, shown| Lease {
        size: Some((120, 40)),
        asked: ago(0),
        typed: ago(typed),
        shown: ago(shown),
        ..Lease::default()
    };
    let looks = |lease: &Lease| {
        let (mut last, mut count) = (None, 0);
        for ms in 0..1_000 {
            let now = start + Duration::from_millis(ms);
            if lease.next(last, now).is_some_and(|at| at <= now) {
                (last, count) = (Some(now), count + 1);
            }
        }
        count
    };
    assert_eq!(looks(&lease(0, 900)), 167, "right after a key");
    assert_eq!(looks(&lease(30, 900)), 63, "an answer can start");
    assert_eq!(looks(&lease(900, 30)), 63, "someone just opened it");
    assert_eq!(looks(&lease(900, 900)), 13, "nobody typed for long");
    let mut writes = lease(900, 900);
    writes.came = ago(0);
    assert_eq!(looks(&writes), 63, "the program writes");
    // The window is in the tray, or another terminal covers this one.
    let mut unseen = lease(30, 30);
    unseen.asked = ago(5);
    assert_eq!(looks(&unseen), 0);
    let mut covered = lease(30, 30);
    covered.size = None;
    assert_eq!(looks(&covered), 0);
}

#[test]
fn keys_after_a_long_idle_leave_at_once_and_arrive_in_order() {
    for (codex, delay) in [(true, 80), (false, 80), (true, 250), (false, 250)] {
        let Some(mut scene) = Scene::one(codex, delay, 3) else {
            return;
        };
        let (felt, mut typed) = (Felt::start(), String::new());
        for words in ["fix the", " tset\x7f\x7f\x7fest", " again"] {
            // Longer than the pane stays lively after a key.
            scene.rest(Duration::from_millis(1_700));
            let before = scene.net().far[0].keys.len();
            let first = Instant::now();
            for letter in words.chars() {
                match letter {
                    '\x7f' => scene.key(Key::Backspace, Modifiers::NONE),
                    letter => scene.write(&letter.to_string()),
                }
            }
            typed.push_str(words);
            scene.until("all keys", |scene| scene.got(0) == typed);
            let arrived = scene.net().far[0].keys[before];
            let took = felt.between(first, arrived);
            assert!(
                took < scene.net().delay + LATE,
                "the first key took {took:?}"
            );
        }
        let mark = if codex { '›' } else { '❯' };
        let prompt = format!("{mark} fix the test again");
        scene.until("the prompt", |scene| scene.rows(None).contains(&prompt));
    }
}

/// Someone sees a letter in the frame that took its key, and not one frame
/// later. That frame is drawn twice, and its key goes out once.
#[test]
fn a_letter_stands_in_the_frame_that_took_its_key() {
    let Some(mut scene) = Scene::one(true, 250, 3) else {
        return;
    };
    // This checks prediction in an established prompt. A passive window
    // no longer sizes the remote program, so let its owner choose a
    // matching grid. A genuine resize invalidates the old prompt until
    // it has proved that it echoes letters again.
    let (cols, rows) = scene.group.panes[&None].size.unwrap();
    scene.net().far[0]
        .there
        .push_back((Instant::now(), Way::Size(cols, rows)));
    scene.until("a matching grid", |scene| {
        let frame = scene.group.panes[&None].screen.frame.as_ref().unwrap();
        frame.rows.len() == usize::from(rows) && frame.rows[0].len() == usize::from(cols)
    });
    // The program has to show one letter first.
    scene.write("a");
    let echo = "› a".to_owned();
    scene.until("the first echo", |scene| scene.rows(None).contains(&echo));
    scene.rest(Duration::from_millis(100));
    assert_eq!(scene.prompt(), "›a");
    for (letter, row) in [("b", "›ab"), ("c", "›abc")] {
        scene.write(letter);
        assert_eq!(scene.prompt(), row);
        assert!(scene.rows(None).contains(&echo), "the real one comes later");
    }
    scene.until("all keys", |scene| scene.got(0) == "abc");
    scene.rest(LATE);
    assert_eq!(scene.got(0), "abc");
    assert_eq!(scene.prompt(), "›abc");
}

#[test]
fn a_slow_host_holds_up_no_frame() {
    let Some(mut scene) = Scene::one(true, 80, 3) else {
        return;
    };
    scene.net().slow = Duration::from_millis(1500);
    scene.slowest = Duration::ZERO;
    scene.write("hello");
    scene.wheel(3.);
    scene.key(Key::End, Modifiers::CTRL | Modifiers::SHIFT);
    scene.until("all keys", |scene| scene.got(0) == "hello");
    // Each of these requests took longer than any frame.
    assert!(scene.slowest < scene.net().slow, "{:?}", scene.slowest);
}

#[test]
fn the_wheel_and_the_keys_go_back_and_to_the_end_while_lines_come() {
    for delay in [80, 250] {
        let Some(mut scene) = Scene::one(delay == 80, delay, 300) else {
            return;
        };
        scene.net().wrote = Instant::now();
        scene.net().writes = Some(Duration::from_millis(30));
        scene.rest(Duration::from_millis(300));
        for _ in 0..6 {
            scene.wheel(2.);
        }
        scene.until("older lines", |scene| {
            let pane = &scene.group.panes[&None];
            let waits = pane.seeking.is_some() || pane.scroll.is_some();
            pane.history > 0 && !waits && pane.decoder.target().is_none()
        });
        let top = scene.rows(None)[0].clone();
        assert!(top.starts_with("line "), "{top}");
        // The lines that someone reads stay where they are.
        for _ in 0..60 {
            scene.frame(Vec::new());
            assert_eq!(scene.rows(None)[0], top);
        }
        let back = scene.position();
        scene.key(Key::PageUp, Modifiers::SHIFT);
        assert!(scene.position() > back);
        scene.until("a page up", |scene| scene.rows(None)[0] != top);
        // The wheel goes to the end again, and so do the keys.
        for by_keys in [false, true] {
            if by_keys {
                scene.wheel(4.);
                scene.until("older lines", |scene| scene.position() > 0);
                scene.key(Key::End, Modifiers::CTRL | Modifiers::SHIFT);
            } else {
                for _ in 0..200 {
                    scene.wheel(-4.);
                }
            }
            scene.until("the newest line", |scene| {
                let newest = scene.net().far[0].cli.lines.len();
                let rows = scene.rows(None);
                let near = |back: usize| rows.contains(&format!("line {}.", newest - back));
                scene.position() == 0 && (1..=20).any(near)
            });
        }
    }
}

/// The page above comes in advance, so the wheel doesn't wait for the way.
#[test]
fn further_turns_of_the_wheel_show_at_once() {
    for writes in [None, Some(Duration::from_millis(40))] {
        let Some(mut scene) = Scene::one(true, 250, 400) else {
            return;
        };
        scene.net().wrote = Instant::now();
        scene.net().writes = writes;
        scene.wheel(4.);
        scene.until("older lines", |scene| scene.group.panes[&None].history > 0);
        for _ in 0..3 {
            scene.until("the page above", |scene| {
                let pane = &scene.group.panes[&None];
                pane.reach() >= pane.history + 24
            });
            let number = |scene: &Scene| -> i64 {
                let top = scene.rows(None)[0].clone();
                let number = top.trim_start_matches("line ").trim_end_matches('.');
                number.parse().unwrap()
            };
            let top = number(&scene);
            scene.wheel(8.);
            scene.frame(Vec::new());
            assert_eq!(number(&scene), top - 24, "{writes:?}");
        }
    }
}

#[test]
fn a_selection_stays_on_its_words_while_lines_come() {
    for delay in [80, 250] {
        let Some(mut scene) = Scene::one(delay == 80, delay, 60) else {
            return;
        };
        let row = scene.rows(None).len() - 6;
        let words = scene.rows(None)[row].clone();
        let (left, right) = {
            let row = scene.place(&words);
            (row.left_center(), row.right_center())
        };
        scene.pointer(left + vec2(1., 0.), true);
        for step in 1..=5 {
            let to = left.lerp(right + vec2(60., 0.), step as f32 / 5.);
            scene.frame(vec![Event::PointerMoved(to)]);
        }
        scene.pointer(right + vec2(60., 0.), false);
        scene.net().wrote = Instant::now();
        scene.net().writes = Some(Duration::from_millis(60));
        let lines = scene.net().far[0].cli.lines.len();
        scene.until("four more lines", |scene| {
            let there = format!("line {}.", lines + 3);
            scene.rows(None).contains(&there)
        });
        assert_ne!(scene.rows(None)[row], words);
        scene.frame(vec![Event::Copy]);
        assert_eq!(scene.copied.as_deref().map(str::trim), Some(words.as_str()));
        assert_eq!(scene.got(0), "");
    }
}

#[test]
fn a_paste_of_several_lines_arrives_once_and_whole() {
    for (codex, delay) in [(true, 80), (false, 250)] {
        let Some(mut scene) = Scene::one(codex, delay, 3) else {
            return;
        };
        let long = "one line of many\n".repeat(2_600);
        scene.write("a");
        scene.frame(vec![Event::Paste("one\ntwo\nthree".into())]);
        scene.write("b");
        scene.frame(vec![Event::Paste(long.clone())]);
        scene.write("c");
        let all = "a[one\ntwo\nthree]b[".to_owned() + &long + "]c";
        let same = move |got: String| {
            let got = got.replace(PASTE.0, "[").replace(PASTE.1, "]");
            got.replace('\r', "\n") == all
        };
        scene.until("both pastes", |scene| same(scene.got(0)));
        scene.rest(Duration::from_millis(300));
        assert!(same(scene.got(0)));
    }
}

#[test]
fn a_new_size_while_someone_types_loses_no_key() {
    for (codex, delay) in [(true, 80), (false, 250)] {
        let Some(mut scene) = Scene::one(codex, delay, 40) else {
            return;
        };
        let words = "the window grows while i write this";
        for (step, letter) in words.chars().enumerate() {
            scene.size = vec2(700. + 11. * step as f32, 420. + 6. * step as f32);
            scene.write(&letter.to_string());
        }
        scene.until("all keys", |scene| scene.got(0) == words);
        scene.until("the last size", |scene| {
            let wanted = scene.group.panes[&None].size;
            wanted.is_some() && wanted == Some(scene.net().far[0].size)
        });
        let prompt = format!("{} {words}", if codex { '›' } else { '❯' });
        scene.until("the prompt", |scene| scene.rows(None).contains(&prompt));
        scene.until("the whole screen", |scene| {
            scene.rows(None).len() == usize::from(scene.net().far[0].size.1)
        });
    }
}

#[test]
fn a_refused_key_is_told_and_never_comes_later() {
    for delay in [80, 250] {
        let Some(mut scene) = Scene::one(true, delay, 3) else {
            return;
        };
        scene.net().refuses = true;
        scene.write("x");
        scene.until("the reason", |scene| {
            let mut words = scene.painted.iter();
            words.any(|(text, _)| text.contains("Someone types there."))
        });
        scene.net().refuses = false;
        scene.rest(Duration::from_millis(100));
        scene.write("yes");
        scene.until("the next keys", |scene| scene.got(0) == "yes");
        scene.rest(Duration::from_millis(300));
        assert_eq!(scene.got(0), "yes");
    }
}

#[test]
fn a_short_break_repeats_no_key_and_goes_on_by_itself() {
    for (delay, sure) in [(80, true), (80, false), (250, true), (250, false)] {
        let Some(mut scene) = Scene::one(delay == 80, delay, 3) else {
            return;
        };
        scene.net().holds = !sure;
        scene.write("ab");
        if sure {
            scene.until("the echo", |scene| {
                scene.rows(None).contains(&"› ab".into())
                    || scene.rows(None).contains(&"❯ ab".into())
            });
        }
        scene.net().cut();
        scene.write("cd");
        scene.rest(Duration::from_millis(500));
        scene.write("ef");
        let told = |scene: &Scene| {
            let mut words = scene.painted.iter();
            words.any(|(text, _)| text.contains("The connection broke"))
        };
        if sure {
            assert!(!told(&scene));
        } else {
            scene.until("the notice", told);
        }
        scene.net().mend();
        scene.until("the terminal again", |scene| scene.group.connected());
        // The keyboard is still here.
        scene.write("gh");
        let all = if sure { "abcdefgh" } else { "gh" };
        scene.until("the last keys", |scene| scene.got(0) == all);
        scene.rest(Duration::from_millis(300));
        assert_eq!(scene.got(0), all);
        assert!(scene.group.panes[&None].fault.is_none());
    }
}

#[test]
fn each_terminal_gets_its_own_keys_also_after_another_window() {
    for delay in [80, 250] {
        let far = vec![(None, Cli::new(true, 3)), (Some(SHELL), Cli::new(false, 3))];
        let Some(mut scene) = Scene::open(delay, far) else {
            return;
        };
        let places = [scene.place("›"), scene.place("❯")].map(|row| row.center());
        let mut all = [String::new(), String::new()];
        for round in 0..6 {
            let terminal = round % 2;
            scene.click(places[terminal]);
            let words = format!("round {round} ");
            scene.write(&words);
            all[terminal] += &words;
            if round > 2 {
                // Another window is in front for a moment.
                scene.focused = false;
                scene.frame(vec![Event::WindowFocused(false)]);
                scene.rest(Duration::from_millis(200));
                scene.focused = true;
                scene.frame(vec![Event::WindowFocused(true)]);
                scene.write("back ");
                all[terminal] += "back ";
            }
        }
        scene.until("all keys", |scene| [scene.got(0), scene.got(1)] == all);
    }
}
