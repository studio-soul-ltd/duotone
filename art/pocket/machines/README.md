# Island machines from Blockbench

Our own models for the Pocket Dimension island's machines and nodes, made in Blockbench and
drawn by the island in place of the game's stand-in models (docs/POCKET_DIMENSION.md, decision
D4b; the code: "Built: the machines' own models"). Start from `sawmill_template.bbmodel`, or
from one of the finished models here (`sawmill.bbmodel`, `stonecutter.bbmodel`,
`ore_vein.bbmodel`, `clay_pit.bbmodel`, `kiln.bbmodel`): open it in Blockbench (File → Open Model), then
**File → Save As** under the machine's own name.

## The rules the island reads by

- **Format:** a Generic Model (the template is one), saved as a **`.bbmodel`**: the island reads
  the project itself. Save with Blockbench 5 or later (`meta.format_version` "5.0"): the island
  reads a model's angles and moves as Blockbench 5 shows them, and turns those of an older file
  the way Blockbench does when it opens one (`processCompatibility` in its
  `js/formats/bbmodel.js`). A glTF export (**File → Export → Export glTF Model**, `.gltf` or `.glb`)
  is read too, if a model comes from another program.
- **Scale:** one island tile is **16 units**, one Blockbench block. A 2 × 2 machine is 32 × 32
  units across.
- **Footprint and origin:** the model stands on `y = 0`, centred on the origin, inside its
  footprint. The Sawmill and Stonecutter are 2 × 2 (−16 to 16 on x and z); a node is 1 × 1
  (−8 to 8). The flat `footprint_guide_delete_me` cube shows the 2 × 2 area: delete it before
  saving.
- **Front:** the side facing **+z** (south) faces the camera; the camera looks from the
  south-east, so the +x side shows too. A machine's worker stands behind it (north), so keep the
  back low enough for its head to show.
- **Height:** keep it low: about 1 to 1.5 blocks (16–24 units). Taller hides the Pokémon behind
  it. The exception is the **ore stone** (`ore_vein`): it must be seen over the forest before it
  is found, so it stands about 4 blocks (64 units) high.
- **Bones:** keep one top group called `root`. Put each part that moves in a group of its own
  (`saw` in the sawmill, `hammer` in the stonecutter), its pivot where it turns. Groups turn,
  move and scale; skins and morphs aren't read. Groups that no animation moves are drawn as one
  still model, so only the moving parts cost anything each frame.
- **Textures: one per material, named for what it is** (`wood`, `stone`, `metal`, `brick`,
  `clay`, `water`, `red`, …), 16 × 16 (or up to 64 × 64), as PNGs inside the project
  (Blockbench keeps them inside when they aren't saved to a file). The name is how the kit gives
  the part a picture from the game (below), so one picture is one kind of surface; paint it
  plainly, as what the model shows without a ROM. Nearest-neighbour pixels (Blockbench's
  default) match the island's look. Map each face's UV to as many pixels as the face is units
  long (up to the whole picture), so the game's pictures keep their size on the island.
- **Size:** a few hundred faces at most: the island runs on phones.
- **Keys:** numbers only (a Molang expression is read as 0); linear, smooth (Catmull-Rom) and
  step keys are read (Bézier ones as straight lines), by Blockbench's own rules: a stretch is
  smooth when either key at its ends is smooth, and a key with two values ("Separate data
  points") jumps from the first to the second.

## The animations (names exactly as here)

| Name | When it plays | Loop |
|---|---|---|
| `idle` | nothing to do (no inputs, or nobody needed) | yes |
| `working` | a batch is running | yes |
| `full` | its output box is full: it waits to be emptied | yes |

A node uses the same three (`working` while a Pokémon works it). A missing animation falls back
to `idle`; with none, the model stands still. Set each to **Loop**; its last keyframe should
match its first. Each machine on the island starts its loop at its own moment, so two of a kind
never move as one.

**Showing and hiding a part:** a part that only shows in one state (the full box's stack, the
dust while working) is a group of its own, scaled to **0** by a step key at 0 s in the states
where it is hidden. A part an animation doesn't touch stays as modelled.

**The full flag:** every machine and node raises the same red flag on a dark post when its box
is full (hidden by scale 0 in `idle` and `working`, its cloth waving in `full`), so a player
learns one sign for "come and empty me". Keep it on new machines, where the camera sees it.

While a machine isn't animated (a node seen from afar, not found yet), the island shows it as
`idle`'s first moment.

## Where the files go, and naming them in the kit

`art/pocket/machines/<key>.bbmodel` (or `.gltf` / `.glb`), where `<key>` is the machine's key:
`sawmill`, `stonecutter`, `ore_vein`, `clay_pit`, `kiln`. Every file here is built into Map Studio and
the app (`mapstudio/crates/flyview/build.rs`), except one whose name ends in `_template`. The
kit (`src/pocket/island_kit.json`, `machines`) names it:

```json
"sawmill": { "from": "model", "file": "sawmill.bbmodel" }
```

with optional `"scale"` (grows it), `"turn"` (degrees counter-clockwise from above),
`"tint"` (a texture's name → a colour it is multiplied by: one model in several colours) and
`"pictures"` (below). A new machine needs only its model file and its kit line.

## The game's pictures on our models

Our shapes wear the game's own surfaces (its wood, stone, metal, soil), so they look at home on
the island. A kit line's `"pictures"` gives each of the model's textures, by name, a picture
from the player's base ROM:

```json
"sawmill": { "from": "model", "file": "sawmill.bbmodel", "pictures": {
  "wood":      { "zone": 445, "map": 618, "material": "cart" },
  "wood_dark": { "zone": 445, "map": 618, "material": "cart", "tint": [150, 112, 84] } } }
```

- `zone`: whose texture set the picture is in (as the kit's stand-ins name it); `map`: a map (a/0/0/8 file) of
  that set that uses it; `material`: the material's name on that map (the picture is the one
  that material draws with). The same reference the kit's game stand-ins use, read when the kit
  is read from the ROM (`Kit::read`). Only numbers and names are stored: the pixels are never
  in the repository.
- `tint` (optional): a colour the game's picture is multiplied by (darker wood, orange ore).
- A texture the kit gives no picture keeps our own. Without a ROM (tests, Map Studio's stand-in
  island) every texture is our own: what the model shows in Blockbench.
- A name the model has no texture of is an error (a misspelt line would otherwise quietly draw
  our own); a picture the ROM doesn't have is noted in the kit's problems and our own is drawn.

**Finding candidates.** `islandview parts` writes every picture a zone's maps use, by zone, map
and material, with a contact sheet:

```sh
cd mapstudio && cargo run --release -p islandview -- parts ../build/pocket-parts   --rom ../rom/base.nds --zones 427,445,446
```

Keep its output under `build/` (pictures from the ROM are never committed or sent anywhere).
Zone 427 is the island's own set (Aspertia's town: paving `C12_tile02` / `C12_tile06`, the
clay wall `c12_gake01`, the post `c12_post01`, the step `c12_step`, water `ike01`, soil
`out65_zimen1`, grass `grass01ax`, the flowerbed `C12_saien02`; maps 279, 280); 445 holds the
cart's wood (`cart`, map 618). Pick a picture that reads as the surface at the island's zoom,
plain rather than patterned (a sign or a window looks wrong on a box), then tint it toward the
colour the model needs.

Only models we made, or that their artist gave us permission for (docs/legal/permission.md), go
here: never the game's art. The five models here are first versions made from boxes and plain
pictures (Claude, 2026-12-17), wearing the game's pictures through their kit lines, for an
artist to replace. The Kiln (2026-12-17): a brick kiln with a chimney, fired while working (a
glow in its mouth, smoke puffs), a stack of clay bottles when full.
