//! The shapes of the line icons. They come from `docs/prototype/astra`: `Icon.tsx`, `ui.jsx` (which wins when both have
//! a name), `WindowBar` in `navigation.jsx` and `Status` in `ui.jsx`. `Paste` and `Select` are for a terminal on a
//! phone, which the prototype has no buttons for.

/// An element of an svg.
#[derive(Clone, Copy, Debug)]
pub(super) enum Shape {
    Path(&'static str),
    /// A path with its own stroke width.
    Thick(f32, &'static str),
    /// The inside of a closed path of lines and arcs, without a line.
    Area(&'static str),
    /// Left, top, width, height and the radius of the corners.
    Rect(f32, f32, f32, f32, f32),
    /// The middle and the radius.
    Circle(f32, f32, f32),
    /// A circle that is filled too.
    Disc(f32, f32, f32),
    /// The middle and the radius of a dashed circle, and the length of a dash and a gap.
    Dashes(f32, f32, f32, f32, f32),
}
use Shape::{Area, Circle, Dashes, Disc, Path, Rect, Thick};

macro_rules! symbols {
    ($($name:ident => [$($shape:expr),+ $(,)?],)+) => {
        /// Every line icon of the product.
        #[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
        pub enum Symbol {
            $($name),+
        }

        impl Symbol {
            #[cfg(test)]
            pub const ALL: &[Symbol] = &[$(Symbol::$name),+];

            pub(super) fn shapes(self) -> &'static [Shape] {
                match self {
                    $(Symbol::$name => &[$($shape),+],)+
                }
            }
        }
    };
}

symbols! {
    AddTask => [Path("M2 6l2 2 4-5m3 3h10M2 15l2 2 4-5m3 3h3m5-2v7m-3.5-3.5h7")],
    Agents => [Circle(9., 8., 3.), Path("M3 21v-2a6 6 0 0 1 12 0v2M16 5a3 3 0 0 1 0 6M21 21v-2a6 6 0 0 0-4-5.65")],
    Alert => [Circle(12., 12., 9.), Path("M12 7.5v5.5M12 16.5h.01")],
    Archive => [Path("M3 4h18v5H3zM5 9v11h14V9M10 13h4")],
    ArrowNe => [Path("M6 18 18 6M7 6h11v11")],
    ArrowRight => [Path("M4 12h16m-6-6 6 6-6 6")],
    ArrowUp => [Path("M12 20V4m-7 7 7-7 7 7")],
    Ask => [
        Path("M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z"),
        Path("M9.6 9.2a2.5 2.5 0 0 1 4.8.9c0 1.6-2.4 2.2-2.4 2.2M12 15.2h.01"),
    ],
    Closed => [Area("M2 0l20 12-20 12z")],
    Back => [Path("M19 12H5M12 19l-7-7 7-7")],
    Bell => [Path("M3 17h18l-2-3v-4a7 7 0 0 0-14 0v4zM10 20q2 2 4 0")],
    Bolt => [Path("M14 2 4 14h7l-1 8 10-13h-7z")],
    Book => [Path("M12 6c-2-2-6-2-10-1v14c4-1 8-1 10 1 2-2 6-2 10-1V5c-4-1-8-1-10 1Zm0 0v14")],
    Bot => [
        Path("M12 7V3H9M7 7h10a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3v-7a3 3 0 0 1 3-3ZM2 12v3m20-3v3M9 12v3m6-3v3"),
    ],
    Both => [Path("M14 16H3a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h15a1 1 0 0 1 1 1v2M9 16v4m-4 0h8M16 10h6v11h-6z")],
    Branch => [
        Path("M8 5a2 2 0 1 1-4 0 2 2 0 1 1 4 0Zm0 14a2 2 0 1 1-4 0 2 2 0 1 1 4 0ZM6 7v10M20 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0ZM18 8v1a5 5 0 0 1-5 5h-2a5 5 0 0 0-4 3"),
    ],
    Calendar => [Rect(3., 5., 18., 16., 3.), Path("M3 10h18M8 3v4M16 3v4M7 14h2m3 0h1m3 0h1m-10 3h2m3 0h1")],
    Calendar2 => [
        Path("M5 5h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2Zm3-3v5m8-5v5M3 10h18m-13 4h2m4 0h2m-8 3h2"),
    ],
    Camera => [
        Path("M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"),
        Circle(12., 13., 4.),
    ],
    Check => [Path("M20 6 9 17l-5-5")],
    CheckCircle => [Path("M21 12a9 9 0 1 1-4-7.5M9 11l3 3 9-10")],
    Chevron => [Path("m6 9 6 6 6-6")],
    Clock => [Circle(12., 12., 9.), Path("M12 7v5l3 2")],
    Close => [Path("M18 6 6 18M6 6l12 12")],
    Coffee => [Path("M3 9h14v6a5 5 0 0 1-5 5H8a5 5 0 0 1-5-5Zm14 1h2a3 3 0 0 1 0 6h-2M6 3v2m4-2v2m4-2v2")],
    Command => [Path("M9 9H6a3 3 0 1 1 3-3v12a3 3 0 1 1-3-3h12a3 3 0 1 1-3 3V6a3 3 0 1 1 3 3H9")],
    Compose => [
        Path("M13 4H5a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h13a2 2 0 0 0 2-2v-8M16 5l3 3M8 16l1-4L18 3q1-1 2 0l1 1q1 1 0 2l-9 9z"),
    ],
    Copy => [Rect(9., 9., 12., 12., 2.), Path("M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1")],
    Corner => [Path("M14 4h6v6m0-6L9 15M17 13v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1h6")],
    Crop => [Path("M6 2v14a2 2 0 0 0 2 2h14M2 6h14a2 2 0 0 1 2 2v14")],
    Down => [Path("M12 5v14M19 12l-7 7-7-7")],
    Email => [Path("M5 5h14q2 0 2 2v10q0 2-2 2H5q-2 0-2-2V7q0-2 2-2ZM4 7l8 6 8-6")],
    Enter => [Path("M20 5v10H4m5-5-5 5 5 5")],
    Expand => [Path("M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6")],
    External => [Path("M13 4h7v7M20 4 10 14m-1-9H4v15h15v-5")],
    EyeOff => [
        Path("M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19m-6.72-1.07a3 3 0 1 1-4.24-4.24"),
        Path("M1 1l22 22"),
    ],
    File => [Path("M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"), Path("M14 3v5h5")],
    Filter => [Path("M3 5h18M6 12h12M10 19h4")],
    Folder => [Path("M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM3 10h18")],
    FolderFill => [Area("M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z")],
    FolderPlus => [Path("M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM12 10v6M9 13h6")],
    GeniChat => [Path("M5 4h14q2 0 2 2v10q0 2-2 2H9l-6 3V6q0-2 2-2zM7 9h10m-10 4h6")],
    GeniExternal => [Path("M6 18 18 6M8 6h10v10")],
    GeniList => [Path("M10 6h11M10 12h11M10 18h11M3 6l1.5 1.5L7 4.5M3 12l1.5 1.5L7 10.5M3 18l1.5 1.5L7 16.5")],
    GeniPause => [Path("M8 5v14m8-14v14")],
    GeniSpark => [Path("M10 4q-1 7-8 8 7 1 8 8 1-7 8-8-7-1-8-8ZM19 2v6m-3-3h6")],
    GeniUsage => [
        Path("M3 7h4m5 0h9M3 17h9m5 0h4M12 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0m5 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0"),
    ],
    GeniWave => [Path("M3 9v6m4-9v12M12 3v18m5-15v12m4-9v6")],
    Github => [Circle(7., 6., 3.), Circle(7., 18., 3.), Circle(17., 6., 3.), Path("M7 9v6m10-6v2q0 6-7 6")],
    Globe => [Circle(12., 12., 9.), Path("M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18")],
    Hash => [Path("M9 3 5 21M19 3l-4 18M3 9h18M2 15h18")],
    History => [Path("M3 11a9 9 0 1 1 2.7 7M3 4v7h7"), Path("M12 7v5l3 2")],
    Home => [Path("M3 11 12 4l9 7M5 10v10h5v-6h4v6h5V10")],
    Idea => [Path("M9 17h6c0-3 4-4 4-9a7 7 0 1 0-14 0c0 5 4 6 4 9ZM10 20h4m-3 2h2")],
    Inbox => [Path("m3 13 3-9h12l3 9v6a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z"), Path("M3 13h5l2 3h4l2-3h5")],
    Info => [Path("M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0Zm-9-1v5m0-9v.5")],
    Jira => [Path("M12 3 21 10 12 17 3 10ZM5 16l7 5 7-5")],
    Keyboard => [Path("M2 5h20v14H2zM6 9h.1M10 9h.1M14 9h.1M18 9h.1M7 12h.1m4 0h.1m4 0h.1m-7 3h8")],
    Laptop => [Path("M4 16V5h16v11M2 16h20l-2 3H4Z")],
    Left => [Path("m15 6-6 6 6 6")],
    Link => [Path("m9 15 6-6m-5-2 3-3a5 5 0 1 1 7 7l-3 3m-3 3-3 3a5 5 0 0 1-7-7l3-3")],
    Lock => [Path("M7 11V8a5 5 0 0 1 10 0v3M6 11h12q1 0 1 1v8H5v-8q0-1 1-1Z")],
    Mail => [Path("M4 5h16q1 0 1 1v12q0 1-1 1H4q-1 0-1-1V6q0-1 1-1ZM3 7l9 6 9-6")],
    Maximize => [Rect(5., 5., 14., 14., 1.5)],
    Mic => [Rect(9., 2., 6., 12., 3.), Path("M5 10v2a7 7 0 0 0 14 0v-2M12 19v3M8 22h8")],
    Minimize => [Path("M5 12h14")],
    Minus => [Path("M5 12h14")],
    Monitor => [Rect(2., 3., 20., 14., 2.), Path("M8 21h8M12 17v4")],
    Moon => [Path("M20.5 14.2A8.5 8.5 0 0 1 9.8 3.5a8.8 8.8 0 1 0 10.7 10.7Z")],
    More => [Thick(3., "M6 12h.1M12 12h.1M18 12h.1")],
    Opened => [Area("M0 2h24L12 22z")],
    Offline => [Path("M2 2l20 20M5 9q-2 1-3 2m6 2-3 2m3 3q4-4 8 0m-4 3h.1M9 6a17 17 0 0 1 13 5m-9 0q3 0 6 4")],
    Panel => [Path("M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1ZM15 4v16")],
    Paperclip => [
        Path("m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"),
    ],
    Paste => [Path("M9 5H6a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1h-3M9 12h6M9 16h6"), Rect(9., 3., 6., 4., 1.)],
    Pause => [Rect(5., 4., 4., 16., 1.), Rect(15., 4., 4., 16., 1.)],
    Paused => [Path("M9 5v14M15 5v14")],
    Pencil => [Path("M12 20h9M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4z")],
    Person => [Path("M16 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM4 20a8 7 0 0 1 16 0")],
    Phone => [Path("M7 2h10a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2Zm4 16.5h2")],
    Pin => [Path("M14 3l7 7-3 1-4 4v4l-9-9h4l4-4 1-3zM9 15l-6 6")],
    Play => [Path("M7 4.5v15a1 1 0 0 0 1.5.86l12-7.5a1 1 0 0 0 0-1.72l-12-7.5A1 1 0 0 0 7 4.5z")],
    Plug => [Path("M9 2v6M15 2v6M6 8h12v3a6 6 0 0 1-12 0zM12 17v5")],
    Plus => [Path("M12 5v14M5 12h14")],
    Quote => [Path("M4 7h6v6l-4 5M14 7h6v6l-4 5")],
    Record => [Circle(12., 12., 9.), Disc(12., 12., 4.)],
    Refresh => [Path("M20 11a8 8 0 1 0-2 6M20 5v6h-6")],
    Refused => [Circle(12., 12., 9.), Path("m5.6 5.6 12.8 12.8")],
    Reply => [Path("M9 5 2 12l7 7v-4c6 0 9 1 13 5-1-7-4-11-13-11z")],
    Restore => [
        Rect(5., 9., 10., 10., 1.5),
        Path("M9 9V6.5A1.5 1.5 0 0 1 10.5 5h7A1.5 1.5 0 0 1 19 6.5v7a1.5 1.5 0 0 1-1.5 1.5H15"),
    ],
    Retry => [Path("M4 9V3m0 6h6M4 9a8.5 8.5 0 1 1 0 6")],
    Right => [Path("m9 6 6 6-6 6")],
    Search => [Circle(10.5, 10.5, 6.5), Path("m16 16 4 4")],
    Select => [Path("M7 4H3v16h4M17 4h4v16h-4M12 7v10M9.5 7h5M9.5 17h5")],
    SelectArrow => [Path("M0 0 4 4 8 0")],
    Send => [Path("M12 19V5M5 12l7-7 7 7")],
    Server => [Rect(2., 3., 20., 7., 2.), Rect(2., 14., 20., 7., 2.), Path("M6 6.5h.01M6 17.5h.01")],
    Settings => [
        Circle(12., 12., 3.),
        Path("M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"),
    ],
    Shell => [Path("M4 4h16a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1Zm3 5 3 3-3 3m6 0h4")],
    Shield => [Path("M12 2c3 2 5 3 9 3v6c0 5-5 9-9 11-4-2-9-6-9-11V5c4 0 6-1 9-3Zm-4 9 3 3 5-5")],
    Shrink => [Path("M9 3v6H3M21 9h-6V3m0 18v-6h6m-18 0h6v6")],
    Sidebar => [Rect(3., 3., 18., 18., 3.), Path("M9 3v18")],
    Slack => [Path("M10 3 6 21M18 3l-4 18M4 8h17M3 16h17")],
    Slash => [Path("M16 3 8 21")],
    Sliders => [
        Path("M3 7h3m4 0h11M3 17h11m4 0h3M10 7a2 2 0 1 0-4 0 2 2 0 1 0 4 0Zm8 10a2 2 0 1 0-4 0 2 2 0 1 0 4 0Z"),
    ],
    SmallX => [Path("M6 6l12 12M18 6 6 18")],
    Sort => [Path("M4 6h16M4 12h11M4 18h6")],
    Sparkle => [Path("M12 3l1.9 5.6L19.5 10.5l-5.6 1.9L12 18l-1.9-5.6L4.5 10.5l5.6-1.9z")],
    Split => [Path("M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1ZM12 4v16")],
    SplitDown => [Path("M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1ZM3 12h18")],
    Stop => [Rect(6., 6., 12., 12., 2.)],
    Store => [
        Path("M3 9l1.5-5h15L21 9"),
        Path("M3 9a3 3 0 0 0 6 0 3 3 0 0 0 6 0 3 3 0 0 0 6 0"),
        Path("M5 12v8h14v-8M10 20v-5h4v5"),
    ],
    Sun => [
        Path("M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5"),
    ],
    Tasks => [Path("M10 6h11M10 12h11M10 18h11"), Path("m3 6 1.5 1.5L7 4.5M3 12l1.5 1.5L7 10.5M3 18l1.5 1.5L7 16.5")],
    Terminal => [Path("m5 17 6-5-6-5M13 18h7")],
    Thought => [Path("M7 17a4 4 0 0 1-.6-7.95A5 5 0 0 1 16 7.5a4.5 4.5 0 0 1 1 8.9V17z"), Circle(6., 20.5, 1.)],
    Todo => [Path("M3 6.4 5.1 8.5 9 4.5M13 6.5h8M13 17h6"), Circle(6., 17., 3.)],
    Trash => [Path("M3 6h18M9 6V3h6v3m4 0-1 14H6L5 6m5 4v6m4-6v6")],
    Up => [Path("m6 15 6-6 6 6")],
    Usage => [Path("M5 19V12m7 7V5m7 14v-9")],
    Video => [Path("M4 5h11v14H4a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2Zm11 5 7-4v12l-7-4")],
    Wrench => [
        Path("M21 6.6a5.6 5.6 0 0 1-7 6.8l-7.1 7.1a2.4 2.4 0 0 1-3.4-3.4l7.1-7.1a5.6 5.6 0 0 1 6.8-7l-3.6 3.6 3.6 3.6z"),
    ],
    // A ring of 16 points at nine tenths of its size, with the sign in it.
    Waiting => [
        Area("M.8 8a7.2 7.2 0 0 1 14.4 0 7.2 7.2 0 0 1-14.4 0zM1.7 8a6.3 6.3 0 0 0 12.6 0 6.3 6.3 0 0 0-12.6 0z"),
        Area("M7.1 4.4a.9.9 0 0 1 1.8 0V8a.9.9 0 0 1-1.8 0z"),
        Area("M7.1 10.7a.9.9 0 0 1 1.8 0 .9.9 0 0 1-1.8 0z"),
    ],
    WindowMinimize => [Path("M1 6.5h10")],
    WindowMaximize => [Path("M1.5 1.5h9v9h-9z")],
    WindowRestore => [Path("M3.5 3.5v-2h7v7h-2 M1.5 3.5h7v7h-7z")],
    WindowClose => [Path("M1.5 1.5l9 9m0-9-9 9")],
    WorkingDots => [Dashes(10., 10., 7.6, 0.1, 4.67)],
    WorkingArc => [Path("M10 2.4A7.6 7.6 0 0 1 17.6 10")],
    ReadyRing => [Circle(10., 10., 7.6)],
    ReadyArc => [Dashes(10., 10., 7.6, 37., 48.)],
}
