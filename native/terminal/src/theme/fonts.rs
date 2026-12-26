//! The faces of the product. A page names a size and a CSS weight, and gets the
//! nearest weight that ships. `assets/fonts/build.py` makes the files.
use egui::{FontData, FontDefinitions, FontFamily, FontId};
use std::sync::LazyLock;

macro_rules! faces {
    ($kind:literal, $($weight:literal),+) => {
        &[$((
            $weight,
            concat!("Togle ", $kind, " ", $weight),
            include_bytes!(concat!("../../../assets/fonts/Togle-", $kind, "-", $weight, ".ttf")),
        )),+]
    };
}

type Faces = &'static [(u16, &'static str, &'static [u8])];

const TEXT: Faces = faces!(
    "Text", 420, 440, 450, 460, 470, 480, 490, 500, 510, 520, 525, 530, 540, 550, 560, 580, 590,
    610, 620, 630, 640, 650, 670, 690, 810
);
const HEAD: Faces = faces!("Display", 610, 640, 670, 690);

/// Regular text, which is also what egui uses when a widget names no family.
const REGULAR: &str = TEXT[1].1;

type Families = Vec<(u16, FontFamily)>;

static TEXT_FAMILIES: LazyLock<Families> = LazyLock::new(|| families(TEXT));
static HEAD_FAMILIES: LazyLock<Families> = LazyLock::new(|| families(HEAD));

fn families(faces: Faces) -> Families {
    let family = |name: &str| FontFamily::Name(name.into());
    faces
        .iter()
        .map(|(w, name, _)| (*w, family(name)))
        .collect()
}

fn nearest(families: &Families, weight: u16) -> FontFamily {
    let found = families
        .iter()
        .min_by_key(|(have, _)| have.abs_diff(weight));
    found.map_or(FontFamily::Proportional, |(_, family)| family.clone())
}

/// Inter in this CSS weight.
pub fn text(size: f32, weight: u16) -> FontId {
    FontId::new(size, nearest(&TEXT_FAMILIES, weight))
}

/// Bricolage Grotesque, the face of titles.
pub fn head(size: f32, weight: u16) -> FontId {
    FontId::new(size, nearest(&HEAD_FAMILIES, weight))
}

/// How far a face reaches above and below its baseline, for one unit of size.
/// Browsers place a line of text by these two.
pub fn reach(font: &FontId) -> (f32, f32) {
    match &font.family {
        FontFamily::Monospace => (0.928, 0.236),
        family if HEAD_FAMILIES.iter().any(|(_, head)| head == family) => (0.93, 0.27),
        _ => (1984. / 2048., 494. / 2048.),
    }
}

/// The file of a face that this module names.
pub(crate) fn bytes(family: &FontFamily) -> Option<&'static [u8]> {
    let name = match family {
        FontFamily::Proportional => REGULAR,
        FontFamily::Name(name) => name,
        FontFamily::Monospace => return None,
    };
    let mut faces = TEXT.iter().chain(HEAD);
    faces.find_map(|(_, have, bytes)| (*have == name).then_some(*bytes))
}

pub(super) fn add(fonts: &mut FontDefinitions) {
    let known = fonts.families.get(&FontFamily::Proportional);
    let fallback = known.cloned().unwrap_or_default();
    for (_, name, bytes) in TEXT.iter().chain(HEAD) {
        let data = FontData::from_static(bytes);
        fonts.font_data.insert((*name).to_owned(), data.into());
        let mut names = vec![(*name).to_owned()];
        names.extend_from_slice(&fallback);
        if *name == REGULAR {
            fonts
                .families
                .insert(FontFamily::Proportional, names.clone());
        }
        fonts
            .families
            .insert(FontFamily::Name((*name).into()), names);
    }
}

/// Characters with another form next to capitals and digits, or in a column of
/// numbers. The same order as in `build.py`.
const SPECIAL: &str = "0123456789:,.;()[]{}-<>=+−×÷±~* \u{a0}–—@•";
const CASED: u32 = 0xE100;
const TABULAR: u32 = 0xE140;
const TABULAR_CASED: u32 = 0xE180;

/// The letter that someone wrote, from the form of it that is drawn.
pub(crate) fn written(drawn: char) -> char {
    let place = match drawn as u32 {
        code @ CASED..TABULAR => code - CASED,
        code @ TABULAR..TABULAR_CASED => code - TABULAR,
        code @ TABULAR_CASED..=0xE1BF => code - TABULAR_CASED,
        _ => return drawn,
    };
    SPECIAL.chars().nth(place as usize).unwrap_or(drawn)
}

/// The text as Inter draws it in a browser: signs move up beside capitals and
/// digits, and `tabular` gives all digits one width.
pub fn shaped(text: &str, tabular: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let at = |index: Option<usize>| index.and_then(|index| chars.get(index)).copied();
    let tall = |c: Option<char>| c.is_some_and(|c| c.is_uppercase() || c.is_ascii_digit());
    let low = |c: Option<char>| c.is_some_and(char::is_lowercase);
    let space = Some(' ');
    let mut shaped = String::with_capacity(text.len());
    for (index, &char) in chars.iter().enumerate() {
        let Some(place) = SPECIAL.chars().position(|special| special == char) else {
            shaped.push(char);
            continue;
        };
        let (left, right) = (at(index.checked_sub(1)), at(Some(index + 1)));
        let (left2, right2) = (at(index.checked_sub(2)), at(Some(index + 2)));
        let digit = char.is_ascii_digit() || matches!(char, ',' | '.' | ';' | ' ' | '\u{a0}');
        let cased = !digit
            && (tall(left) && !low(right) && !(right == space && low(right2))
                || tall(right) && !low(left)
                || left == space && tall(left2) && right == space && tall(right2));
        let base = match (cased, tabular) {
            (false, false) => {
                shaped.push(char);
                continue;
            }
            (true, false) => CASED,
            (false, true) => TABULAR,
            (true, true) => TABULAR_CASED,
        };
        shaped.extend(char::from_u32(base + place as u32));
    }
    shaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weight_finds_its_nearest_face() {
        let name = |font: FontId| font.family.to_string();
        assert_eq!(name(text(13., 435)), "Togle Text 440");
        assert_eq!(name(text(13., 527)), "Togle Text 525");
        assert_eq!(name(text(13., 900)), "Togle Text 810");
        assert_eq!(name(head(27., 700)), "Togle Display 690");
    }

    #[test]
    fn signs_rise_beside_digits_and_capitals_only() {
        let same = |text: &str| assert_eq!(shaped(text, false), text);
        same("30-min check-in: ready (soon)");
        same("Maya - and then");
        for (text, changed) in [
            ("9:15 AM", 1),
            ("9:30 – 9:45", 3),
            ("WEB-218", 1),
            ("(AB)", 2),
        ] {
            let shaped = shaped(text, false);
            let differs = shaped.chars().zip(text.chars()).filter(|(a, b)| a != b);
            assert_eq!(differs.count(), changed, "{text}");
        }
        assert!(shaped("12", true).chars().all(|c| c as u32 >= TABULAR));
    }
}
