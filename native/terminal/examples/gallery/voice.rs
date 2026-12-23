//! The voice bar in every step of a dictation, and its part of Settings.
use super::super::{Shot, Studio};
use eframe::egui::{
    CentralPanel, Color32, Context, Frame, Id, Margin, Pos2, Rect, Ui, UiBuilder, pos2, vec2,
};
use togle_native_terminal::{
    theme,
    ui::{
        Density,
        keys::{Hotkey, KeyEditor, KeyRow, Keys},
        show::{Mark, ShowSurface, shade},
        voice_bar::{BAR_ROOM, BarPhase, BarView, Wave, voice_bar},
        voice_settings::{VoiceForm, VoicePage},
    },
};
use togle_session::voice::{
    Microphone, Snippet, SpeechState, Vocabulary, VoiceSettings, VoiceState, Word,
};

/// Something of another app lies behind the bar.
const BEHIND: Color32 = Color32::from_rgb(92, 104, 122);

fn view(phase: BarPhase) -> BarView {
    BarView {
        phase,
        keys: "F9".into(),
        hold: true,
        ..BarView::default()
    }
}

fn wave() -> Wave {
    let mut wave = Wave::default();
    let levels = [
        0.1, 0.3, 0.8, 0.5, 0.9, 0.4, 0.6, 1., 0.7, 0.3, 0.5, 0.2, 0.1,
    ];
    for (at, level) in levels.into_iter().enumerate() {
        wave.push(level, at as f64);
    }
    wave
}

/// The same bar closed and open, one step after the other.
fn steps() -> Vec<(BarView, bool)> {
    let listening = BarView {
        microphone: Some("Headset microphone".into()),
        destination: "Notepad".into(),
        ..view(BarPhase::Listening)
    };
    let quiet = BarView {
        quiet: true,
        ..listening.clone()
    };
    let busy = BarView {
        message: "Cleaning up your text…".into(),
        destination: "Notepad".into(),
        ..view(BarPhase::Busy)
    };
    let done = BarView {
        message: "Text entered".into(),
        ..view(BarPhase::Done)
    };
    let ready = BarView {
        message: "Copied. Press Ctrl+V to paste.".into(),
        text:
            "Please send the updated menu to the kitchen before Friday. We need 12 boxes of rice."
                .into(),
        copied: true,
        ..view(BarPhase::Ready)
    };
    let failed = BarView {
        message: "The microphone did not finish. Try dictation again.".into(),
        ..view(BarPhase::Failed)
    };
    let taken = BarView {
        taken: true,
        ..view(BarPhase::Idle)
    };
    vec![
        (view(BarPhase::Idle), false),
        (view(BarPhase::Idle), true),
        (taken, true),
        (listening.clone(), false),
        (
            BarView {
                in_call: true,
                ..listening.clone()
            },
            false,
        ),
        (listening, true),
        (quiet, true),
        (busy.clone(), false),
        (busy, true),
        (done.clone(), false),
        (ready.clone(), false),
        (ready, true),
        (failed, true),
    ]
}

fn bars(ctx: &Context) {
    let back = Frame::NONE.fill(BEHIND);
    CentralPanel::default().frame(back).show(ctx, |ui| {
        let wave = wave();
        for (at, (view, open)) in steps().iter().enumerate() {
            let (row, column) = (at / 4, at % 4);
            let corner = Pos2::ZERO + BAR_ROOM * vec2(column as f32, row as f32);
            let place = Rect::from_min_size(corner, BAR_ROOM);
            let mut ui = ui.new_child(UiBuilder::new().id_salt(at).max_rect(place));
            voice_bar(&mut ui, Id::new(("bar", at)), view, *open, &wave);
        }
    });
}

fn state() -> VoiceState {
    VoiceState {
        settings: VoiceSettings::default(),
        vocabulary: Vocabulary {
            words: vec![
                Word {
                    id: 1,
                    word: "Togle".into(),
                    heard_as: "toggle".into(),
                },
                Word {
                    id: 2,
                    word: "Cherrywood".into(),
                    heard_as: String::new(),
                },
            ],
            snippets: vec![Snippet {
                id: 3,
                phrase: "my work email".into(),
                text: "maya@example.com".into(),
            }],
        },
        speech: SpeechState::Ready {
            with: "Parakeet and Whisper large-v3-turbo · GPU".into(),
        },
        online: Some("OpenAI".into()),
        editor: Some("Codex".into()),
    }
}

fn card(ctx: &Context, title: &str, add: impl FnOnce(&mut Ui)) {
    CentralPanel::default().show(ctx, |ui| {
        let palette = theme::palette(ui.visuals());
        Frame::NONE
            .fill(palette.bg)
            .stroke((1_f32, palette.line))
            .corner_radius(14)
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.heading(title);
                add(ui);
            });
    });
}

/// A made-up screen, and what a person drew on it.
fn show(ctx: &Context, surface: &mut ShowSurface) {
    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
        let place = ui.max_rect();
        let painter = ui.painter().clone();
        painter.rect_filled(place, 0, Color32::from_rgb(214, 222, 232));
        for row in 0..6 {
            let at = pos2(60., 60. + row as f32 * 62.);
            let line = Rect::from_min_size(at, vec2(700. - row as f32 * 60., 34.));
            painter.rect_filled(line, 6, Color32::from_rgb(120, 140 + row * 10, 170));
        }
        if let Some(part) = surface.part() {
            shade(&painter, place, part.translate(place.min.to_vec2()));
        }
        surface.show(ui, "F8");
    });
}

pub fn draw(studio: &Studio) {
    let shot = |name, width| Shot {
        name,
        size: [width, 480.],
        scale: 1.5,
        phone: false,
    };
    let marks = || {
        vec![
            Mark::Arrow(pos2(420., 260.), pos2(300., 170.)),
            Mark::Circle(Rect::from_min_max(pos2(130., 110.), pos2(290., 165.))),
            Mark::Words(pos2(430., 250.), "Move this up".into()),
        ]
    };
    let part = Some(Rect::from_min_max(pos2(90., 80.), pos2(640., 330.)));
    studio.shot(shot("voice-show", 900.), |ctx| {
        show(ctx, &mut ShowSurface::of(part, marks()));
    });
    studio.shot(shot("voice-show-narrow", 420.), |ctx| {
        show(ctx, &mut ShowSurface::default());
    });
    let size = BAR_ROOM * vec2(4., 4.);
    let bar = Shot {
        name: "voice-bar",
        size: [size.x, size.y],
        scale: 1.5,
        phone: false,
    };
    studio.shot(bar, bars);
    let state = state();
    let microphones = [Microphone {
        id: "one".into(),
        name: "Headset microphone".into(),
    }];
    let page = || VoicePage {
        state: &state,
        microphones: &microphones,
        answers: 0,
        problem: None,
    };
    let shot = |name, height| Shot {
        name,
        size: [460., height],
        scale: 2.,
        phone: false,
    };
    for (name, height, presses) in [
        ("voice-settings", 470., &[][..]),
        ("voice-words", 860., &["Names and terms, 3 entries"][..]),
        (
            "voice-word-form",
            1_060.,
            &["Names and terms, 3 entries", "Edit word Togle"][..],
        ),
    ] {
        let mut forms = [VoiceForm::default(), VoiceForm::default()];
        studio.press(shot(name, height), presses, |ctx| {
            let form = &mut forms[usize::from(ctx.style().visuals.dark_mode)];
            card(ctx, "Voice", |ui| {
                form.show(ui, Density::Desktop, &page());
            });
        });
    }
    let mut editor = KeyEditor::default();
    studio.shot(shot("voice-keys", 190.), |ctx| {
        let row = |what: Hotkey, keys: Option<Keys>, taken| KeyRow {
            what,
            keys,
            default: what.default_keys(false),
            taken,
        };
        let rows = [
            row(Hotkey::Talk, Some(Hotkey::Talk.default_keys(false)), true),
            row(Hotkey::Show, Some(Keys::parse("Ctrl+Alt+Space")), false),
            row(Hotkey::Task, None, false),
        ];
        card(ctx, "Keys", |ui| {
            editor.show(ui, Density::Desktop, &rows);
        });
    });
}
