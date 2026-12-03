DUOTONE for Windows
Version @VERSION@

Duotone is a free fan-made game built on Pokemon Black 2. It runs in its own copy of
the melonDS emulator. It's not affiliated with or endorsed by Nintendo, Game Freak,
Creatures or The Pokemon Company, and it contains none of the original game's files.

WHAT YOU NEED
- Windows 10 or 11, 64-bit, with up-to-date graphics drivers (OpenGL 3.2 or newer).
- Your own Pokemon Black 2 (US / Europe), dumped from your own cartridge as a .nds file.
  Duotone makes the game from it on your PC. Nothing is sent anywhere.

FIRST START
1. With the installer (Duotone-Setup-...exe): run it and follow the steps. It installs
   for you only, into your own folder (AppData\Local\Programs\Duotone), and never asks
   for administrator rights. With the zip: unzip the whole Duotone folder anywhere
   (don't run it from inside the zip).
2. Start Duotone (Start menu, or Duotone.exe).
   Windows may say "Windows protected your PC" (SmartScreen). That's because we don't pay
   for a code-signing certificate yet, not because something is wrong. Click "More info",
   then "Run anyway". You only need to do this once.
3. Duotone asks for your Black 2 file. Click "Choose file..." and pick your .nds.
   It checks it, makes the game and its files (this takes a minute), then starts.

YOUR SAVES
Duotone keeps its game, saves and settings in your own data folder, not next to the
program: %LOCALAPPDATA%\Duotone (paste that into File Explorer's address bar).
- your saves: build\Duotone.sav (save slot 1) and build\Duotone.slot2.sav ... slot6
- your settings: melonDS.toml
Updating or uninstalling Duotone leaves them there (the uninstaller asks whether to delete
them). Back up the "build" folder now and then.
To keep everything inside the Duotone program folder instead (a USB stick), make an empty
folder called "portable" next to Duotone.exe.

PROBLEMS
If something goes wrong, open the menu (the round button, or M) and pick "Debug report",
or press F11. The report is saved in build\debug\ in your data folder. Send us that folder along with what
happened. A crash makes a report by itself.

LICENCES
Duotone's emulator is melonDS (by Arisotura and the melonDS team) with our changes, under
the GNU General Public License v3 (LICENSE-melonDS.txt). The source code is linked from the
download page. The pixel font is Pixelbasel by GGBotNet, under the SIL Open Font License
1.1 (duotone\assets\OFL-Pixelbasel.txt). The battle engine is battler by Jackson
Nestelroad (MIT). Qt (LGPL-3.0), SDL (zlib) and the other libraries are used unmodified.
Every component, its licence and its copyright notice: THIRD_PARTY_NOTICES.txt (full texts
in duotone\LICENSES\).
