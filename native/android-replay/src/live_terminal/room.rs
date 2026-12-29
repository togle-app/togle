//! How many columns and rows this phone shows, for the host. The program gets
//! that size in turn with the other devices and draws a picture for it.
use std::time::{Duration, Instant};

/// Fingers pinch for a while. Only a size that stays is worth a new picture.
pub(super) const STAYS: Duration = Duration::from_millis(500);

pub(super) type Size = (u16, u16);

#[derive(Default)]
pub(super) struct Room {
    told: Option<Size>,
    next: Option<(Size, Instant)>,
}

impl Room {
    /// The view has this size in this frame. Returns the one that the host
    /// should hear of now.
    ///
    /// The keyboard and a note cover some rows, and give them back later. As
    /// long as the columns stay, the picture keeps its most rows. Nobody waits
    /// for another one when they start to type.
    pub fn fits(&mut self, (columns, rows): Size, now: Instant) -> Option<Size> {
        let size = match self.told {
            Some((before, most)) if before == columns => (columns, rows.max(most)),
            _ => (columns, rows),
        };
        if self.told == Some(size) {
            self.next = None;
            return None;
        }
        let since = match self.next {
            Some((next, since)) if next == size => since,
            _ => now,
        };
        self.next = Some((size, since));
        if self.told.is_some() && now.saturating_duration_since(since) < STAYS {
            return None;
        }
        self.next = None;
        self.told = Some(size);
        self.told
    }

    /// A size waits to find out whether it stays.
    pub fn waits(&self) -> bool {
        self.next.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_hears_the_first_size_at_once_and_another_one_when_it_stays() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut room = Room::default();
        assert_eq!(room.fits((46, 28), start), Some((46, 28)));
        assert_eq!(room.fits((46, 28), start), None);
        assert!(!room.waits());
        // Two fingers go over other sizes, and back to the first one.
        assert_eq!(room.fits((40, 24), start + ms(100)), None);
        assert!(room.waits());
        assert_eq!(room.fits((46, 28), start + ms(200)), None);
        assert!(!room.waits());
        assert_eq!(room.fits((40, 24), start + ms(300)), None);
        assert_eq!(room.fits((38, 22), start + ms(700)), None);
        assert_eq!(room.fits((38, 22), start + ms(1_199)), None);
        assert_eq!(room.fits((38, 22), start + ms(1_200)), Some((38, 22)));
        assert_eq!(room.fits((38, 22), start + ms(9_000)), None);
    }

    #[test]
    fn the_keyboard_never_asks_for_another_picture() {
        let start = Instant::now();
        let later = |seconds| start + Duration::from_secs(seconds);
        let mut room = Room::default();
        assert_eq!(room.fits((46, 28), start), Some((46, 28)));
        for at in 1..5 {
            assert_eq!(room.fits((46, 12), later(at)), None, "it is open");
            assert!(!room.waits());
        }
        assert_eq!(room.fits((46, 28), later(5)), None);
        // Without the header there are more rows.
        assert_eq!(room.fits((46, 34), later(6)), None);
        assert_eq!(room.fits((46, 34), later(7)), Some((46, 34)));
        assert_eq!(room.fits((46, 28), later(8)), None);
        // On its side the phone has other columns, and fewer rows.
        assert_eq!(room.fits((100, 11), later(9)), None);
        assert_eq!(room.fits((100, 11), later(10)), Some((100, 11)));
    }
}
