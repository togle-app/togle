use super::{Shot, Studio, blocks, theme};
use blocks::GeniMark;
use eframe::egui::{self, pos2};

#[path = "agents.rs"]
mod agents;
#[path = "chat.rs"]
mod chat;
#[path = "geni.rs"]
mod geni;
#[path = "inbox.rs"]
mod inbox;
#[path = "meetings.rs"]
mod meetings;
#[path = "pages.rs"]
mod pages;
#[path = "phone.rs"]
mod phone;
#[path = "task_box.rs"]
mod task_box;
#[path = "tasks.rs"]
mod tasks;
#[path = "terminal.rs"]
mod terminal;
#[path = "thread.rs"]
mod thread;
#[path = "usage.rs"]
mod usage;
#[path = "voice.rs"]
mod voice;

pub fn draw(studio: &Studio) {
    marks(studio);
    agents::draw(studio);
    inbox::draw(studio);
    geni::draw(studio);
    tasks::draw(studio);
    task_box::draw(studio);
    pages::draw(studio);
    phone::draw(studio);
    meetings::draw(studio);
    chat::draw(studio);
    thread::draw(studio);
    usage::draw(studio);
    voice::draw(studio);
    terminal::draw(studio);
}

fn marks(studio: &Studio) {
    studio.shot(
        Shot {
            name: "geni-mark",
            size: [420., 220.],
            scale: 2.,
            phone: false,
        },
        |ctx| {
            let colors = theme::palette(&ctx.style().visuals);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(colors.surface))
                .show(ctx, |ui| {
                    for (row, mark) in [
                        GeniMark::Online { turning: true },
                        GeniMark::Paused,
                        GeniMark::Offline,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let mut x = 40.;
                        for size in [18., 21., 28., 32., 42., 64.] {
                            mark.paint(ui, pos2(x, 40. + row as f32 * 70.), size);
                            x += size + 34.;
                        }
                    }
                });
        },
    );
}
