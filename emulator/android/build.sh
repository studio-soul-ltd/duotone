#!/usr/bin/env bash
# Build our melonDS fork (emulator/melonds.pin, same source as the PC build) for Android
# arm64 with Qt for Android and sign it (the debug key; the player's APK: the release keystore,
# below): build/Duotone.apk.
#
#   bash emulator/android/build.sh                       build only (a developer's APK)
#   bash emulator/android/build.sh --release             the player's APK (docs/RELEASE.md): -DIRON_RELEASE=ON,
#                                                        the patch from make release (build/release/Duotone.bps),
#                                                        build/Duotone-release.apk
#   bash emulator/android/build.sh --install             + install it (the app makes its game and files itself)
#   bash emulator/android/build.sh --install --dev-push  + copy this Mac's build/Duotone.nds and its files (the
#                                                        developer's own phone only: faster than the first start)
# With several devices connected, pick one with ANDROID_SERIAL=<serial> (adb devices).
# DUOTONE_ANDROID_PACKAGE=<id> (e.g. com.duotone.melonds.test) = a test app with its own package id
# (not with --release): it installs beside the player's app with its own data folder
# (Android/data/<id>/files) and is built in its own folder: build/Duotone.<id>.apk.
# DUOTONE_VERSION=X.Y.Z = the app's version name (default 0.1.0; --release: required); version
# code = X*10000 + Y*100 + Z (each part < 100; must only ever go up, or phones refuse the update).
# Signing: the player's APK is signed with the release keystore when there is one, OUTSIDE the
# repo: DUOTONE_ANDROID_KEYSTORE (default ~/.duotone/android-release.keystore), alias
# DUOTONE_ANDROID_KEY_ALIAS (default duotone), password in DUOTONE_ANDROID_KEYSTORE_PASS_FILE
# (default ~/.duotone/android-release.pass, mode 600; one line, used for store and key). Never in
# git; back it up off the Mac: an APK signed with another key can't update the installed app (the
# player would have to uninstall, which deletes the app's folder: their saves). Without it the
# release APK is signed with the debug key and the build says so loudly (a trial, not for players).
#
# Needs: the Android SDK + platform android-36 + NDK 27 + CMake 3.22 (Android Studio's SDK
# Manager), a JDK 17 or 21 for Gradle, and Python 3.9+. Downloads into third_party/ (gitignored): Qt 6.8.3 for macOS
# and Android (aqtinstall), zstd, libarchive and enet sources (built for Android).
# The app (com.duotone.melonds) reads everything from Android/data/<package>/files:
#   build/Duotone.nds (+ .sav), build/battle_data.tsv, build/icons/, build/item_icons/, build/type_icons/, assets/ (the font).
# The APK carries the Duotone patch and our own files only (assets/duotone/, tools/release/bundle.sh):
# a player copies their own Pokemon Black 2 (US) into the app's folder and the app makes Duotone and
# every ROM-made file from it (FirstStart.cpp, engine/ondevice). No ROM-made file is ever in the APK
# (checked at the end: tools/release/check.py apk).
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
RELEASE=0; INSTALL=0; DEVPUSH=0
for a in "$@"; do case "$a" in --release) RELEASE=1 ;; --install) INSTALL=1 ;; --dev-push) DEVPUSH=1 ;; esac; done
[ $RELEASE = 0 ] || : "${DUOTONE_VERSION:?set DUOTONE_VERSION=X.Y.Z (this release; a trial: 0.1.0)}"
BUILT=$ROOT/build; [ $RELEASE = 1 ] && BUILT=$ROOT/build/release   # (where the patch is made)
TP=$ROOT/third_party
SDK=${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}
NDK=${ANDROID_NDK_ROOT:-$(ls -d "$SDK"/ndk/27.* 2>/dev/null | tail -1)}
CM=$(ls -d "$SDK"/cmake/3.22.*/bin 2>/dev/null | tail -1)   # Qt 6.8 doesn't work with CMake 4
# Pinned: Qt 6.8 compiles against the newest platform and misreads "android-37.2" (card z2m4z949)
PLATFORM=android-36
QTV=6.8.3
QT=$TP/qt/$QTV
DEPS=$TP/android-deps
ADB=$SDK/platform-tools/adb
PKG=${DUOTONE_ANDROID_PACKAGE:-com.duotone.melonds}
[[ "$PKG" =~ ^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$ ]] || { echo "error: DUOTONE_ANDROID_PACKAGE: not a package id: $PKG" >&2; exit 1; }
[ $RELEASE = 1 ] && [ "$PKG" != com.duotone.melonds ] && { echo "error: --release is com.duotone.melonds only" >&2; exit 1; }
[ -d "$NDK" ] || { echo "error: Android NDK 27 not found in $SDK/ndk" >&2; exit 1; }
[ -x "$CM/cmake" ] || { echo "error: CMake 3.22 not found in $SDK/cmake (SDK Manager: CMake 3.22.1)" >&2; exit 1; }
[ -d "$SDK/platforms/$PLATFORM" ] || { echo "error: $PLATFORM not found in $SDK/platforms (SDK Manager: Android 16 SDK Platform)" >&2; exit 1; }
for j in "${JAVA_HOME:-}" $(/usr/libexec/java_home -v 21 2>/dev/null) $(/usr/libexec/java_home -v 17 2>/dev/null); do
    [ -n "$j" ] && [ -x "$j/bin/java" ] && "$j/bin/java" -version 2>&1 | grep -qE '"(17|21)\.' && { JDK=$j; break; }
done
[ -n "${JDK:-}" ] || { echo "error: Gradle needs a JDK 17 or 21 (set JAVA_HOME)" >&2; exit 1; }
export PATH=$CM:$PATH

# 1. Qt for macOS (host tools) and Android
if [ ! -f "$QT/android_arm64_v8a/lib/cmake/Qt6/qt.toolchain.cmake" ] || [ ! -f "$QT/macos/lib/cmake/Qt6HostInfo/Qt6HostInfoConfig.cmake" ]; then
    [ -x "$TP/aqt-venv/bin/aqt" ] || { python3 -m venv "$TP/aqt-venv"; "$TP/aqt-venv/bin/python" -m pip install -q --upgrade pip aqtinstall; }
    "$TP/aqt-venv/bin/aqt" install-qt mac desktop $QTV clang_64 -m qtmultimedia -O "$TP/qt"
    "$TP/aqt-venv/bin/aqt" install-qt all_os android $QTV android_arm64_v8a -m qtmultimedia -O "$TP/qt"
    find "$TP/qt" -name '*.dSYM' -prune -exec rm -rf {} +   # debug symbols: not needed, large
fi

# 2. Libraries melonDS needs that Android doesn't have
TC=(-DCMAKE_TOOLCHAIN_FILE=$NDK/build/cmake/android.toolchain.cmake -DANDROID_ABI=arm64-v8a
    -DANDROID_PLATFORM=android-28 -DCMAKE_BUILD_TYPE=Release -G Ninja -DCMAKE_MAKE_PROGRAM=$CM/ninja -Wno-dev)
dep() {   # name, url, extra cmake args...
    local name=$1 url=$2; shift 2
    [ -f "$DEPS/arm64/lib/lib$name.a" ] && return
    mkdir -p "$DEPS/src"
    local dir=$DEPS/src/$name
    rm -rf "$dir" && mkdir -p "$dir"
    curl -sL "$url" | tar xz -C "$dir" --strip-components 1
    local srcdir=$dir; [ -f "$dir/build/cmake/CMakeLists.txt" ] && srcdir=$dir/build/cmake   # zstd
    cmake -S "$srcdir" -B "$dir/out" "${TC[@]}" -DCMAKE_INSTALL_PREFIX="$DEPS/arm64" "$@" >/dev/null
    cmake --build "$dir/out" >/dev/null
    if [ "$name" = enet ]; then
        mkdir -p "$DEPS/arm64/lib" "$DEPS/arm64/include"
        cp "$dir/out/libenet.a" "$DEPS/arm64/lib/" && cp -R "$dir/include/enet" "$DEPS/arm64/include/"
    else
        cmake --install "$dir/out" >/dev/null
    fi
}
dep zstd https://github.com/facebook/zstd/releases/download/v1.5.6/zstd-1.5.6.tar.gz \
    -DZSTD_BUILD_SHARED=OFF -DZSTD_BUILD_PROGRAMS=OFF -DZSTD_BUILD_TESTS=OFF
dep archive https://github.com/libarchive/libarchive/releases/download/v3.7.7/libarchive-3.7.7.tar.gz \
    -DBUILD_SHARED_LIBS=OFF -DENABLE_TEST=OFF -DENABLE_TAR=OFF -DENABLE_CPIO=OFF -DENABLE_CAT=OFF \
    -DENABLE_UNZIP=OFF -DENABLE_OPENSSL=OFF -DENABLE_LIBB2=OFF -DENABLE_LZ4=OFF -DENABLE_LZMA=OFF \
    -DENABLE_ZSTD=OFF -DENABLE_BZip2=OFF -DENABLE_LIBXML2=OFF -DENABLE_EXPAT=OFF -DENABLE_PCREPOSIX=OFF \
    -DENABLE_PCRE2POSIX=OFF -DENABLE_CNG=OFF -DENABLE_ICONV=OFF -DENABLE_ACL=OFF -DENABLE_XATTR=OFF \
    -DENABLE_LIBGCC=OFF -DENABLE_MBEDTLS=OFF -DENABLE_NETTLE=OFF
dep enet https://github.com/lsalzman/enet/archive/refs/tags/v1.3.18.tar.gz
# OpenSSL: Qt Network on Android does TLS only through OpenSSL, loaded at run time as
# libcrypto_3.so / libssl_3.so from the APK (Qt 6.5+'s names; Android has no system OpenSSL for
# apps). Without them every https:// request fails: crash reports can't be sent
# (docs/CRASH_REPORTS.md "The upload"). Built from the release tarball (its SHA-256 pinned here)
# with the NDK, as KDAB's android_openssl does, into third_party/android-deps/openssl/ (gitignored,
# never committed); the fork's CMake puts them in the APK (DUOTONE_ANDROID_OPENSSL).
OPENSSL_V=3.5.10   # (the 3.5 LTS line; components.json's "openssl" names the same version)
OPENSSL_SHA=809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03
OPENSSL_OUT=$DEPS/openssl/$OPENSSL_V
if [ ! -f "$OPENSSL_OUT/libssl_3.so" ] || [ ! -f "$OPENSSL_OUT/libcrypto_3.so" ]; then
    dir=$DEPS/src/openssl-$OPENSSL_V
    rm -rf "$dir" && mkdir -p "$dir"
    curl -sL -o "$dir.tar.gz" "https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL_V/openssl-$OPENSSL_V.tar.gz"
    echo "$OPENSSL_SHA  $dir.tar.gz" | shasum -a 256 -c - >/dev/null || { echo "error: openssl-$OPENSSL_V.tar.gz: wrong SHA-256" >&2; exit 1; }
    tar xzf "$dir.tar.gz" -C "$dir" --strip-components 1 && rm -f "$dir.tar.gz"
    # (a target of our own, android-arm64 with the shared extension "_3.so": the libraries' file
    # names, sonames and libssl's link to libcrypto are the ones Qt asks for)
    printf '%s\n' 'my %targets = ("duotone-android-arm64" => { inherit_from => [ "android-arm64" ], shared_extension => "_3.so" });' \
        > "$dir/duotone-android.conf"
    # (its output goes to a log beside the source: shown when a step fails, quiet when all go well)
    log=$DEPS/src/openssl-$OPENSSL_V.log
    (cd "$dir" && export ANDROID_NDK_ROOT="$NDK" PATH="$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin:$PATH" \
        && ./Configure --config=duotone-android.conf duotone-android-arm64 shared no-tests no-docs \
            -U__ANDROID_API__ -D__ANDROID_API__=28 \
        && make -j"$(sysctl -n hw.logicalcpu)" build_generated \
        && make -j"$(sysctl -n hw.logicalcpu)" libcrypto_3.so \
        && ln -sf libcrypto_3.so libcrypto.so \
        && make -j"$(sysctl -n hw.logicalcpu)" libssl_3.so) >"$log" 2>&1 \
        || { tail -n 40 "$log" >&2; echo "error: building OpenSSL $OPENSSL_V failed (the whole output: $log)" >&2; exit 1; }
    # (the link: libssl's -lcrypto finds libcrypto.so, the shared one, not libcrypto.a: one copy of
    # libcrypto in the app, which libssl_3.so needs by its soname)
    mkdir -p "$OPENSSL_OUT"
    for l in libcrypto_3.so libssl_3.so; do
        "$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-strip" --strip-all -o "$OPENSSL_OUT/$l" "$dir/$l"
    done
    echo "built: OpenSSL $OPENSSL_V for Android ($OPENSSL_OUT)"
fi

# 3. melonDS source: our fork at the pinned commit (the same as make emulator). Built as it is, never
# reset; --release needs the tree clean at the pin (emulator/setup_melonds.sh --release).
SRC=${DUOTONE_MELONDS_SRC:-$TP/melonDS}   # (an agent's own clone: build_melonds.sh)
DUOTONE_MELONDS_SRC="$SRC" bash "$ROOT/emulator/setup_melonds.sh" $([ $RELEASE = 1 ] && echo --release)

# 4. Build the APK
# the launcher icon: our emblem (art/logo/app_icon.png; tools/app_icon.py; never committed: kept
# untracked by the clone's git exclude). The ROM's icon is a developer's fallback only.
RES=$SRC/src/frontend/qt_sdl/android/package/res
EXCLUDE=$(git -C "$SRC" rev-parse --path-format=absolute --git-path info/exclude)   # (a git worktree: .git is a file)
grep -qx 'src/frontend/qt_sdl/android/package/res/mipmap-\*/' "$EXCLUDE" 2>/dev/null \
    || echo 'src/frontend/qt_sdl/android/package/res/mipmap-*/' >> "$EXCLUDE"
if [ $RELEASE = 1 ]; then
    "$ROOT/.venv/bin/python" "$ROOT/tools/app_icon.py" android "$RES"
else
    "$ROOT/.venv/bin/python" "$ROOT/tools/app_icon.py" --dev android "$RES" || echo "note: no app icon (Qt's default)" >&2
fi
# Duotone from the player's own game (FirstStart.cpp, IronPatch.cpp): the APK carries the patch and
# our own files in assets/duotone/ (tools/release/bundle.sh: laid out like the data folder), never a
# ROM-made file. Kept untracked by the clone's git exclude, like the icon.
BUNDLE=$SRC/src/frontend/qt_sdl/android/package/assets/duotone
grep -qx 'src/frontend/qt_sdl/android/package/assets/' "$EXCLUDE" 2>/dev/null \
    || echo 'src/frontend/qt_sdl/android/package/assets/' >> "$EXCLUDE"
rm -rf "$BUNDLE"
if [ $RELEASE = 1 ]; then
    [ -f "$BUILT/Duotone.bps" ] || { echo "error: $BUILT/Duotone.bps not found: make release first" >&2; exit 1; }
    bash "$ROOT/tools/release/bundle.sh" "$BUNDLE" "$BUILT/Duotone.bps" --platform android
elif [ -f "$ROOT/build/Duotone.nds" ]; then
    "$ROOT/.venv/bin/python" "$ROOT/tools/test_rom.py" "$ROOT/build/Duotone.nds"   # (stops at a test ROM: it goes into the app and, with --dev-push, onto the device)
    if [ ! -f "$ROOT/build/Duotone.bps" ] || [ "$ROOT/build/Duotone.nds" -nt "$ROOT/build/Duotone.bps" ]; then
        "$ROOT/.venv/bin/python" "$ROOT/tools/make_patch.py"
    fi
    bash "$ROOT/tools/release/bundle.sh" "$BUNDLE" "$ROOT/build/Duotone.bps" --developer --platform android   # (no official art, even here)
fi
# co-op: the Rust client (coop/) built for Android arm64 with rustup's toolchain (Homebrew's
# cargo has no Android standard library): brew install rustup, then
# rustup toolchain install stable --profile minimal --target aarch64-linux-android
COOP_ARGS=()
RUSTUP=$(command -v rustup || echo /opt/homebrew/opt/rustup/bin/rustup)
if [ -x "$RUSTUP" ] && "$RUSTUP" target list --toolchain stable --installed 2>/dev/null | grep -qx aarch64-linux-android; then
    (cd "$ROOT/coop" && RUSTC=$("$RUSTUP" which --toolchain stable rustc) \
        CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android28-clang \
        "$("$RUSTUP" which --toolchain stable cargo)" build -q --release --target aarch64-linux-android -p coop-client)
    COOP_ARGS=(-DIRON_COOP_DIR="$ROOT/coop")
else
    echo "note: no rustup with the aarch64-linux-android target: the app is built without co-op" >&2
fi
# the engine library (engine/, docs/BATTLE_ENGINE.md: the battle engine and the game data reader;
# the app needs it): built with the nightly engine/rust-toolchain.toml
# pins (make engine-setup installs it, with the Android target). Its library carries the co-op
# client too (only one Rust library can be linked), so with it melonDS links that one alone.
ENGINE_ARGS=()
if [ -x "$RUSTUP" ] && [ -d "$ROOT/third_party/battler/battler" ]; then
    NIGHTLY=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$ROOT/engine/rust-toolchain.toml")
    CLANG=$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android28-clang
    # the player's APK: the build machine's paths taken out of panic messages, as
    # build_melonds.sh --release does (/Users/<name>/.cargo became /cargo; check.py apk counts
    # what's left), in its own target folder (other flags: sharing one would rebuild everything
    # at each switch)
    OUT=$ROOT/engine/target
    RUST_ENV=()
    if [ $RELEASE = 1 ]; then
        OUT=$ROOT/engine/target/player-android-build
        RUST_ENV=(CARGO_TARGET_DIR="$OUT" RUSTFLAGS="--remap-path-prefix=$ROOT=/duotone --remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$HOME/.rustup=/rustup")
    fi
    # (`${A[@]+"${A[@]}"}`: an empty array, without bash 3.2's "unbound variable" under set -u)
    (cd "$ROOT/engine" && env ${RUST_ENV[@]+"${RUST_ENV[@]}"} RUSTC=$("$RUSTUP" which --toolchain "$NIGHTLY" rustc) CC_aarch64_linux_android=$CLANG \
        CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CLANG \
        "$("$RUSTUP" which --toolchain "$NIGHTLY" cargo)" build -q --release --target aarch64-linux-android -p duo-engine-capi \
        $([ $RELEASE = 1 ] && echo "--features release"))
    ENGINE_ARGS=(-DIRON_ENGINE_DIR="$ROOT/engine")
    if [ $RELEASE = 1 ]; then   # (copied aside, as build_melonds.sh --release does)
        mkdir -p "$ROOT/engine/target/player-android"
        cp "$OUT/aarch64-linux-android/release/libduo_engine_c.a" "$ROOT/engine/target/player-android/"
        ENGINE_ARGS+=(-DIRON_ENGINE_LIB="$ROOT/engine/target/player-android/libduo_engine_c.a")
    fi
    # its battle data (battler's battle-data/data, MIT, ~4 MB of JSON; our items overlay is compiled
    # into the library) goes in the APK as assets/engine-data/ with a VERSION stamp (a hash of the
    # files): main.cpp copies it to <data folder>/engine-data when the stamp differs, and
    # IronEngine.cpp loads it from there
    EDATA=$SRC/src/frontend/qt_sdl/android/package/assets/engine-data
    rm -rf "$EDATA" && mkdir -p "$(dirname "$EDATA")"
    cp -R "$ROOT/third_party/battler/battle-data/data" "$EDATA"
    (cd "$EDATA" && find . -type f ! -name VERSION | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256 | cut -c1-16) > "$EDATA/VERSION"
    echo "bundled: the battle engine's data ($(du -sh "$EDATA" | cut -f1), version $(cat "$EDATA/VERSION"))"
else
    echo "error: the app needs the engine library: rustup or third_party/battler missing (make engine-setup)" >&2
    exit 1
fi
B=$SRC/build-android
[ $RELEASE = 1 ] && B=$SRC/build-android-release
[ "$PKG" != com.duotone.melonds ] && B=$SRC/build-android-$PKG
VERSION=${DUOTONE_VERSION:-0.1.0}
IFS=. read -r VMAJ VMIN VPAT <<< "$VERSION"
case "$VMAJ.$VMIN.$VPAT" in *[!0-9.]*|.*|*..*|*.) echo "error: DUOTONE_VERSION must be X.Y.Z (got $VERSION)" >&2; exit 1 ;; esac
VCODE=$((10#$VMAJ * 10000 + 10#$VMIN * 100 + 10#$VPAT))
# the player's APK: C / C++ __FILE__ paths without the build machine's folders (as the engine above)
FLAG_ARGS=()
PM="-ffile-prefix-map=$ROOT=/duotone -ffile-prefix-map=$SRC=/melonds -ffile-prefix-map=$HOME=/home"
[ $RELEASE = 1 ] && FLAG_ARGS=(-DCMAKE_C_FLAGS="$PM" -DCMAKE_CXX_FLAGS="$PM")
cmake -S "$SRC" -B "$B" -DDUOTONE_VERSION_NAME="$VERSION" -DDUOTONE_VERSION_CODE="$VCODE" -DIRON_MAILBOX_DIR="$ROOT/src/mailboxes" -DIRON_ANDROID_PACKAGE="$PKG" ${COOP_ARGS[@]+"${COOP_ARGS[@]}"} ${ENGINE_ARGS[@]+"${ENGINE_ARGS[@]}"} -DIRON_RELEASE=$([ $RELEASE = 1 ] && echo ON || echo OFF) ${FLAG_ARGS[@]+"${FLAG_ARGS[@]}"} -G Ninja -DCMAKE_MAKE_PROGRAM=$CM/ninja \
    -DCMAKE_TOOLCHAIN_FILE=$QT/android_arm64_v8a/lib/cmake/Qt6/qt.toolchain.cmake \
    -DCMAKE_BUILD_TYPE=Release -DQT_HOST_PATH=$QT/macos -DANDROID_SDK_ROOT=$SDK -DANDROID_NDK_ROOT=$NDK \
    -DANDROID_DEPS=$DEPS/arm64 -DDUOTONE_ANDROID_OPENSSL="$OPENSSL_OUT" -DENABLE_GDBSTUB=OFF -DENABLE_JIT=ON -DENABLE_LTO_RELEASE=OFF -Wno-dev >/dev/null
JAVA_HOME=$JDK ORG_GRADLE_PROJECT_androidCompileSdkVersion=$PLATFORM cmake --build "$B"
BT=$(ls -d "$SDK"/build-tools/* | tail -1)
KS=$HOME/.android/debug.keystore
[ -f "$KS" ] || "$JDK/bin/keytool" -genkeypair -keystore "$KS" -storepass android -alias androiddebugkey \
    -keypass android -keyalg RSA -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
SIGN=(--ks "$KS" --ks-pass pass:android --key-pass pass:android)
RKS=${DUOTONE_ANDROID_KEYSTORE:-$HOME/.duotone/android-release.keystore}
RPASS=${DUOTONE_ANDROID_KEYSTORE_PASS_FILE:-$HOME/.duotone/android-release.pass}
if [ $RELEASE = 1 ] && [ -f "$RKS" ]; then
    [ -f "$RPASS" ] || { echo "error: $RKS needs its password file $RPASS" >&2; exit 1; }
    SIGN=(--ks "$RKS" --ks-key-alias "${DUOTONE_ANDROID_KEY_ALIAS:-duotone}" --ks-pass "file:$RPASS")   # (no --key-pass: apksigner reads one line per use of a file, and tries the store password for the key)
    echo "signing with the release keystore ($(basename "$RKS"))"
elif [ $RELEASE = 1 ]; then
    echo "WARNING: no release keystore ($RKS): the player's APK is signed with the DEBUG key (a trial, never for players)" >&2
fi
APK=$ROOT/build/Duotone.apk
[ $RELEASE = 1 ] && APK=$ROOT/build/Duotone-release.apk
[ "$PKG" != com.duotone.melonds ] && APK=$ROOT/build/Duotone.$PKG.apk
mkdir -p "$ROOT/build"
"$BT/zipalign" -f 4 "$B"/src/frontend/qt_sdl/android-build/build/outputs/apk/release/*-unsigned.apk "$APK.tmp"
JAVA_HOME=$JDK "$BT/apksigner" sign "${SIGN[@]}" --out "$APK" "$APK.tmp"
rm -f "$APK.tmp" "$APK.idsig"
# nothing made from a ROM in it (the list of the APK's files against the bundle rules)
"$ROOT/.venv/bin/python" "$ROOT/tools/release/check.py" apk "$APK" $([ $RELEASE = 1 ] && echo --release)
echo "Built $APK"

# 5. Install (only when asked); --dev-push also copies this Mac's game and its files (the developer's
# own phone: faster than the app's first start; never for anyone else's device)
if [ $INSTALL = 0 ]; then
    echo "Install it with --install (connected device or emulator), or copy $APK yourself"
elif "$ADB" get-state >/dev/null 2>&1; then
    "$ADB" install -r "$APK" | tail -1
    if [ $DEVPUSH = 1 ]; then
        D=/sdcard/Android/data/$PKG/files
        # the app must create its folders itself (adb-made folders are unreadable to it): start
        # it once and wait for them
        "$ADB" shell am start -n $PKG/com.duotone.melonds.DuotoneActivity >/dev/null 2>&1 || true
        for i in $(seq 1 30); do "$ADB" shell ls "$D/build/kyurem/gltf" >/dev/null 2>&1 && break; sleep 1; done
        "$ADB" shell am force-stop $PKG
        for f in build/Duotone.nds build/battle_data.tsv; do [ -f "$f" ] && "$ADB" push "$f" "$D/build/" | tail -1; done
        [ -d build/icons ] && "$ADB" push build/icons/. "$D/build/icons/" | tail -1
        [ -d build/item_icons ] && "$ADB" push build/item_icons/. "$D/build/item_icons/" | tail -1
        [ -d build/type_icons ] && "$ADB" push build/type_icons/. "$D/build/type_icons/" | tail -1
        [ -d build/kyurem/gltf ] && "$ADB" push build/kyurem/gltf/. "$D/build/kyurem/gltf/" | tail -1
        echo "Copied this Mac's game files to $D (your save stays on the device)"
    fi
else
    echo "No Android device connected (or several: set ANDROID_SERIAL): install $APK yourself"
fi
