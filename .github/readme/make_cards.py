#!/usr/bin/env python3
"""The public README's cards in the look of Duotone's new Pokédex pages: `make_cards.py` writes cards/card-*.png.

Everything is drawn on a small grid and scaled up by a whole number, like a DS screen. The page is
public, so nothing here comes from the game: the frames are drawn below, the lettering is Jersey 10
(SIL Open Font License, font/OFL.txt).
"""

from __future__ import annotations

from pathlib import Path

from PIL import Image
from PIL import ImageDraw
from PIL import ImageFont

HERE = Path(__file__).resolve().parent
FONT = str(HERE / "font" / "Jersey10-Regular.ttf")
DOT = 18.5  # the size at which one dot of Jersey 10 is one dot here (capitals 10 high)

BLUE, PINK = (110, 168, 255), (255, 122, 168)
WHITE, GREY = (251, 251, 251), (113, 113, 113)
DARK = (24, 24, 24)
DEEP_BLUE, DEEP_PINK = (38, 78, 168), (178, 46, 104)  # the graph paper's two ends
BLACK, ROW, ROW_LINE = (16, 16, 20), (26, 27, 33), (62, 64, 76)
SHADE = (112, 112, 120)
PAPER, PAPER_DOT, PAPER_INK, PAPER_SHADE = (236, 236, 240), (222, 222, 228), (56, 56, 66), (196, 196, 206)
HEAD = 45  # the title bar's height
GREEN = (127, 217, 154)
# Each rarity's colour and shape, as the menus have them (Playwright's: dot, triangle, square, pentagon, hexagon):
# the width of every line of dots, top to bottom.
RARITY = [
    ("PLAIN", (176, 174, 200), [6] * 2 + [10] * 6 + [6] * 2),
    ("TRAINED", (64, 192, 96), [1, 1, 3, 3, 5, 5, 7, 7, 9, 9, 11, 11, 13, 13, 15]),
    ("GIFTED", (88, 168, 255), [13] * 13),
    ("CHAMPION", (255, 120, 144), [1, 3, 5, 7, 9, 11, 13, 15, 15, 13, 13, 13, 11, 11, 11]),
    ("LEGENDARY", (240, 160, 32), [3, 7, 11] + [15] * 9 + [11, 7, 3]),
]


def mix(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


class Card:
    """One window: the blue-to-pink rim, graph paper from blue to pink, and a black title tab with a slanted end."""

    def __init__(self, w: int, h: int, scale: int, title: str = ""):
        self.w, self.h, self.scale = w, h, scale
        self.im = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        self.d = ImageDraw.Draw(self.im)
        self.d.fontmode = "1"
        self.d.rectangle((2, 2, w - 3, h - 3), fill=(0, 0, 0))
        for x in range(w):
            self.d.point(((x, 0), (x, 1), (x, h - 2), (x, h - 1)), fill=self.duo(x))
            if x < 2 or x > w - 3:
                self.d.line((x, 0, x, h - 1), fill=self.duo(x))
        for x in range(3, w - 3):
            for y in range(3, h - 3):
                self.im.putpixel((x, y), self.paper(x, y))
        for x, y in ((0, 0), (1, 0), (0, 1)):
            for cx in (x, w - 1 - x):
                for cy in (y, h - 1 - y):
                    self.im.putpixel((cx, cy), (0, 0, 0, 0))
        if title:
            self.tab(title)

    def duo(self, x: int):
        return mix(BLUE, PINK, x / (self.w - 1))

    def paper(self, x: int, y: int):
        """The field: squares of six dots, darker towards the bottom."""
        colour = mix(DEEP_BLUE, DEEP_PINK, x / (self.w - 1))
        dim = 0.12 + 0.28 * y / self.h
        if (x - 3) % 6 == 0 or (y - 3) % 6 == 0:
            dim += 0.2
        return mix(colour, (0, 0, 0), dim)

    def tab(self, title: str):
        x = 13
        end = x + self.width(title, 2) + 22  # where the tab's slanted end starts, at the bottom
        for y in range(3, HEAD):
            slant = min(self.w - 4, end + (HEAD - y) // 2)
            self.d.line((3, y, slant, y), fill=BLACK if y % 2 else ROW)
            for k in (1, 2):
                if slant + k < self.w - 3:
                    self.d.point((slant + k, y), fill=self.duo(slant))
        for px in range(3, end + 3):
            self.d.line((px, HEAD, px, HEAD + 1), fill=self.duo(px))
        for i in range(3):  # (the Pokédex tabs' little stripes, beside the slant)
            for y in range(8, 18):
                sx = end + (HEAD - y) // 2 + 10 + 6 * i
                if sx + 2 < self.w - 6:
                    self.d.line((sx, y, sx + 2, y), fill=mix(self.duo(sx), WHITE, 0.25))
        self.text(x, 25, title, WHITE, SHADE, 2)

    def font(self, times: int):
        return ImageFont.truetype(FONT, DOT * times)

    def width(self, s: str, times: int = 1) -> int:
        return round(self.font(times).getlength(s))

    def text(self, x: int, mid: int, s: str, ink, shade, times: int = 1):
        """`s` from x, its capitals centred on the line `mid`, with the DS's one-dot shade."""
        f, dot = self.font(times), times
        top, bottom = f.getbbox("H")[1], f.getbbox("H")[3]
        y = mid - (top + bottom) // 2
        for dx, dy in ((dot, 0), (0, dot), (dot, dot)):
            self.d.text((x + dx, y + dy), s, fill=shade, font=f)
        self.d.text((x, y), s, fill=ink, font=f)

    def row(self, x: int, y: int, w: int, h: int, accent=None):
        """A list row: black, its left end pointed with a bright line along it, its right end slanted."""
        for j in range(h):
            left = x + abs(2 * j - h + 1) // 3 + 2
            right = x + w - 1 - j // 4
            line = j in (0, h - 1)
            self.d.line((left, y + j, right, y + j), fill=ROW_LINE if line else ROW if j % 2 else BLACK)
            self.d.point((right, y + j), fill=ROW_LINE)
            self.d.line((left - 2, y + j, left - 1, y + j), fill=accent or self.duo(x))
        self.d.line(
            (x + 4, y + h, x + w - 1 - h // 4, y + h), fill=mix(self.duo(x + w // 2), (0, 0, 0), 0.72)
        )

    def ring(self, x: int, y: int, colour):
        """The list's round mark: a small ball."""
        self.d.rectangle((x + 1, y, x + 5, y + 6), fill=colour)
        self.d.rectangle((x, y + 1, x + 6, y + 5), fill=colour)
        self.d.rectangle((x + 1, y + 1, x + 5, y + 5), fill=BLACK)
        self.d.rectangle((x + 2, y + 2, x + 4, y + 4), fill=mix(colour, WHITE, 0.3))

    def sheet(self, x: int, y: int, w: int, h: int, colour):
        """A paper box with a black tab on its top left corner, striped in `colour`."""
        self.d.rectangle((x + 1, y + 1, x + w, y + h), fill=(20, 20, 26))
        self.d.rectangle((x - 1, y - 1, x + w - 1, y + h - 1), fill=(20, 20, 26))
        self.d.rectangle((x, y, x + w - 2, y + h - 2), fill=PAPER)
        for px in range(x + 2, x + w - 3, 3):
            for py in range(y + 2, y + h - 3, 3):
                self.d.point((px, py), fill=PAPER_DOT)
        for j in range(5):
            self.d.line((x - 1, y - 5 + j, x + 36 + j, y - 5 + j), fill=(20, 20, 26))
        for j in range(3):
            for k in range(4):
                self.d.line((x + 12 + 6 * k - j, y - 4 + j, x + 14 + 6 * k - j, y - 4 + j), fill=colour)

    def shape(self, cx: int, cy: int, widths: list[int], colour):
        """A rarity's shape round (cx, cy), with the lettering's shade behind it."""
        for shift, ink in ((2, mix(colour, (0, 0, 0), 0.65)), (0, colour)):
            for j, w in enumerate(widths):
                x, y = cx - w // 2 + shift, cy - len(widths) // 2 + j + shift
                self.d.line((x, y, x + w - 1, y), fill=ink)

    def save(self, name: str):
        big = self.im.resize((self.w * self.scale, self.h * self.scale), Image.NEAREST)
        big.save(HERE / "cards" / f"card-{name}.png", optimize=True)


FEATURES = {
    "battles": ("BATTLES", ["Every trainer battle is a VGC double", "Every Gym has a style. Trainers drop clues",
                            "Pick 4 against Gym Leaders", "Smarter foes and real damage ranges",
                            "Mega Evolution in its own 3D scene"]),
    "pokemon": ("POKÉMON", ["Wild Pokémon roll a rarity, up to Legendary", "Up to 8 affixes: your Pokémon are the gear",
                            "Items that add, remove or reroll an affix", "Gen 1 to 6, Fairy type, max IVs",
                            "Your Pokémon follows you. Dress it up"]),
    "progress": ("PROGRESS", ["A level cap per badge, extra EXP banked", "Training items from the start",
                              "Every trainer gives an item", "Shaking grass from the first route",
                              "Mega Stones from wild Pokémon"]),
    "world": ("WORLD", ["The whole road to the Champion", "Two dungeons before Cheren",
                        "They open again with every badge", "A nurse in each one heals your team",
                        "Sunlight, shadows and clouds"]),
    "coop": ("CO-OP", ["Two players, two saves, one world", "Fight together, or against each other",
                       "Room code online, or the same Wi-Fi", "Phone and PC play together"]),
    "qol": ("QUALITY OF LIFE", ["Every menu redrawn", "Touch, controller or keyboard", "Instant text, fast forward",
                                "Presets: skip the intro, turn the extras off"]),
    "coming": ("COMING SOON", ["Custom 3D battlegrounds", "iPhone and iPad through AltStore"]),
}  # fmt: skip


def feature(name: str):
    title, lines = FEATURES[name]
    c = Card(340, 58 + 29 * len(lines), 4, title)
    for i, line in enumerate(lines):
        y = 53 + 29 * i
        c.row(9, y, 322, 25)
        c.ring(18, y + 9, BLUE)
        c.text(31, y + 12, line, WHITE, SHADE)
    c.save(name)


def affixes():
    c = Card(700, 250, 4)
    parts = [("A name with two affixes reads like ", WHITE), ("Touched by Dialga ", PINK), ("Riolu ", WHITE), ("the Swift", BLUE)]  # fmt: skip
    total = sum(c.width(s) for s, _ in parts)
    x = (c.w - total) // 2
    c.row(x - 20, 9, total + 42, 25)
    for s, ink in parts:
        c.text(x, 21, s, ink, mix(ink, (0, 0, 0), 0.65))
        x += c.width(s)
    sides = [
        ("EVERYDAY", BLUE, [("the Swift", "Its Speed is higher."), ("Kissed by Zekrom", "Its attacks may paralyze the target."),
                            ("the Medic", "Its partner heals a little each turn.")]),
        ("RARE", PINK, [("Touched by Dialga", "When it comes out, foes' Speed falls."), ("Dreamt by Darkrai", "Its attacks may make the target drowsy."),
                        ("the Trickster", "Its first status moves go first.")]),
    ]  # fmt: skip
    for k, (head, colour, rows) in enumerate(sides):
        x0 = 12 + 344 * k
        c.text(x0 + 2, 48, head, WHITE, mix(colour, (0, 0, 0), 0.65))
        for i, (name, what) in enumerate(rows):
            y = 67 + 60 * i
            c.sheet(x0, y, 332, 48, colour)
            c.text(x0 + 12, y + 14, name, PAPER_INK, PAPER_SHADE)
            c.text(x0 + 12, y + 33, what, (104, 104, 116), (212, 212, 220))
    c.save("affixes")


def how_it_works():
    c = Card(700, 82, 4)
    steps = [("1", "YOUR BLACK 2", "A dump of your own cartridge", BLUE), ("2", "THE DUOTONE CLIENT", "Checks it and builds the game", PINK),
             ("3", "PLAY", "On your phone or computer", GREEN)]  # fmt: skip
    for i, (n, head, what, colour) in enumerate(steps):
        x = 12 + 231 * i
        c.sheet(x, 18, 214, 50, colour)
        c.text(x + 10, 33, n, mix(colour, (0, 0, 0), 0.25), PAPER_SHADE)
        c.text(x + 23, 33, head, PAPER_INK, PAPER_SHADE)
        c.text(x + 10, 53, what, (104, 104, 116), (212, 212, 220))
        if i < 2:
            for k in range(5):
                c.d.line((x + 219 + k, 38 + k, x + 219 + k, 46 - k), fill=WHITE)
    c.save("how-it-works")


def rarities():
    c = Card(340, 134, 4, "RARITIES")
    for i, (name, colour, widths) in enumerate(RARITY):
        x, y = (9 + 108 * i, 54) if i < 3 else (9 + 162 * (i - 3), 91)
        c.row(x, y, 106 if i < 3 else 160, 32, colour)
        c.shape(x + 23, y + 15, widths, colour)
        c.text(x + 42, y + 15, name, WHITE, SHADE)
    c.save("rarities")


if __name__ == "__main__":
    for key in FEATURES:
        feature(key)
    affixes()
    how_it_works()
    rarities()
