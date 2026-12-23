//! Status rings, chat progress and programmatic scrolling share one motion
//! preference. Restore each theme's own timings when the preference changes.
use egui::{Context, Id, Theme, style::ScrollAnimation};

const THEMES: [Theme; 2] = [Theme::Light, Theme::Dark];
type Timings = [(f32, ScrollAnimation); 2];

pub fn set_reduced_motion(ctx: &Context, reduced: bool) {
    let key = Id::new("normal-motion-timings");
    let saved = ctx.data(|d| d.get_temp::<Timings>(key));
    if reduced == saved.is_some() {
        return;
    }
    if let Some(previous) = saved {
        for (theme, (animation, scroll)) in THEMES.into_iter().zip(previous) {
            ctx.style_mut_of(theme, |style| {
                style.animation_time = animation;
                style.scroll_animation = scroll;
            });
        }
        ctx.data_mut(|d| d.remove::<Timings>(key));
    } else {
        let previous = THEMES.map(|theme| {
            let style = ctx.style_of(theme);
            (style.animation_time, style.scroll_animation)
        });
        ctx.data_mut(|d| d.insert_temp(key, previous));
        for theme in THEMES {
            ctx.style_mut_of(theme, |style| {
                style.animation_time = 0.;
                style.scroll_animation = ScrollAnimation::none();
            });
        }
    }
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_follows_each_theme_and_handles_duplicate_notifications() {
        let ctx = Context::default();
        ctx.style_mut_of(Theme::Light, |style| {
            style.animation_time = 0.2;
            style.scroll_animation = ScrollAnimation::duration(0.6);
        });
        let before = THEMES.map(|t| ctx.style_of(t));
        for reduced in [false, true, true, false, false, true, false] {
            set_reduced_motion(&ctx, reduced);
            for (theme, normal) in THEMES.into_iter().zip(&before) {
                let current = ctx.style_of(theme);
                if reduced {
                    assert_eq!(current.animation_time, 0.);
                    assert_eq!(current.scroll_animation, ScrollAnimation::none());
                } else {
                    assert_eq!(current.animation_time, normal.animation_time);
                    assert_eq!(current.scroll_animation, normal.scroll_animation);
                }
                assert_eq!(normal.visuals.dark_mode, current.visuals.dark_mode);
            }
        }
    }
}
