# Duotone melonDS (one big screen + bottom-screen overlay)

melonDS 1.1 with a small change (`melonds-overlay.patch`) for playing on one PC screen:

- **Top only** (Config → Screen sizing → Top only) makes the top screen fill the window.
- **The top screen is shown at 16:9** (Config → Top screen aspect ratio → 16:9). The ROM's widescreen
  patch (`src/patches/widescreen.json`) makes the 3D render a 16:9 view squeezed into the DS's 256 pixels,
  so at 16:9 the 3D looks correct with more on each side. 2D parts (text boxes, menus) look widened.
- **The bottom screen appears as an overlay** over the lower part of the top screen
  (60% of its height, at its normal 4:3 shape, centred) and disappears again:
  - pressing the in-game menu button (DS X: **U** on the keyboard, X on the Pro Controller) toggles it;
  - the **Swap screens** hotkey (**Shift**, or right-stick click on the Pro Controller) toggles it any time,
    e.g. for battle menus.
- Clicking the overlay works as the touch screen.
- **Higher resolution:** `make controls` switches melonDS to its OpenGL view and OpenGL 3D renderer at
  4× the DS resolution (change `GL_SCALE` in `tools/configure_melonds.py`, or Config → Video settings).
- **Battle panel** (`BattlePanel.cpp`): in battle, a panel on the right of the screen follows the game's
  menus and presses the game's own buttons (click or keys **1–4**):
  - **Fight / Bag / Pokémon / Run**. Bag and Pokémon open the game's touch screens, so the panel shows
    the bottom-screen overlay for them and hides it again afterwards.
  - **Moves** (type colour, PP) and **Back**.
  - **Targets** in Double Battles (foes on top, your side below, with HP bars).
  Each tap waits until the game's screen is ready for input (main menu sub-state 4, move list 3, target 6).
  - **HP boxes**: during battle the game's own HP boxes (the top screen's sprite layer) are hidden and the
    panel draws its own (foes top-left, yours bottom-left with HP numbers).
  - **Messages**: the game's message box is hidden too; the panel shows the current battle message
    in its own bar along the bottom. It reads move and species names from
  `build/battle_data.tsv`, which `make build` writes from your ROM, next to the ROM file.

- **Text overlay** (`TextUI.cpp`, RAM facts in `text_ui.json`): outside battle, the game's top-screen
  text windows are drawn by the overlay instead, at window resolution: dialogue, signs and
  "obtained" messages, Yes/No and choice lists, and the Poké Mart, redrawn as a grid of item cards
  (icon from `build/item_icons/`, price, how many you have) with a details panel (name, description,
  In Bag, quantity and total while buying); the D-pad moves around the grid, tap a card to pick it
  and again to buy. The bag (and the Mart's Sell) is a grid too: pocket tabs (L/R), item cards with
  how many you have (selling: the price you get), a details panel, and the item menu / Yes-No drawn
  over it. Each window it draws is cut out of the game's layer; windows it doesn't
  know stay the game's own. Text (in every overlay: battle panel, stat training, route Pokédex too) uses the pixel font in the repo's `assets/` folder (found next to
  the ROM's folder at runtime; without it the default font is used). The game's buttons still work as normal. Clicking a message presses A,
  clicking a row (or keys **1–9** for the rows shown) moves the game's cursor there and presses A.

- **Feature menu**: on the overworld a small round button sits in the bottom-right corner (or press
  **M**). It lists Stat training (**T**), Route Pokédex (**P**), Touch screen (**Shift**) and Video
  settings.

Build: `make emulator` (needs `brew install cmake pkg-config sdl2 qt@6 libarchive enet zstd faad2`).
The app is built in `third_party/melonDS/build/melonDS.app` (gitignored) and `make run` uses it when it exists.
`make controls` (with melonDS closed) sets "Top only" with the overlay hidden.

melonDS is GPL-3.0. We keep only our patch and the build script here; the source is cloned from
https://github.com/melonDS-emu/melonDS at tag 1.1.

Changed files: `src/frontend/ScreenLayout.cpp` (overlay placement and touch mapping),
`qt_sdl/Window.cpp` (swap in top-only mode toggles the overlay instead of switching to bottom-only),
`qt_sdl/EmuThread.cpp` (X press signal, calls the battle panel each frame), `qt_sdl/BattlePanel.{h,cpp}` (new),
`qt_sdl/Screen.cpp` (draws the panel, routes clicks to it), `qt_sdl/Window.cpp` (1–9 keys),
`qt_sdl/TextUI.{h,cpp}` (new), `GPU2D.h` / `GPU2D_Soft.cpp` (hidden layers and `HideRects`, parts of a BG layer not drawn).

## Android

The same melonDS, with every overlay, built for Android arm64 with Qt for Android:
`make android` writes `build/Duotone.apk`; `make android ARGS=--install` also installs it on the
connected device or emulator and copies the hack's files (set `ANDROID_SERIAL` if several are
connected). `emulator/android/build.sh` downloads Qt 6.8.3 (macOS + Android) and builds zstd,
libarchive and enet for Android into `third_party/` the first time. Needs the Android SDK with
NDK 27 and CMake 3.22 (Qt 6.8 fails with CMake 4) and a JDK 17 or 21 for Gradle.

- **Files**: the app (`com.duotone.melonds`) reads `Android/data/com.duotone.melonds/files/`:
  `build/Duotone.nds` (+ `.sav`), `build/battle_data.tsv`, `build/icons/`, `assets/` (the font),
  and writes `melonDS.toml` there. It boots the ROM straight away. Copy files in with a file manager
  or `adb push` *after* the app has run once (it creates the folders; folders made by adb are
  unreadable to it).
- **Controls**: on-screen D-pad, A/B/X/Y, L/R, Start/Select (`TouchControls.cpp`), several fingers
  at once; a tap holds the key for at least 4 frames. Other touches go to the overlays (their buttons
  and menu rows first), then to the DS touch screen. The round menu button opens the features; its
  "Touch screen" shows the bottom screen (DS X no longer does, since 2026-12-03: X is the game's X). A/B/X/Y step aside during battle menus.
- **Video**: the PC settings by default: OpenGL renderer (ported to OpenGL ES 3, `MELONDS_GLES`) at
  8x the DS resolution, no polygon splitting, no VSync. The feature menu's **Video settings** opens
  an overlay (renderer, internal resolution 1-8x, polygon splitting; VSync on PC): tap the left or
  right half of a row, or use the D-pad; changes apply at once and are saved. Same on PC.
- **Touch screen**: the TOUCH SCREEN button at the top shows / hides the DS touch screen (the only on-screen way; DS X is just X).
  It closes by itself when an event ends, e.g. after saving, closing the menu or a conversation.
- **Stat training by touch**: tap a Pokémon or stat to pick it, ✕ to go back, Start to begin; in the
  games hold / tap the screen halves, tap toward a direction, or tap anywhere (each game says which).
- **Music**: the game's music is played by the emulator (from the ROM's sound data, with
  SSEQPlayer, WTFPL) and the game's own music channels are muted, so the music keeps its normal
  speed during fast forward while the game, sound effects and jingles speed up.
- **Fast forward**: the ▶▶ button under R toggles it (on PC: Tab held, Space toggles). Sound
  plays faster but keeps its normal pitch; the speed is set in Video settings (2x, 3x, 4x, Max).
- **Differences from the PC build**: the screen is drawn by a `QOpenGLWidget` (the renderer's output
  texture, then the overlays with QPainter); no compute renderer, no joysticks or microphone (SDL is replaced by a small shim:
  `qt_sdl/android/SDL2/SDL.h`, sound through Qt Multimedia), no AAC (DSi only), no menu bar, full
  screen in landscape.


## Windows build

The same melonDS with every overlay, the battle engine and co-op, built on Windows x64 from Git
Bash (`make emulator`: `build_melonds.sh` hands over to `emulator/windows/build.sh`). Built and
checked on the lead's two PCs (2026-12-02): boot, OpenGL renderer, overlays, the engine's data,
the control port, a scripted wild battle on the engine.

- **Once:** `bash emulator/windows/setup.sh` installs MSYS2 into `C:\msys64` (no installer, no
  admin) with its MinGW-w64 UCRT64 gcc, CMake, Ninja, Qt 6 (MSYS2 ships 6.12; the Mac and
  Android stay on 6.8.3), SDL2 (sdl2-compat over SDL3), libarchive, zstd, enet, faad2, and
  Rust's `x86_64-pc-windows-gnu` standard library for the engine's pinned nightly and for stable.
  Also needed: rustup and battler (`sh engine/setup.sh`).
- **Why MinGW, not MSVC:** melonDS's own Windows route; the patch is written for gcc / clang.
  The Rust libraries are built for the GNU target so MinGW's ld links them (MinGW's `dlltool`
  must be on the PATH for cargo: build.sh puts `C:\msys64\ucrt64\bin` first).
- **Result:** `third_party/melonDS/build/melonDS.exe` with every DLL it needs beside it
  (windeployqt6 for Qt and its plugins, then each MinGW DLL found by following imports; SDL3.dll
  by name, since sdl2-compat loads it at run time: without it SDL2 shows "Failed loading SDL3
  library." in a message box and the exe hangs before its window opens). About 130 DLLs, most
  from Qt Multimedia's FFmpeg plugin. A portable build: melonDS.toml beside the exe unless
  `IRON_CONFIG_DIR` says otherwise (test windows always do).
- **Options:** `DUOTONE_MELONDS_SRC=DIR` builds another melonDS clone (an agent's checkout on a
  PC, whose third_party is the lead's); `DUOTONE_KEEP_SRC=1` builds the tree as it is (working on
  the patch on Windows). `--release` = the player build (docs/RELEASE.md "The Windows app", installer: "The Windows installer").
- **Patch changes for Windows** (all in `melonds-overlay.patch`, none change macOS / Android):
  the control port uses Winsock (`IronSocket`, `WSAStartup`, `SO_EXCLUSIVEADDRUSE`) and starts
  on every platform; recordings pipe to ffmpeg through `_popen(..., "wb")` (binary, re-quoted for
  cmd.exe; ffmpeg must be on the PATH); locals named `near` / `far` / `Polygon` renamed
  (windows.h macros); sseq's old-libstdc++ codecvt shims only for libstdc++ before GCC 7; CMake
  takes the Rust libraries from `target/x86_64-pc-windows-gnu/release/` and links Rust's system
  libraries (ws2_32, userenv, ntdll, bcrypt, …) after them.
- **Test windows:** `tools/debug/testapp.py` launches `melonDS.exe` on Windows (a tool naming the
  Mac's `.app` path gets the exe; `IRON_TEST_APP` = another build). Windows started over SSH run
  in session 0 and still get the GPU's OpenGL (checked: NVIDIA's driver). The built ROM's snapshot
  for test windows is a copy per build on Windows (no APFS clones).
- **How many test windows a PC runs** (2026-12-02, fast headless windows idle on Route 19, JIT,
  emulated frames a second per window; the game's speed is 60): a Ryzen 5 5600X (6c/12t) +
  RTX 2070 SUPER PC 1: 240, 2: 242, 4: 209, 6: 164, 8: 135; a Ryzen 7 3800XT (8c/16t) +
  RX 9070 XT PC 1: 212, 2: 202, 4: 181, 6: 167, 8: 144. Total throughput levels off at ~1,000-1,150
  frames a second from 6 windows. Recommended at most **6 on the 6-core PC, 8 on the 8-core one**
  (each still above 2x the game's speed; battles cost the engine a little more). testapp's port
  leases allow 10 per machine.
