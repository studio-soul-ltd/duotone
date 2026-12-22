#!/usr/bin/env python3
"""Makes dsmodel's test models (our own art, drawn here in code; no game data).

    python3 make_fixtures.py        (writes the files next to this script)

- pillar.bbmodel  Blockbench: a base, a shaft, a cap turned 45° inside a group, and a mesh
                  pyramid on top; one embedded 16 x 16 stone texture.
- crate.gltf      glTF with an embedded buffer and PNG (a 32 x 32 crate with a see-through
                  window), a node turned 30° and moved; crate.glb = the same as a GLB.
- lamp.obj        OBJ + lamp.mtl + lamp.png: an eight-sided post (quads) with an octagon top
                  (a fan) and a lamp box with a plain coloured material.
Only the standard library: the output is the same every run.
"""

from __future__ import annotations

import base64
import json
import math
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def png(w: int, h: int, px) -> bytes:
    """RGBA8 PNG from px(x, y) -> (r, g, b, a)."""
    raw = b"".join(b"\0" + b"".join(bytes(px(x, y)) for x in range(w)) for y in range(h))

    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def stone(x: int, y: int):
    # Bricks 8 x 4 with mortar lines, offset every other row, three greys.
    row = y // 4
    bx = (x + (4 if row % 2 else 0)) % 8
    if y % 4 == 3 or bx == 7:
        return (70, 66, 60, 255)
    shade = [(150, 146, 138), (128, 124, 118), (168, 162, 150)][
        (row * 3 + (x + (4 if row % 2 else 0)) // 8) % 3
    ]
    return (*shade, 255)


def crate(x: int, y: int):
    # Planks with a frame and a see-through window in the middle.
    if 12 <= x < 20 and 12 <= y < 20:
        return (0, 0, 0, 0)
    if x < 3 or y < 3 or x > 28 or y > 28 or abs(x - y) < 2:
        return (96, 60, 30, 255)
    return (176, 122, 64, 255) if (y // 6) % 2 else (160, 108, 54, 255)


def lamp_tex(x: int, y: int):
    # Dark green paint with a lighter stripe.
    return (60, 110, 70, 255) if (x // 4) % 2 else (40, 80, 52, 255)


def bbmodel() -> None:
    tex = "data:image/png;base64," + base64.b64encode(png(16, 16, stone)).decode()
    full = {"uv": [0, 0, 16, 16], "texture": 0}

    def cube(name, uuid, f, t, origin=(0, 0, 0), rotation=None, uv=None):
        e = {
            "name": name,
            "type": "cube",
            "uuid": uuid,
            "from": list(f),
            "to": list(t),
            "origin": list(origin),
            "faces": {k: dict(uv or full) for k in ("north", "east", "south", "west", "up", "down")},
        }
        if rotation:
            e["rotation"] = list(rotation)
        return e

    doc = {
        "meta": {"format_version": "4.10", "model_format": "free", "box_uv": False},
        "name": "pillar",
        "resolution": {"width": 16, "height": 16},
        "elements": [
            cube("base", "e1", (-8, 0, -8), (8, 4, 8), uv={"uv": [0, 0, 16, 4], "texture": 0}),
            cube("shaft", "e2", (-5, 4, -5), (5, 30, 5), uv={"uv": [3, 0, 13, 16], "texture": 0}),
            cube("cap", "e3", (-6, 30, -6), (6, 34, 6), origin=(0, 32, 0), rotation=(0, 45, 0)),
            {
                "name": "point",
                "type": "mesh",
                "uuid": "e4",
                "origin": [0, 34, 0],
                "vertices": {
                    "a": [-4, 0, -4],
                    "b": [4, 0, -4],
                    "c": [4, 0, 4],
                    "d": [-4, 0, 4],
                    "t": [0, 6, 0],
                },
                "faces": {
                    "f1": {
                        "vertices": ["a", "d", "t"],
                        "uv": {"a": [0, 16], "d": [16, 16], "t": [8, 0]},
                        "texture": 0,
                    },
                    "f2": {
                        "vertices": ["d", "c", "t"],
                        "uv": {"d": [0, 16], "c": [16, 16], "t": [8, 0]},
                        "texture": 0,
                    },
                    "f3": {
                        "vertices": ["c", "b", "t"],
                        "uv": {"c": [0, 16], "b": [16, 16], "t": [8, 0]},
                        "texture": 0,
                    },
                    "f4": {
                        "vertices": ["b", "a", "t"],
                        "uv": {"b": [0, 16], "a": [16, 16], "t": [8, 0]},
                        "texture": 0,
                    },
                    "bottom": {
                        "vertices": ["a", "b", "c", "d"],
                        "uv": {"a": [0, 0], "b": [16, 0], "c": [16, 16], "d": [0, 16]},
                        "texture": 0,
                    },
                },
            },
        ],
        "outliner": [
            "e1",
            "e2",
            {
                "name": "top",
                "uuid": "g1",
                "origin": [0, 30, 0],
                "rotation": [0, 0, 0],
                "children": ["e3", "e4"],
            },
        ],
        "textures": [
            {
                "name": "stone.png",
                "uuid": "t1",
                "width": 16,
                "height": 16,
                "uv_width": 16,
                "uv_height": 16,
                "source": tex,
            }
        ],
    }
    (HERE / "pillar.bbmodel").write_text(json.dumps(doc, indent=1) + "\n")


def cube_mesh(half: float):
    """24 corners (4 per face, own normals / UVs) and 36 indices, counter-clockwise outside."""
    pos, nrm, uv, idx = [], [], [], []
    faces = [
        ((1, 0, 0), (0, 0, -1)),
        ((-1, 0, 0), (0, 0, 1)),
        ((0, 1, 0), (1, 0, 0)),
        ((0, -1, 0), (1, 0, 0)),
        ((0, 0, 1), (1, 0, 0)),
        ((0, 0, -1), (-1, 0, 0)),
    ]
    for n, r in faces:
        # up = n x r
        u = (n[1] * r[2] - n[2] * r[1], n[2] * r[0] - n[0] * r[2], n[0] * r[1] - n[1] * r[0])
        base = len(pos)
        for (a, b), t in zip(((-1, 1), (-1, -1), (1, -1), (1, 1)), ((0, 0), (0, 1), (1, 1), (1, 0))):
            pos.append(tuple(half * (n[k] + a * r[k] + b * u[k]) for k in range(3)))
            nrm.append(n)
            uv.append(t)
        idx += [base, base + 1, base + 2, base, base + 2, base + 3]
    return pos, nrm, uv, idx


def gltf() -> None:
    pos, nrm, uv, idx = cube_mesh(0.5)
    blob = b"".join(struct.pack("<3f", *p) for p in pos)
    blob += b"".join(struct.pack("<3f", *n) for n in nrm)
    blob += b"".join(struct.pack("<2f", *t) for t in uv)
    blob += b"".join(struct.pack("<H", i) for i in idx)
    n = len(pos)
    views = [
        {"buffer": 0, "byteOffset": 0, "byteLength": 12 * n},
        {"buffer": 0, "byteOffset": 12 * n, "byteLength": 12 * n},
        {"buffer": 0, "byteOffset": 24 * n, "byteLength": 8 * n},
        {"buffer": 0, "byteOffset": 32 * n, "byteLength": 2 * len(idx)},
    ]
    accessors = [
        {
            "bufferView": 0,
            "componentType": 5126,
            "count": n,
            "type": "VEC3",
            "min": [-0.5, -0.5, -0.5],
            "max": [0.5, 0.5, 0.5],
        },
        {"bufferView": 1, "componentType": 5126, "count": n, "type": "VEC3"},
        {"bufferView": 2, "componentType": 5126, "count": n, "type": "VEC2"},
        {"bufferView": 3, "componentType": 5123, "count": len(idx), "type": "SCALAR"},
    ]
    q = (0.0, math.sin(math.radians(15)), 0.0, math.cos(math.radians(15)))  # 30° round y
    doc = {
        "asset": {"version": "2.0", "generator": "dsmodel make_fixtures.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "crate", "mesh": 0, "translation": [0, 0.5, 0], "rotation": list(q)}],
        "meshes": [
            {
                "primitives": [
                    {"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3, "material": 0}
                ]
            }
        ],
        "materials": [
            {
                "name": "crate",
                "doubleSided": True,
                "alphaMode": "MASK",
                "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}},
            }
        ],
        "textures": [{"source": 0, "sampler": 0}],
        "samplers": [{"wrapS": 10497, "wrapT": 10497}],
        "accessors": accessors,
        "bufferViews": views,
    }
    img = png(32, 32, crate)
    text = dict(doc)
    text["images"] = [{"name": "crate", "uri": "data:image/png;base64," + base64.b64encode(img).decode()}]
    text["buffers"] = [
        {
            "byteLength": len(blob),
            "uri": "data:application/octet-stream;base64," + base64.b64encode(blob).decode(),
        }
    ]
    (HERE / "crate.gltf").write_text(json.dumps(text, indent=1) + "\n")

    # GLB: the PNG goes into the binary chunk too, after the geometry (4-byte aligned).
    pad = (-len(blob)) % 4
    bin_ = blob + b"\0" * pad + img
    bin_ += b"\0" * ((-len(bin_)) % 4)
    glb = dict(doc)
    glb["bufferViews"] = views + [{"buffer": 0, "byteOffset": len(blob) + pad, "byteLength": len(img)}]
    glb["images"] = [{"name": "crate", "bufferView": 4, "mimeType": "image/png"}]
    glb["buffers"] = [{"byteLength": len(bin_)}]
    js = json.dumps(glb, separators=(",", ":")).encode()
    js += b" " * ((-len(js)) % 4)
    body = struct.pack("<I4s", len(js), b"JSON") + js + struct.pack("<I4s", len(bin_), b"BIN\0") + bin_
    (HERE / "crate.glb").write_bytes(b"glTF" + struct.pack("<II", 2, 12 + len(body)) + body)


def obj() -> None:
    lines = ["# dsmodel test lamp post (our own)", "mtllib lamp.mtl", "o post"]
    sides, r, h = 8, 0.08, 1.6
    for k in range(sides):
        a = 2 * math.pi * k / sides
        lines.append(f"v {r * math.cos(a):.5f} 0 {r * math.sin(a):.5f}")
    for k in range(sides):
        a = 2 * math.pi * k / sides
        lines.append(f"v {r * math.cos(a):.5f} {h} {r * math.sin(a):.5f}")
    for k in range(sides + 1):
        lines.append(f"vt {k / sides:.5f} 0")
        lines.append(f"vt {k / sides:.5f} 1")
    lines.append("usemtl paint")
    for k in range(sides):
        k2 = (k + 1) % sides
        # Counter-clockwise from outside: bottom k, top k, top k2, bottom k2 (angle grows to +z,
        # so outside-facing order runs bottom k -> top k -> top k2 -> bottom k2 reversed).
        b1, b2, t1, t2 = k + 1, k2 + 1, k + 1 + sides, k2 + 1 + sides
        u1, u2 = 2 * k + 1, 2 * (k + 1) + 1
        lines.append(f"f {b1}/{u1} {t1}/{u1 + 1} {t2}/{u2 + 1} {b2}/{u2}")
    # Top: an octagon (a fan), facing up.
    lines.append("f " + " ".join(f"{sides + k + 1}/1" for k in reversed(range(sides))))
    # The lamp: a box 0.3 wide above the post, plain yellow.
    lines.append("o lamp")
    base = 2 * sides
    s, y0, y1 = 0.15, h, h + 0.25
    corners = [
        (-s, y0, -s),
        (s, y0, -s),
        (s, y0, s),
        (-s, y0, s),
        (-s, y1, -s),
        (s, y1, -s),
        (s, y1, s),
        (-s, y1, s),
    ]
    for c in corners:
        lines.append("v {:.5f} {:.5f} {:.5f}".format(*c))
    lines.append("usemtl glass")
    quads = [(1, 2, 3, 4), (8, 7, 6, 5), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 8, 4), (4, 8, 5, 1)]
    for qd in quads:
        lines.append("f " + " ".join(str(base + i) for i in qd))
    (HERE / "lamp.obj").write_text("\n".join(lines) + "\n")
    (HERE / "lamp.mtl").write_text(
        "newmtl paint\nKd 1 1 1\nmap_Kd lamp.png\n\nnewmtl glass\nKd 1.0 0.9 0.4\n"
    )
    (HERE / "lamp.png").write_bytes(png(16, 8, lamp_tex))


if __name__ == "__main__":
    bbmodel()
    gltf()
    obj()
    print("wrote", ", ".join(sorted(p.name for p in HERE.iterdir() if p.suffix != ".py")))
