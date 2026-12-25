# Download and get started

Three steps: dump your cartridge, install the Duotone Client, pick your dump. The client does the rest.

**Downloads:** [github.com/studio-soul-ltd/duotone/releases/latest](https://github.com/studio-soul-ltd/duotone/releases/latest). Every version is there, newest at the top.

## What you need

- **Your own Pokémon Black 2 cartridge**, the English version (the one sold in North America, the
  UK and Europe in English; its game code is IREO). Not White 2, not Black, not a Japanese or
  European-language copy.
- **A dump of it**: the game as a `.nds` file, made from *your* cartridge. Below is how.
- **An Android phone or tablet**, **a Windows 10 or 11 PC** (64-bit), or **a Mac with Apple
  Silicon** (M1 or newer) on macOS 26 or later.

We never hand out the game, and the client contains none of it. It builds Duotone from your copy, on
your device, and your game file is never sent anywhere.

## 1. Dump your cartridge

You need a copy of the game file from your own cartridge. There are two usual ways:

- **A DS, DSi or 3DS with homebrew.** A homebrew dumping tool reads the cartridge in the console's
  slot and saves the game to the SD card. Look up the current guide for your console: the scene
  moves on, so I won't pin one here.
- **A cartridge dumper.** A small USB device that reads DS cartridges straight into a computer.

Either way you get a `.nds` file of about 512 MB. Keep it somewhere safe.

> **Your own cartridge only**
>
> Don't download the game from a website. It's not yours to download, and the client checks the file
> anyway: a trimmed, patched or damaged copy won't work. A clean dump of your own cartridge will.

## 2. Install the client

### Android

1. Download `Duotone-<version>-android.apk` from [the releases page](https://github.com/studio-soul-ltd/duotone/releases/latest).
2. Open it. Android will ask whether to **allow installing unknown apps** from your browser or file
   manager. Allow it for that app, then go back and tap **Install**.
3. Put your Black 2 `.nds` file anywhere on the phone (Downloads is fine). The client asks you to pick
   it on its first start.

Why "unknown apps"? Duotone isn't on the Play Store, and won't be. Android asks this for any app
that doesn't come from a store. It doesn't mean something's wrong with it.


### Mac

New to this? Go one step at a time.

1. **Download.** On [the releases page](https://github.com/studio-soul-ltd/duotone/releases/latest),
   click `Duotone-<version>-mac.zip`. It lands in your **Downloads** folder.
2. **Unzip.** Open **Downloads** (the Dock, or Finder → Downloads). Double-click the zip. A file
   called **Duotone** appears next to it.
3. **Move it.** Drag **Duotone** into your **Applications** folder (Finder, left side). That keeps it
   with your other apps.
4. **Open it the first time like this**, because we don't pay Apple to sign it yet:
   - Open **Applications**, **right-click** (or hold Control and click) **Duotone**, and choose **Open**.
   - A box says it can't check the app. Click **Open**.
   - If the box only offers **Done** or **Move to Bin**, click **Done**. Then open **System Settings →
     Privacy & Security**, scroll down to "Duotone was blocked…", click **Open Anyway**, type your
     password, and click **Open**.
5. After that, it opens like any other app. Double-click it.

Your Mac needs to be an Apple Silicon one (M1 or newer) on macOS 26 or later. Not sure? Click the
Apple menu → **About This Mac**. It says "Chip: Apple M…".

macOS asks because the app isn't signed by a paid Apple developer account. Once it is, this step
goes away.

### Windows

New to this? Go one step at a time.

1. **Download.** On [the releases page](https://github.com/studio-soul-ltd/duotone/releases/latest),
   click `Duotone-Setup-<version>.exe`. Your browser saves it to **Downloads**. (Prefer not to
   install anything? Take the `windows.zip` instead: right-click it, **Extract All**, and open
   `Duotone.exe` inside.)
2. **Run it.** Open **Downloads** and double-click the file. Windows may say **"Windows protected
   your PC"**. That's only because we don't pay for a code-signing certificate yet.
   - Click **More info**.
   - Click **Run anyway**.
3. **Click through the installer.** Press **Next** and then **Install**. It installs for you only,
   so it never asks for an admin password.
4. **Open it.** Press the **Start** button, type **Duotone**, and press Enter.

Your PC needs to be 64-bit Windows 10 or 11. Nearly every PC from the last ten years is.

## 3. First start

1. Open Duotone. It shows **Setting up Duotone**.
2. It asks you to pick your Black 2 file: tap or click **Choose your Black 2 file…** and pick your
   `.nds`. Duotone keeps its own copy, so it never asks again.
3. It checks the file is a clean English Black 2, builds Duotone from it, then gets the pictures
   and names ready. That takes about ten seconds.
4. The save screen comes up. Pick an empty slot to start a new game.

It only does this once. After that the client opens straight to your saves.

## Your saves

Six slots, on the save screen. A slot with a game goes straight into it.

| | Your saves live in |
|---|---|
| Android | `Android/data/com.duotone.melonds/files/build/` |
| Mac | `~/Library/Preferences/Duotone/build/` |
| Windows | `%LOCALAPPDATA%\Duotone\build\` (paste that into the File Explorer address bar) |

The files are `Duotone.sav` (slot 1) and `Duotone.slot2.sav` to `Duotone.slot6.sav`. **Back them
up** now and then: copy them somewhere else. That's all a backup is.

> **Android: don't uninstall to update**
>
> Uninstalling an Android app deletes its folder, and your saves are in it. To update, install the
> new APK over the old one. If you ever do need to uninstall, copy your saves off first.

## Updates

New versions go up on [GitHub Releases](https://github.com/studio-soul-ltd/duotone/releases/latest).

- **Android:** install the new APK over the old one. Your saves stay. If you'd rather not check by
  hand, [Obtainium](https://github.com/ImranR98/Obtainium) can watch the releases page and update
  it for you: add the releases link as a new app.
- **Mac:** download the new zip and replace the app in Applications. Your saves are in a separate
  folder, so they stay.
- **Windows:** run the new installer over the old one. Your saves are in a separate folder, so
  they stay.

Duotone keeps its own copy of your Black 2 file, and an update rebuilds Duotone from it by itself.

## When something's wrong

### "That's Pokémon White 2" / "That isn't Pokémon Black 2"
Wrong game. Duotone needs Black 2, the English version (IREO).

### "That's Pokémon Black 2, but … MB"
The dump is trimmed. A whole dump is 512 MB. Dump it again without trimming.

### "…not an untouched copy"
The file has been changed: a ROM hack, a patch, or a bad dump. Dump your cartridge again, fresh.

### "Your Pokémon Black 2 is needed"
It hasn't got your file yet. Tap or click **Choose your Black 2 file…** and pick it.

### "That file is zipped" / "That looks like a save file"
Pick the `.nds` file itself: unzip it first, and not the `.sav`.

### A black screen, a freeze, or something odd in a battle
Open the menu and go to **More → Debug report** (or press F11 on a computer). It saves what just happened:
the game's memory (your trainer name and team are in there) and what the client was doing.
You'll find them in the `build/debug/` folder next to your saves. Send me the folder
and say what you were doing: open an issue on [GitHub](https://github.com/studio-soul-ltd/duotone/issues)
and attach the folder as a zip.

### It crashed or froze
It asks if you want to send a report, right away or the next time you open it. Nothing is sent unless you press **Send**.
A report holds what the game was doing, your trainer name and team, your last few battles, and what kind
of device you have. It doesn't hold your files, your location or anything about your accounts.
