//! What the sample workspace of the design holds.
use eframe::egui::Color32;
use togle_native_terminal::theme::Palette;

pub fn tone(who: &str) -> Color32 {
    let rgb: u32 = match who {
        "MC" => 0x97e1ce,
        "LS" => 0xffbd8c,
        "SR" => 0xd2b3ff,
        "AL" => 0xf7bbca,
        "JE" => 0x8dcefa,
        "MP" => 0xe7cf91,
        _ => 0xa8b5fd,
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub fn account(p: &Palette, personal: bool) -> Color32 {
    if personal { p.peach } else { p.accent }
}
