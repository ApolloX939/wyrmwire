"""Generate the Wyrmwire font: client/godot/assets/fonts/wyrmwire.ttf.

Every glyph is drawn with strokes on a 4 wide by 6 tall grid, stroke width 1.1,
square joins and flat ends (the style comes from the Space Construct project's
font). This script holds a glyph for every printable ASCII character and turns
them into a TrueType font. The logos in assets/branding draw their text with the
same paths.

Needs fontTools:   pip install fonttools
Run from the repo root:   python tools/make_font.py
Tests:   python -m pytest tools

Glyph coordinates: x runs 0 to the glyph's width (to the right), y runs from 0 at the
top of a capital to 6 on the baseline (down, as in the SVG). Lowercase letters have
their top at y = 2 (x-height 4), tall ones (b d f h k l t) rise to y = 0, and
descenders (g j p q y) drop to y = 8. A path is written like an SVG path using
only M, L, H, V and Z.
"""
import re
import sys
from pathlib import Path

try:
    from fontTools.fontBuilder import FontBuilder
    from fontTools.pens.ttGlyphPen import TTGlyphPen
except ImportError:
    sys.exit("This needs fontTools: pip install fonttools")

OUT = Path(__file__).resolve().parent.parent / "client" / "godot" / "assets" / "fonts" / "wyrmwire.ttf"

UNIT = 100.0            # font units per grid unit (the em is 1000)
STROKE = 1.1            # stroke width in grid units
BEARING = 0.7           # space from the stroke's outer edge to the glyph's edge
SPACE_ADVANCE = 450

# --- The glyphs ------------------------------------------------------------

GLYPHS = {
    # Capitals.
    "A": "M0 6V0H4V6M0 3H4",
    "B": "M0 0V6H3L4 5V4L3 3H0M3 3L4 2V1L3 0H0",
    "C": "M4 0H0V6H4",
    "D": "M0 0V6H3L4 5V1L3 0H0",
    "E": "M4 0H0V6H4M0 3H3",
    "F": "M4 0H0V6M0 3H3",
    "G": "M4 0H0V6H4V3H2",
    "H": "M0 0V6M4 0V6M0 3H4",
    "I": "M0 0H4M2 0V6M0 6H4",
    "J": "M4 0V6H0V4",
    "K": "M0 0V6M4 0L0 3.2L4 6",
    "L": "M0 0V6H4",
    "M": "M0 6V0L2 3.2L4 0V6",
    "N": "M0 6V0H4V6",
    "O": "M0 0H4V6H0Z",
    "P": "M0 6V0H4V3H0",
    "Q": "M0 0H4V6H0ZM2 4L4 6.4",
    "R": "M0 6V0H4V3H0M2 3L4 6",
    "S": "M4 0H0V3H4V6H0",
    "T": "M0 0H4M2 0V6",
    "U": "M0 0V6H4V0",
    "V": "M0 0L2 6L4 0",
    "W": "M0 0V6H4V0M2 2V6",
    "X": "M0 0L4 6M4 0L0 6",
    "Y": "M0 0L2 3L4 0M2 3V6",
    "Z": "M0 0H4L0 6H4",
    # Lowercase.
    "a": "M0 2H4V6H0V4H4",
    "b": "M0 0V6H4V2H0",
    "c": "M4 2H0V6H4",
    "d": "M4 0V6H0V2H4",
    "e": "M0 4H4V2H0V6H4",
    "f": "M4 0H2V6M0 2H4",
    "g": "M4 6V2H0V6H4V8H0",
    "h": "M0 0V6M0 2H4V6",
    "i": "M0 2V6M0 0V0.6",
    "j": "M2 2V8H0M2 0V0.6",
    "k": "M0 0V6M4 2L0 4.2L4 6",
    "l": "M0 0V6",
    "m": "M0 6V2H6V6M3 2V6",
    "n": "M0 6V2H4V6",
    "o": "M0 2H4V6H0Z",
    "p": "M0 8V2H4V6H0",
    "q": "M4 8V2H0V6H4",
    "r": "M0 6V2H4",
    "s": "M4 2H0V4H4V6H0",
    "t": "M2 0V6H4M0 2H4",
    "u": "M0 2V6H4V2",
    "v": "M0 2L2 6L4 2",
    "w": "M0 2V6H6V2M3 4V6",
    "x": "M0 2L4 6M4 2L0 6",
    "y": "M0 2V6H4V2M4 6V8H0",
    "z": "M0 2H4L0 6H4",
    # Digits (0 has a slash and 5 chamfered corners, so they differ from O and S).
    "0": "M0 0H4V6H0ZM1.2 4.6L2.8 1.4",
    "1": "M0.5 1.2L2 0V6M0 6H4",
    "2": "M0 0H4V3H0V6H4",
    "3": "M0 0H4V6H0M1 3H4",
    "4": "M0 0V3H4M4 0V6",
    "5": "M4 0H0V3H3L4 4V5L3 6H0",
    "6": "M4 0H0V6H4V3H0",
    "7": "M0 0H4L1.5 6",
    "8": "M0 0H4V6H0ZM0 3H4",
    "9": "M0 6H4V0H0V3H4",
    # Punctuation and symbols.
    "!": "M0 0V4M0 5.4V6",
    '"': "M0 0V2M2 0V2",
    "#": "M1 0V6M3 0V6M0 2H4M0 4H4",
    "$": "M4 1H0V3H4V5H0M2 0V6",
    "%": "M0 0H1.4V1.4H0ZM2.6 4.6H4V6H2.6ZM4 0L0 6",
    "&": "M4 6L0 2V0H3V2L0 4V6H3L4 4.8",
    "'": "M0 0V2",
    "(": "M2 0L0 2V4L2 6",
    ")": "M0 0L2 2V4L0 6",
    "*": "M0 2L4 4M4 2L0 4M2 1V5",
    "+": "M0 3H4M2 1V5",
    ",": "M1 5V7L0 8",
    "-": "M0 3H4",
    ".": "M0 5.4V6",
    "/": "M4 0L0 6",
    ":": "M0 2.4V3M0 5.4V6",
    ";": "M1 2.4V3M1 5V7L0 8",
    "<": "M4 0L0 3L4 6",
    "=": "M0 2H4M0 4H4",
    ">": "M0 0L4 3L0 6",
    "?": "M0 0H4V3H2V4M2 5.4V6",
    "@": "M4 6H0V0H4V4H2V2H4",
    "[": "M2 0H0V6H2",
    "\\": "M0 0L4 6",
    "]": "M0 0H2V6H0",
    "^": "M0 2L2 0L4 2",
    "_": "M0 8H4",
    "`": "M0 0L1.6 1.6",
    "{": "M2 0H1V2L0 3L1 4V6H2",
    "|": "M0 0V8",
    "}": "M0 0H1V2L2 3L1 4V6H0",
    "~": "M0 4L1.2 2.5L2.8 3.5L4 2",
}


# --- Strokes to outlines ---------------------------------------------------

def parse(path):
    """Subpaths of an M/L/H/V/Z path: a list of (points, closed)."""
    subpaths, points, closed = [], [], False
    x = y = 0.0
    for cmd, args in re.findall(r"([MLHVZ])([^MLHVZ]*)", path):
        nums = [float(n) for n in args.replace(",", " ").split()]
        if cmd == "M":
            if points:
                subpaths.append((points, closed))
            x, y = nums[0], nums[1]
            points, closed = [(x, y)], False
        elif cmd == "L":
            x, y = nums[0], nums[1]
            points.append((x, y))
        elif cmd == "H":
            x = nums[0]
            points.append((x, y))
        elif cmd == "V":
            y = nums[0]
            points.append((x, y))
        elif cmd == "Z":
            closed = True
    if points:
        subpaths.append((points, closed))
    return subpaths


def glyph_width(path):
    return max(p[0] for pts, _ in parse(path) for p in pts)


def to_font(x, y):
    """Grid coordinates to font units (y flipped; baseline strokes sit on 0)."""
    left = BEARING + STROKE / 2
    return (round((x + left) * UNIT), round((6.0 - y) * UNIT + STROKE / 2 * UNIT))


def contours(path):
    """One rectangle per stroke segment. A segment is lengthened by half the stroke at a
    joint so the outer corner fills in square; free ends stay flat, as in the SVG."""
    half = STROKE / 2
    out = []
    for points, closed in parse(path):
        pts = points[:-1] if closed and len(points) > 1 and points[0] == points[-1] else points
        count = len(pts) if closed else len(pts) - 1
        for i in range(count):
            a, b = pts[i], pts[(i + 1) % len(pts)]
            dx, dy = b[0] - a[0], b[1] - a[1]
            length = (dx * dx + dy * dy) ** 0.5
            if length < 1e-6:
                continue
            ux, uy = dx / length, dy / length
            joined_start = closed or i > 0
            joined_end = closed or i < count - 1
            a2 = (a[0] - ux * half * joined_start, a[1] - uy * half * joined_start)
            b2 = (b[0] + ux * half * joined_end, b[1] + uy * half * joined_end)
            nx, ny = -uy * half, ux * half
            rect = [(a2[0] + nx, a2[1] + ny), (b2[0] + nx, b2[1] + ny), (b2[0] - nx, b2[1] - ny), (a2[0] - nx, a2[1] - ny)]
            rect = [to_font(*p) for p in rect]
            if _area(rect) > 0:    # TrueType outlines run clockwise
                rect.reverse()
            out.append(rect)
    return out


def _area(poly):
    return sum(poly[i][0] * poly[(i + 1) % len(poly)][1] - poly[(i + 1) % len(poly)][0] * poly[i][1] for i in range(len(poly))) / 2


def draw(rects):
    pen = TTGlyphPen(None)
    for rect in rects:
        pen.moveTo(rect[0])
        for p in rect[1:]:
            pen.lineTo(p)
        pen.closePath()
    return pen.glyph()


def build(out=OUT):
    order = [".notdef"]
    glyphs = {}
    advances = {}
    cmap = {}
    # The missing-glyph box: a hollow rectangle.
    glyphs[".notdef"] = draw(contours("M0 0H4V6H0Z"))
    advances[".notdef"] = round((4 + 2 * (BEARING + STROKE / 2)) * UNIT)
    # Space.
    order.append("space")
    glyphs["space"] = draw([])
    advances["space"] = SPACE_ADVANCE
    cmap[0x20] = "space"
    for char, path in GLYPHS.items():
        name = "uni%04X" % ord(char)
        order.append(name)
        glyphs[name] = draw(contours(path))
        advances[name] = round((glyph_width(path) + 2 * BEARING + STROKE) * UNIT)
        cmap[ord(char)] = name

    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({n: (advances[n], 0) for n in order})
    # Fix each glyph's left side bearing to match its outline.
    for n in order:
        g = fb.font["glyf"][n]
        g.recalcBounds(fb.font["glyf"])
        fb.font["hmtx"].metrics[n] = (advances[n], getattr(g, "xMin", 0) if g.numberOfContours else 0)
    fb.setupHorizontalHeader(ascent=850, descent=-250)
    fb.setupNameTable({"familyName": "Wyrmwire", "styleName": "Regular"})
    fb.setupOS2(sTypoAscender=850, sTypoDescender=-250, sTypoLineGap=0, usWinAscent=900, usWinDescent=300,
                sxHeight=455, sCapHeight=710, usWeightClass=600, fsType=0)
    fb.setupPost(isFixedPitch=0)
    out = Path(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    fb.save(str(out))
    print(f"Wrote {out} ({len(GLYPHS)} glyphs + space)")


if __name__ == "__main__":
    build()
