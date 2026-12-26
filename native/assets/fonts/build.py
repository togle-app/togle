"""Builds the text faces from the variable fonts of the web packages.

The interface uses in-between weights, and egui reads neither variable fonts
nor GPOS and GSUB. Each weight becomes a face of its own with a plain kerning
table. The forms that Inter picks next to capitals and digits, and its digits of
one width, get private code points. `src/theme/fonts.rs` puts them in place.

Run it from the repository root after `npm ci`:
    pip install fonttools brotli uharfbuzz
    python native/assets/fonts/build.py
"""
import io
from pathlib import Path

import uharfbuzz as hb
from fontTools import subset
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0
from fontTools.varLib import instancer

HERE = Path(__file__).parent
WEB = HERE.parents[2] / "node_modules" / "@fontsource-variable"
TEXT = [
    420, 440, 450, 460, 470, 480, 490, 500, 510, 520, 525, 530, 540, 550, 560, 580, 590, 610, 620, 630,
    640, 650, 670, 690, 810,
]
HEAD = [610, 640, 670, 690]
# The same order as in src/theme/fonts.rs.
SPECIAL = "0123456789:,.;()[]{}-<>=+−×÷±~* \u00a0–—@•"
CASED, TABULAR, TABULAR_CASED = 0xE100, 0xE140, 0xE180


def face(source, weight, name, special):
    font = TTFont(source, recalcTimestamp=False)
    font.flavor = None
    font = instancer.instantiateVariableFont(font, {"wght": weight})
    names = font.getGlyphOrder()
    known = set(names)
    chars = font.getBestCmap()
    if special:
        for offset, char in enumerate(SPECIAL):
            glyph = chars[ord(char)]
            for base, tail in (
                (CASED, ".case"),
                (TABULAR, ".tf"),
                (TABULAR_CASED, ".case.tf"),
            ):
                plain = glyph + ".tf" if tail == ".case.tf" else glyph
                form = glyph + tail
                form = form if form in known else plain if plain in known else glyph
                for table in font["cmap"].tables:
                    if table.isUnicode():
                        table.cmap[base + offset] = form
    options = subset.Options(
        layout_features=[], name_IDs=[1, 2, 3, 4, 6, 13, 14], notdef_outline=True,
        glyph_names=False, hinting=False, drop_tables=["GSUB", "GPOS", "GDEF", "STAT", "gasp"],
    )
    cut = subset.Subsetter(options)
    cut.populate(unicodes=[code for code in font.getBestCmap() if code >= 32])
    kerning = pairs(font)
    cut.subset(font)
    kept = set(font.getGlyphOrder())
    table = KernTable_format_0(apple=False)
    table.coverage, table.version = 1, 0
    table.kernTable = {
        pair: value for pair, value in kerning.items() if kept.issuperset(pair)
    }
    font["kern"] = newTable("kern")
    font["kern"].version, font["kern"].kernTables = 0, [table]
    for record in font["name"].names:
        if record.nameID in (1, 3, 4, 6):
            record.string = name
    target = HERE / f"{name}.ttf"
    font.save(target)
    print(target.name, target.stat().st_size, "bytes", len(table.kernTable), "pairs")


def pairs(font):
    """What two letters move together, for every pair that text can have."""
    data = io.BytesIO()
    font.save(data)
    shaper = hb.Font(hb.Face(data.getvalue()))
    names, chars, widths = font.getGlyphOrder(), font.getBestCmap(), font["hmtx"]
    codes = [c for c in chars if c >= 32 and c not in (0x200B, 0xFEFF) and not 0x300 <= c < 0x370]
    found = {}
    for left in codes:
        for right in codes:
            buffer = hb.Buffer()
            buffer.add_codepoints([left, right])
            buffer.guess_segment_properties()
            hb.shape(shaper, buffer, {"calt": False, "liga": False, "ccmp": False})
            if len(buffer.glyph_infos) != 2:
                continue
            first = names[buffer.glyph_infos[0].codepoint]
            moved = buffer.glyph_positions[0].x_advance - widths[first][0]
            if moved:
                found[first, names[buffer.glyph_infos[1].codepoint]] = moved
    return found


if __name__ == "__main__":
    for weight in TEXT:
        face(WEB / "inter/files/inter-latin-wght-normal.woff2", weight, f"Togle-Text-{weight}", True)
    for weight in HEAD:
        source = WEB / "bricolage-grotesque/files/bricolage-grotesque-latin-wght-normal.woff2"
        face(source, weight, f"Togle-Display-{weight}", False)
