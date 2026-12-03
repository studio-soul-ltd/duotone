# Download and get started

Three steps: dump your cartridge, install the app, point it at your dump. The app does the rest.

## What you need

- **Your own Pokémon Black 2 cartridge**, the English version (the one sold in North America, the
  UK and Europe in English; its game code is IREO). Not White 2, not Black, not a Japanese or
  European-language copy.
- **A dump of it**: the game as a `.nds` file, made from *your* cartridge. Below is how.
- **An Android phone or tablet**, or **a Mac with Apple Silicon** (M1 or newer) on macOS 26 or
  later. Windows is coming soon.

We never hand out the game, and the app contains none of it. It builds Duotone from your copy, on
your device, and nothing is sent anywhere.

## 1. Dump your cartridge

You need a copy of the game file from your own cartridge. There are two usual ways:

- **A DS, DSi or 3DS with homebrew.** A homebrew dumping tool reads the cartridge in the console's
  slot and saves the game to the SD card. Look up the current guide for your console: the scene
  moves on, so I won't pin one here.
- **A cartridge dumper.** A small USB device that reads DS cartridges straight into a computer.

Either way you get a `.nds` file of about 512 MB. Keep it somewhere safe.

> **Your own cartridge only**
>
> Don't download the game from a website. It's not yours to download, and the app checks the file
> anyway: a trimmed, patched or damaged copy won't work. A clean dump of your own cartridge will.

## 2. Install the app

### Android

1. Download the APK: *link coming soon*
2. Open it. Android will ask whether to **allow installing unknown apps** from your browser or file
   manager. Allow it for that app, then go back and tap **Install**.
3. Copy your Black 2 `.nds` file into Duotone's folder on the phone:
   `Android/data/com.duotone.melonds/files/`. The easiest way is from a computer over USB. Some
   phones hide that folder from their own file manager.

Why "unknown apps"? Duotone isn't on the Play Store, and won't be. Android asks this for any app
that doesn't come from a store. It doesn't mean something's wrong with it.


### Mac

1. Download `Duotone.zip`: *link coming soon*
2. Double-click it. You get **Duotone**. Drag it into your **Applications** folder.
3. The first time, open it like this, because we don't pay Apple to sign it yet:
   - **Right-click** (or Control-click) Duotone, choose **Open**, then **Open** again.
   - If the box only offers **Done** or **Move to Bin**: choose **Done**, open **System Settings →
     Privacy & Security**, scroll down to "Duotone was blocked…", click **Open Anyway**, type your
     password, then **Open**.
4. After that it opens like any other app.

macOS asks because the app isn't signed by a paid Apple developer account. Once it is, this step
goes away.

### Windows

Coming soon. I want it to be as easy as the other two before it goes out.

## 3. First start

1. Open Duotone. It shows **Setting up Duotone**.
2. On a Mac it asks for your game: click **Choose file…** and pick your `.nds`. On Android it finds
   the one you copied in.
3. It checks the file is a clean English Black 2, builds Duotone from it, then gets the pictures
   and names ready. That takes about ten seconds.
4. The save screen comes up. Pick an empty slot to start a new game.

It only does this once. After that the app opens straight to your saves.

[screenshot: the "Setting up Duotone" page]

## Your saves

Six slots, on the save screen. A slot with a game goes straight into it.

| | Your saves live in |
|---|---|
| Android | `Android/data/com.duotone.melonds/files/build/` |
| Mac | `~/Library/Preferences/Duotone/build/` |

The files are `Duotone.sav` (slot 1) and `Duotone.slot2.sav` to `Duotone.slot6.sav`. **Back them
up** now and then: copy them somewhere else. That's all a backup is.

> **Android: don't uninstall to update**
>
> Uninstalling an Android app deletes its folder, and your saves are in it. To update, install the
> new APK over the old one. If you ever do need to uninstall, copy your saves off first.

## Updates

New versions go up on GitHub Releases: *link coming soon*

- **Android:** install the new APK over the old one. Your saves stay. If you'd rather not check by
  hand, [Obtainium](https://github.com/ImranR98/Obtainium) can watch the releases page and update
  it for you: add the releases link as a new app.
- **Mac:** download the new zip and replace the app in Applications. Your saves are in a separate
  folder, so they stay.

Your Black 2 file stays where it is, and an update rebuilds Duotone from it by itself.

## When something's wrong

### "That's Pokémon White 2" / "That isn't Pokémon Black 2"
Wrong game. Duotone needs Black 2, the English version (IREO).

### "That's Pokémon Black 2, but … MB"
The dump is trimmed. A whole dump is 512 MB. Dump it again without trimming.

### "…not an untouched copy"
The file has been changed: a ROM hack, a patch, or a bad dump. Dump your cartridge again, fresh.

### "Your Pokémon Black 2 is needed"
It didn't find your file. On Android, check it's in `Android/data/com.duotone.melonds/files/`
and tap **Try again**. On a Mac, click **Choose file…** and pick it.

### A black screen, a freeze, or something odd in a battle
Open the menu (the round button, or M) and pick **Debug report**. It saves what just happened:
the game's memory and what the app was doing, no personal details. If it crashes, the app makes
one by itself. You'll find them in the `build/debug/` folder next to your saves. Send me the folder
and say what you were doing: *where to send reports: coming soon*
