use super::*;
use togle_session::models::ModelOption;

fn ready() -> ModelView {
    ModelView {
        at: "shown".into(),
        selected: None,
        automatic: "Default".into(),
        rows: (0..10)
            .map(|i| ModelOption {
                id: format!("model-{i}"),
                label: "L".repeat(240),
            })
            .collect(),
        loading: false,
        problem: None,
    }
}

#[test]
fn only_an_explicit_choice_writes_and_it_is_never_replayed() {
    let mut panel = Models::default();
    assert!(!panel.open());
    panel.configure(true);
    assert!(panel.open());
    assert_eq!(panel.take_request(), Some(Request::List { refresh: false }));
    assert!(panel.take_request().is_none());
    panel.receive(ready());
    panel.choose(Some("model-2".into()));
    assert!(panel.writing());
    assert_eq!(
        panel.take_request(),
        Some(Request::Choose {
            at: "shown".into(),
            id: Some("model-2".into())
        })
    );
    panel.interrupt();
    panel.receive(ready());
    assert!(!panel.writing() && !panel.shown() && panel.take_request().is_none());
    assert!(panel.open());
    panel.take_request();
    panel.receive(ready());
    panel.choose(None);
    assert!(!panel.shown() && panel.take_request().is_none());
}

#[test]
fn loading_and_revocation_cannot_commit_old_selections() {
    let mut panel = Models::default();
    panel.configure(true);
    panel.open();
    panel.take_request();
    panel.receive(ModelView {
        loading: true,
        ..ready()
    });
    assert!(panel.take_request().is_none());
    panel.poll = Some(Instant::now());
    assert_eq!(panel.take_request(), Some(Request::List { refresh: false }));
    panel.receive(ready());
    panel.choose(Some("model-5".into()));
    panel.configure(false);
    assert!(panel.take_request().is_none());
    assert!(!panel.open());
    assert!(panel.view.is_none());
}

#[test]
fn model_picker_fits_both_densities_and_long_model_names() {
    let ctx = egui::Context::default();
    crate::theme::register_fonts(&ctx);
    for (density, width) in [(Density::Desktop, 300.), (Density::Touch, 280.)] {
        let mut panel = Models::default();
        panel.configure(true);
        panel.open();
        panel.take_request();
        panel.receive(ready());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 360.));
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let available = ui.max_rect();
                    panel.show(ui, density, "this computer");
                    assert!(
                        available.expand(1.).contains_rect(ui.min_rect()),
                        "{density:?} {available:?} {:?}",
                        ui.min_rect()
                    );
                });
            });
        }
    }
}
