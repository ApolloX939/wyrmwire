"""Generate the Wyrmwire logos: assets/branding/logo-dark-bg.svg and logo-light-bg.svg.

Each logo is the icon (copied from assets/branding/icon.svg, which stays the one
source for it) beside "Wyrmwire" and the tagline, drawn as stroke paths with the
glyphs of the Wyrmwire font (tools/make_font.py). The text is paths, not <text>,
so it looks the same everywhere without the font installed.

Run from the repo root:   python tools/make_logos.py
"""
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_font  # noqa: E402

BRANDING = Path(__file__).resolve().parent.parent / "assets" / "branding"

WIDTH, HEIGHT = 560, 144
TEXT_X = 152
TITLE = (("Wyrm", "title"), ("wire", "accent"))
TITLE_SCALE, TITLE_BASELINE = 7.0, 80.0
TAGLINE = "Old magic. New machines. A living world."
TAGLINE_SCALE, TAGLINE_BASELINE = 1.8, 116.0

THEMES = {
    "logo-dark-bg.svg": {"title": "#f2f5f4", "accent": "#35c9a0", "tagline": "#aab8bf"},
    "logo-light-bg.svg": {"title": "#14212b", "accent": "#0f7a5c", "tagline": "#4a5963"},
}


def advance(ch):
    """A character's advance in grid units."""
    if ch == " ":
        return make_font.SPACE_ADVANCE / make_font.UNIT
    return make_font.glyph_width(make_font.GLYPHS[ch]) + 2 * make_font.BEARING + make_font.STROKE


def text_paths(text, x, baseline, scale, color):
    """SVG paths drawing text with its left edge at x and its baseline at the given y.
    Returns the paths and the x where the text ends."""
    left = make_font.BEARING + make_font.STROKE / 2
    top = baseline - 6 * scale
    paths = []
    for ch in text:
        if ch != " ":
            gx = round(x + left * scale, 3)
            paths.append(
                f'<path d="{make_font.GLYPHS[ch]}" transform="translate({gx:g} {top:g}) scale({scale:g})" '
                f'fill="none" stroke="{color}" stroke-width="{make_font.STROKE}" '
                f'stroke-linejoin="miter" stroke-linecap="butt"/>'
            )
        x += advance(ch) * scale
    return paths, x


def icon_body():
    """The icon's drawing, without its <svg> and <title> wrapper."""
    svg = (BRANDING / "icon.svg").read_text(encoding="utf-8")
    body = re.search(r"</title>(.*)</svg>", svg, re.S).group(1)
    return [line.strip() for line in body.strip().splitlines()]


def logo(colors):
    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}">',
        f"  <title>Wyrmwire: {TAGLINE}</title>",
        '  <g transform="translate(16 16) scale(1.1667)">',
        *("    " + line for line in icon_body()),
        "  </g>",
        '  <g aria-label="Wyrmwire">',
    ]
    x = TEXT_X
    for part, role in TITLE:
        paths, x = text_paths(part, x, TITLE_BASELINE, TITLE_SCALE, colors[role])
        lines += ["    " + p for p in paths]
    lines += ["  </g>", f'  <g aria-label="{TAGLINE}">']
    paths, _ = text_paths(TAGLINE, TEXT_X, TAGLINE_BASELINE, TAGLINE_SCALE, colors["tagline"])
    lines += ["    " + p for p in paths]
    lines += ["  </g>", "</svg>", ""]
    return "\n".join(lines)


def main():
    for name, colors in THEMES.items():
        out = BRANDING / name
        out.write_text(logo(colors), encoding="utf-8", newline="\n")
        print(f"Wrote {out}")


if __name__ == "__main__":
    main()
