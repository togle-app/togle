use super::*;
use egui::{
    Event, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportCommand, ViewportId, pos2, vec2,
};
use togle_native_terminal::ui::GeniMark;

#[test]
fn native_controls_share_one_header_and_keep_their_space_at_any_zoom() {
    let viewport = crate::desktop_macos::workspace_viewport(egui::ViewportBuilder::default());
    assert_eq!(viewport.fullsize_content_view, Some(true));
    assert_eq!(viewport.title_shown, Some(false));
    assert_eq!(viewport.titlebar_shown, Some(false));
    assert_eq!(viewport.titlebar_buttons_shown, Some(true));
    assert_ne!(viewport.decorations, Some(false));

    let ctx = Context::default();
    for zoom in [0.75, 1., 1.5] {
        ctx.set_zoom_factor(zoom);
        let _ = ctx.run(RawInput::default(), |ctx| {
            let (inset, height) = mac_header(ctx);
            assert_eq!(inset * zoom, 74.);
            assert!(height * zoom >= 40.);
            assert!(controls(ctx, false).is_none());
        });
    }
}

fn frame(
    ctx: &Context,
    fullscreen: bool,
    events: Vec<Event>,
) -> (Vec<ViewportCommand>, Vec<FrameAction>) {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(850., 720.))),
        events,
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .fullscreen = Some(fullscreen);
    let bar = Bar {
        name: "Togle Dev".into(),
        tools: true,
        geni: false,
        mark: GeniMark::Offline,
        news: 0,
        call: None,
        microphone: None,
        controls: None,
    };
    let mut actions = Vec::new();
    let output = ctx.run(input, |ctx| {
        assert_eq!(mac_header(ctx).0 == 0., fullscreen);
        actions.extend(titlebar(ctx, &bar, None));
        assert_eq!(ctx.available_rect().top(), 40.);
    });
    (
        output.viewport_output[&ViewportId::ROOT].commands.clone(),
        actions,
    )
}

#[test]
fn only_free_header_space_drags_the_window_and_the_tools_still_work() {
    let ctx = Context::default();
    theme::apply_desktop_style(&ctx);
    for (x, fullscreen, moves, action) in [
        (40., false, false, None),
        (310., false, true, None),
        (310., true, false, None),
        (630., false, false, Some(FrameAction::Jump)),
        (790., false, false, Some(FrameAction::Geni)),
    ] {
        let pos = pos2(x, 20.);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let run = |events| frame(&ctx, fullscreen, events);
        run(vec![Event::PointerMoved(pos)]);
        run(vec![button(true)]);
        let (_, actions) = run(vec![button(false)]);
        assert_eq!(actions, action.into_iter().collect::<Vec<_>>());
        run(vec![button(true)]);
        let (commands, _) = run(vec![Event::PointerMoved(pos + vec2(24., 0.))]);
        assert_eq!(
            commands.contains(&ViewportCommand::StartDrag),
            moves,
            "x={x}"
        );
        run(vec![button(false)]);
    }
}
