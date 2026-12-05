# cspell:ignore ABCDEFGHIJKLMNOPRSTUVWXYZ gjpqy
"""Tests for tools/make_font.py, the generator of the Wyrmwire font.

Run from the repo root:   python -m pytest tools
"""
import sys
from pathlib import Path

import pytest
from fontTools.ttLib import TTFont

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_font  # noqa: E402


@pytest.fixture(scope="module")
def font(tmp_path_factory):
    out = tmp_path_factory.mktemp("font") / "wyrmwire.ttf"
    make_font.build(out)
    return TTFont(str(out))


def test_it_is_named_wyrmwire(font):
    assert font["name"].getDebugName(1) == "Wyrmwire"


def test_it_covers_every_printable_ascii_character(font):
    cmap = font.getBestCmap()
    missing = [chr(c) for c in range(0x20, 0x7F) if c not in cmap]
    assert missing == []


def test_every_glyph_but_space_has_an_outline(font):
    cmap = font.getBestCmap()
    glyf = font["glyf"]
    empty = [chr(c) for c in range(0x21, 0x7F) if glyf[cmap[c]].numberOfContours == 0]
    assert empty == []


def test_letters_have_different_widths(font):
    cmap = font.getBestCmap()
    hmtx = font["hmtx"]

    def advance(ch):
        return hmtx[cmap[ord(ch)]][0]

    assert advance("i") < advance("m")
    assert advance("i") < advance("O")


def test_capitals_fit_between_the_baseline_and_the_ascender(font):
    cmap = font.getBestCmap()
    glyf = font["glyf"]
    ascent = font["hhea"].ascent
    # Square joins on diagonal corners (B, D, 5) poke out a little, as overshoot
    # does in any font; allow up to half a stroke.
    overshoot = make_font.STROKE / 2 * make_font.UNIT
    for ch in "ABCDEFGHIJKLMNOPRSTUVWXYZ":
        g = glyf[cmap[ord(ch)]]
        g.recalcBounds(glyf)
        assert g.yMin >= -overshoot, ch
        assert g.yMax <= ascent + overshoot, ch


def test_descenders_drop_below_the_baseline(font):
    cmap = font.getBestCmap()
    glyf = font["glyf"]
    descent = font["hhea"].descent
    for ch in "gjpqy":
        g = glyf[cmap[ord(ch)]]
        g.recalcBounds(glyf)
        assert descent <= g.yMin < 0, ch
