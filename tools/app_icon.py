"""The emulator app's icon: the Duotone emblem (art/logo/app_icon.png, drawn by tools/emblem.py;
the user's choice, 2026-11-30), scaled down smoothly and given rounded corners. Without that
picture it falls back to the game's own icon (the ROM banner's 32x32 picture, sharp pixels).

Made at build time (the icons themselves are never committed):
  python tools/app_icon.py png <size> <out.png>            one PNG
  python tools/app_icon.py android <res dir>               mipmap-*/ic_launcher.png
  python tools/app_icon.py icns <out.icns>                  macOS app icon (iconutil)
  python tools/app_icon.py ico <out.ico>                    Windows app icon (PNG entries 16-256)
The fallback's ROM is build/Duotone.nds (its banner is the base ROM's), and only with --dev first
(a developer's build): a player's package must never carry the game's icon (docs/RELEASE.md).
"""

from __future__ import annotations

import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ROM = ROOT / "build" / "Duotone.nds"
ART = ROOT / "art" / "logo" / "app_icon.png"
RADIUS = 0.22  # corner radius, as a share of the side (like a phone launcher icon)
ANDROID_SIZES = {"mdpi": 48, "hdpi": 72, "xhdpi": 96, "xxhdpi": 144, "xxxhdpi": 192}


def banner_icon(rom: Path = ROM) -> list[list[tuple[int, int, int, int]]]:
    """32x32 RGBA rows: banner +0x20 = 4x4 tiles of 8x8 4bpp pixels, +0x220 = 16 BGR555 colours
    (colour 0 transparent)."""
    with open(rom, "rb") as f:
        f.seek(0x68)
        off = struct.unpack("<I", f.read(4))[0]
        f.seek(off)
        b = f.read(0x240)
    bmp, pal = b[0x20:0x220], struct.unpack_from("<16H", b, 0x220)
    rows = [[(0, 0, 0, 0)] * 32 for _ in range(32)]
    for t in range(16):
        ty, tx = divmod(t, 4)
        for y in range(8):
            for x in range(8):
                v = bmp[t * 32 + y * 4 + x // 2]
                c = (v >> 4) if x & 1 else v & 15
                if c:
                    p = pal[c]
                    rows[ty * 8 + y][tx * 8 + x] = (
                        (p & 31) * 255 // 31,
                        ((p >> 5) & 31) * 255 // 31,
                        ((p >> 10) & 31) * 255 // 31,
                        255,
                    )
    return rows


def background(icon) -> tuple[int, int, int]:
    """The colour behind see-through pixels: the icon's most common edge colour, else white."""
    counts: dict[tuple, int] = {}
    for i in range(32):
        for px in (icon[0][i], icon[31][i], icon[i][0], icon[i][31]):
            if px[3]:
                counts[px[:3]] = counts.get(px[:3], 0) + 1
    return max(counts, key=counts.get) if counts else (255, 255, 255)


def coverage(x: int, y: int, size: int, r: float) -> float:
    """How much of pixel (x, y) is inside the rounded square (4x4 samples near the corners)."""

    def inside(px: float, py: float) -> bool:
        cx = min(max(px, r), size - r)
        cy = min(max(py, r), size - r)
        return (px - cx) ** 2 + (py - cy) ** 2 <= r * r

    if r <= x < size - r - 1 or r <= y < size - r - 1:
        return 1.0
    n = sum(inside(x + (i + 0.5) / 4, y + (j + 0.5) / 4) for i in range(4) for j in range(4))
    return n / 16


def read_png(path: Path) -> tuple[int, int, list[bytes]]:
    """An 8-bit RGB / RGBA PNG (not interlaced) -> (width, height, RGBA rows)."""
    b = path.read_bytes()
    pos, idat, w = 8, b"", 0
    while pos < len(b):
        n, kind = struct.unpack(">I4s", b[pos : pos + 8])
        data = b[pos + 8 : pos + 8 + n]
        if kind == b"IHDR":
            w, h, depth, ctype, _, _, inter = struct.unpack(">IIBBBBB", data)
            if depth != 8 or ctype not in (2, 6) or inter:
                raise ValueError(f"{path}: only 8-bit RGB / RGBA, not interlaced")
            bpp = 4 if ctype == 6 else 3
        elif kind == b"IDAT":
            idat += data
        pos += 12 + n
    raw, rows, prev = zlib.decompress(idat), [], bytearray(w * bpp)
    stride = w * bpp
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            c = prev[i - bpp] if i >= bpp else 0
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + prev[i]) & 255
            elif f == 3:
                line[i] = (line[i] + (a + prev[i]) // 2) & 255
            elif f == 4:
                pa, pb, pc = abs(prev[i] - c), abs(a - c), abs(a + prev[i] - 2 * c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else prev[i] if pb <= pc else c)) & 255
        prev = line
        rows.append(
            bytes(line)
            if bpp == 4
            else b"".join(bytes(line[i : i + 3]) + b"\xff" for i in range(0, stride, 3))
        )
    return w, h, rows


def render_art(size: int, art=None) -> bytes:
    """RGBA pixels of the emblem picture at `size`: each pixel the average of the picture's pixels
    under it, then the rounded corners."""
    w, h, rows = art or read_png(ART)
    r = size * RADIUS
    out = bytearray(size * size * 4)
    for y in range(size):
        y0, y1 = y * h // size, max(y * h // size + 1, (y + 1) * h // size)
        for x in range(size):
            a = coverage(x, y, size, r)
            if a <= 0:
                continue
            x0, x1 = x * w // size, max(x * w // size + 1, (x + 1) * w // size)
            acc, n = [0, 0, 0], 0
            for yy in range(y0, y1):
                row = rows[yy]
                for xx in range(x0, x1):
                    acc[0] += row[xx * 4]
                    acc[1] += row[xx * 4 + 1]
                    acc[2] += row[xx * 4 + 2]
                    n += 1
            i = (y * size + x) * 4
            out[i : i + 4] = bytes((acc[0] // n, acc[1] // n, acc[2] // n, int(round(255 * a))))
    return bytes(out)


def render(size: int, icon=None) -> bytes:
    """RGBA pixels of the icon at `size` (whole-pixel scale where it fits, centred)."""
    icon = icon or banner_icon()
    bg = background(icon)
    r = size * RADIUS
    out = bytearray(size * size * 4)
    for y in range(size):
        sy = min(31, y * 32 // size)
        for x in range(size):
            a = coverage(x, y, size, r)
            if a <= 0:
                continue
            px = icon[sy][min(31, x * 32 // size)]
            rgb = px[:3] if px[3] else bg
            i = (y * size + x) * 4
            out[i : i + 4] = bytes((*rgb, int(round(255 * a))))
    return bytes(out)


def write_png(path: Path, size: int, rgba: bytes) -> None:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\x00" + rgba[y * size * 4 : (y + 1) * size * 4] for y in range(size))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def png_bytes(size: int, rgba: bytes) -> bytes:
    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "i.png"
        write_png(f, size, rgba)
        return f.read_bytes()


ICO_SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)


def write_ico(path: Path, draw) -> None:
    """A Windows .ico: ICONDIR + one ICONDIRENTRY per size, each image a PNG (Windows Vista and
    later read PNG entries; windres copies them into the exe's RT_ICON resources as they are)."""
    images = [png_bytes(s, draw(s)) for s in ICO_SIZES]
    head = struct.pack("<HHH", 0, 1, len(images))
    off = 6 + 16 * len(images)
    entries = b""
    for s, data in zip(ICO_SIZES, images):
        entries += struct.pack("<BBBBHHII", s & 0xFF, s & 0xFF, 0, 0, 1, 32, len(data), off)  # 256 = 0
        off += len(data)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(head + entries + b"".join(images))


def main(argv: list[str]) -> int:
    dev = "--dev" in argv
    argv = [a for a in argv if a != "--dev"]
    if len(argv) < 2 or argv[0] not in ("png", "android", "icns", "ico"):
        print(__doc__, file=sys.stderr)
        return 2
    if ART.exists():
        art = read_png(ART)
        draw = lambda s: render_art(s, art)  # noqa: E731
    elif ROM.exists() and dev:
        icon = banner_icon()
        draw = lambda s: render(s, icon)  # noqa: E731
    else:
        print(
            f"error: {ART} not found"
            + ("" if dev else " (the ROM's icon only with --dev: never in a player's build)"),
            file=sys.stderr,
        )
        return 1
    if argv[0] == "png":
        size = int(argv[1])
        write_png(Path(argv[2]), size, draw(size))
    elif argv[0] == "android":
        res = Path(argv[1])
        for dpi, size in ANDROID_SIZES.items():
            write_png(res / f"mipmap-{dpi}" / "ic_launcher.png", size, draw(size))
    elif argv[0] == "ico":
        write_ico(Path(argv[1]), draw)
    else:
        with tempfile.TemporaryDirectory() as tmp:
            iconset = Path(tmp) / "app.iconset"
            for s in (16, 32, 128, 256, 512):
                write_png(iconset / f"icon_{s}x{s}.png", s, draw(s))
                write_png(iconset / f"icon_{s}x{s}@2x.png", s * 2, draw(s * 2))
            subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", argv[1]], check=True)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
