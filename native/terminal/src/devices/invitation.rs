use eframe::egui;
use qrcodegen::{QrCode, QrCodeEcc};

const QUIET_ZONE: usize = 4;

struct Modules {
    side: usize,
    gray: Vec<u8>,
}

impl Modules {
    fn encode(invitation: &str) -> Option<Self> {
        let qr = QrCode::encode_text(invitation, QrCodeEcc::Medium).ok()?;
        let side = qr.size() as usize + QUIET_ZONE * 2;
        let mut gray = vec![255; side * side];
        for y in 0..qr.size() {
            for x in 0..qr.size() {
                if qr.get_module(x, y) {
                    gray[(y as usize + QUIET_ZONE) * side + x as usize + QUIET_ZONE] = 0;
                }
            }
        }
        Some(Self { side, gray })
    }
}

/// Only keep a texture for the active invitation. Neither the texture name
/// nor the accessibility tree contains the secret.
#[derive(Default)]
pub(super) struct InvitationQr(Option<(egui::Id, egui::TextureHandle)>);

impl InvitationQr {
    pub fn show(&mut self, ui: &mut egui::Ui, invitation: &str) {
        let key = egui::Id::new(invitation);
        if self.0.as_ref().is_none_or(|(id, _)| key != *id) {
            self.0 = Modules::encode(invitation).map(|modules| {
                let image = egui::ColorImage::from_gray([modules.side; 2], &modules.gray);
                let texture = ui.ctx().load_texture(
                    "device-invitation",
                    image,
                    egui::TextureOptions::NEAREST,
                );
                (key, texture)
            });
        }
        let Some((_, texture)) = &self.0 else {
            ui.label("Copy the invitation and paste it on your other device.");
            return;
        };
        // Use a whole number of physical pixels per module at fractional display scaling.
        let ppp = ui.ctx().pixels_per_point();
        let modules = texture.size()[0] as f32;
        let scale = (ui.available_width().min(300.0) * ppp / modules).floor();
        if scale < 1.0 {
            ui.label("Widen the window to show the QR code or copy the invitation.");
            return;
        }
        let size = egui::Vec2::splat(scale * modules / ppp);
        ui.label("Scan this QR code in Togle on your phone or copy the invitation.");
        ui.add(egui::Image::new((texture.id(), size)).alt_text("Pairing QR code"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_modules_decode_as_the_complete_invitation_at_one_and_two_x() {
        let code = format!(
            "togle-pair:v2:{}.{}:{}",
            "Zx-9".repeat(84),
            "b".repeat(86),
            "A".repeat(64)
        );
        let qr = Modules::encode(&code).unwrap();
        for scale in [3, 6] {
            let side = qr.side * scale;
            let mut image = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| {
                qr.gray[(y / scale) * qr.side + x / scale]
            });
            let grids = image.detect_grids();
            assert_eq!(grids.len(), 1);
            assert_eq!(grids[0].decode().unwrap().1, code);
        }
    }
}
