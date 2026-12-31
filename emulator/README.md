# Duotone melonDS (one big screen + bottom-screen overlay)

Our melonDS: a fork of melonDS 1.1 (https://github.com/studio-soul-ltd/melonDS, branch `duotone`, pinned in `melonds.pin`; until 2026-12-05 it was melonDS 1.1 + `melonds-overlay.patch`) for playing on one PC screen:

- **Top only** (Config → Screen sizing → Top only) makes the top screen fill the window.
- **The top screen is shown at 16:9** (Config → Top screen aspect ratio → 16:9). The ROM's widescreen
  patch (`src/patches/widescreen.json` until 2026-11-23; now `src/code/field/widescreen.cpp`, which fills any window shape: docs/EMULATOR_PLATFORM.md "Full-screen 3D") makes the 3D render a 16:9 view squeezed into the DS's 256 pixels,
  so at 16:9 the 3D looks correct with more on each side. 2D parts (text boxes, menus) look widened.
- **The bottom screen appears as an overlay** over the lower part of the top screen
  (60% of its height, at its normal 4:3 shape, centred) and disappears again:
  - pressing the in-game menu button (DS X: **U** on the keyboard, X on the Pro Controller) toggles it;
  - the **Swap screens** hotkey (**Shift**, or right-stick click on the Pro Controller) toggles it any time,
    e.g. for battle menus.
- Clicking the overlay works as the touch screen.
- **Higher resolution:** `make controls` switches melonDS to its OpenGL view and OpenGL 3D renderer at
  4× the DS resolution (change `GL_SCALE` in `tools/configure_melonds.py`, or Config → Video settings).
- **Battle panel** (`BattlePanel*.cpp`, `BattleRead.cpp`): in battle, a panel on the right of the screen follows the game's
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

Build: `make emulator-setup` once (clones / migrates `third_party/melonDS` to the fork, never destroys work), then `make emulator` (needs `brew install cmake pkg-config sdl2 qt@6 libarchive enet zstd faad2`).
A dev build builds the tree as it is and prints its branch / sha / uncommitted count against the pin; nothing is reset or applied (since 2026-12-05), with one move: a clean tree that is detached at `BASE` or at an older fork commit is moved to `REV` (`setup_melonds.sh`, which `make emulator` runs first). To build an older fork commit, put its worktree on a branch (`git worktree add -b`) or run cmake in it yourself. `--release` builds (Mac, Windows, Android) refuse unless HEAD == `REV` and the tree is clean.
The app is built in `third_party/melonDS/build/melonDS.app` (gitignored) and `make run` uses it when it exists.
`make controls` (with melonDS closed) sets "Top only" with the overlay hidden.

**Working on the emulator (the fork rule, since 2026-12-05):**
1. Duotone: `git switch -c work/<name>`.
2. In `third_party/melonDS` (or your own tree via `DUOTONE_MELONDS_SRC`): `git switch -c work/<name>`, edit, `make emulator`, commit (setup sets the identity Studio Soul `364579092+studio-soul-ltd@users.noreply.github.com`; never a personal email).
3. `python tools/release/scan_melonds.py`, then push `work/<name>` to the fork (the studio account's credentials). A public fork's pushes are permanent across GitHub's fork network: the scan must pass first.
4. Set `REV` in `emulator/melonds.pin` to that commit, commit on Duotone's branch.
5. When it merges: fast-forward the fork's `duotone` to that commit and push, then merge Duotone. On Duotone `main`, `REV` must be on the fork's `duotone`.
Several chats share one clone: only one edits it at a time. Details: `docs/EMULATOR_UI.md` "The fork rule".

How each part of our changes works (battle UI, overlays, save screen, platform): `docs/EMULATOR_UI.md`
is the index.

melonDS is GPL-3.0. The source of our build is the fork https://github.com/studio-soul-ltd/melonDS at the commit named in `emulator/melonds.pin` (tag `duotone-0` = melonDS 1.1 + the old patch, unchanged); Duotone keeps the pin and the build scripts. Upstream: https://github.com/melonDS-emu/melonDS.

Changed files (the fork's changes over melonDS 1.1): `src/frontend/ScreenLayout.cpp` (overlay placement and touch mapping),
`qt_sdl/Window.cpp` (swap in top-only mode toggles the overlay instead of switching to bottom-only),
`qt_sdl/EmuThread.cpp` (X press signal, calls the battle panel each frame), `qt_sdl/AppShell.{h,cpp}` and `qt_sdl/BattlePanel.h` + `BattlePanel*.cpp` (new),
`qt_sdl/Screen.cpp` (draws the panel, routes clicks to it), `qt_sdl/Window.cpp` (1–9 keys),
`qt_sdl/TextUI.{h,cpp}` (new), `GPU2D.h` / `GPU2D_Soft.cpp` (hidden layers and `HideRects`, parts of a BG layer not drawn).

## Android

The same melonDS, with every overlay, built for Android arm64 with Qt for Android:
`make android` writes `build/Duotone.apk`; `make android ARGS=--install` also installs it on the
connected device or emulator and copies the hack's files (set `ANDROID_SERIAL` if several are
connected). `emulator/android/build.sh` downloads Qt 6.8.3 (macOS + Android) and builds zstd,
libarchive and enet for Android into `third_party/` the first time. Needs the Android SDK with
NDK 27 and CMake 3.22 (Qt 6.8 fails with CMake 4) and a JDK 17 or 21 for Gradle.

- **A test app** (2026-12-10): `DUOTONE_ANDROID_PACKAGE=com.duotone.melonds.test make android`
  builds `build/Duotone.com.duotone.melonds.test.apk` with that package id (in its own build
  folder, `build-android-<id>`): it installs beside the player's app, with its own data folder
  (`Android/data/<id>/files/`), so a branch can be tried on a phone without touching the installed
  app or its saves. Not with `--release`.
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
  4x the DS resolution (8x before 2026-12-19), no polygon splitting, no VSync. The feature menu's **Video settings** opens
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


## Linux build

`make emulator` on Linux runs `emulator/linux/build.sh`: the developer's build only, for test windows on a
Linux farm machine (`farm/README.md` "Adding a Linux machine"). First run 2026-12-24
(a Fedora 44 container, gcc, Qt 6.11): the fork builds unchanged, at the pin; its CMake files already have
melonDS's own Linux part, and link `engine/target/release/libduo_engine_c.a` there. The script first lists
every missing tool and library.

- **Fedora packages:** `cmake ninja-build gcc-c++ pkgconf git qt6-qtbase-devel
  qt6-qtbase-private-devel qt6-qtmultimedia-devel qt6-qtsvg-devel SDL2-devel libarchive-devel
  libzstd-devel enet-devel faad2-devel libX11-devel mesa-libEGL-devel wayland-devel
  extra-cmake-modules`, all from Fedora's own repositories. To run test windows also `weston` and
  `mesa-dri-drivers`, and for recordings (`record_start`) RPM Fusion's `ffmpeg`: Fedora's own
  `ffmpeg-free` has no libx264, and a recording then ends at once ("record_stop: not recording").
- **Result:** `<clone>/build/melonDS`, a plain program using the system's Qt (`common.melonds_exe`).
- **A clone of its own:** `DUOTONE_MELONDS_SRC=~/Duotone-agents/NAME-melonds make emulator`. Compile
  errors in the fork's own files are fixed on a fork branch, never in place.
- **Test windows** draw on an unseen screen that `tools/debug/hidden_display.py` starts for them:
  docs/DEBUGGING.md "The unseen screen on Linux".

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
- **Why MinGW, not MSVC:** melonDS's own Windows route; the fork is written for gcc / clang.
  The Rust libraries are built for the GNU target so MinGW's ld links them (MinGW's `dlltool`
  must be on the PATH for cargo: build.sh puts `C:\msys64\ucrt64\bin` first).
- **Result:** `third_party/melonDS/build/melonDS.exe` with every DLL it needs beside it
  (windeployqt6 for Qt and its plugins, then each MinGW DLL found by following imports; SDL3.dll
  by name, since sdl2-compat loads it at run time: without it SDL2 shows "Failed loading SDL3
  library." in a message box and the exe hangs before its window opens). About 130 DLLs, most
  from Qt Multimedia's FFmpeg plugin. A portable build: melonDS.toml beside the exe unless
  `IRON_CONFIG_DIR` says otherwise (test windows always do).
- **Options:** `DUOTONE_MELONDS_SRC=DIR` builds another melonDS clone (an agent's checkout on a
  PC, whose third_party is the lead's); `--release` = the player build (docs/RELEASE.md "The Windows app", installer: "The Windows installer").
- **Changes for Windows** (in the fork, none change macOS / Android):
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
  frames a second from 6 windows. Recommended then: 6 / 8.
  **Measured again 2026-12-05** (`tools/debug/capacity.py`: windows added step by step, all
  measured at the same moment; slowest window's fps / total fps / CPU %): PC 1 (6c/12t, 16 GB)
  4: 178 / 715 / 59, 6: 158 / 950 / 67, 8: 130 / 1,042 / 87, 10: 109 / 1,103 / 99, 12: 89 / 1,114 /
  100 (0.3 GB of memory left: ~0.7 GB a window, **memory is its limit**), 16: 59 / 1,050; PC 2
  (8c/16t, 48 GB) 4: 169 / 680 / 52, 8: 125 / 1,006 / 80, 12: 99 / 1,199 / 98, 16: 81 / 1,324 / 100,
  20: 64 / 1,324, 24: 52 / 1,324 (**the CPU is its limit**: the total is flat from 16; GPU ≤ 43 %).
  **Recommended at most 8 on PC 1 (10 at a push), 12 on PC 2 (16 for batch runs)**;
  battles cost more than standing on a route (headroom left for that). testapp's port leases allow
  30 per machine (7400–7699). Seen on the way: PC 2's `popup-melonds` build (2026-12-05)
  made 683 fps in total at 8 windows against 1,006 for `winbuild-melonds` (2026-12-04) with the
  same ROM: not looked into yet.
