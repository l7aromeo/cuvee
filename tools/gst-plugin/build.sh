#!/usr/bin/env bash
# Builds the GStreamer plugin that lets Wine's winegstreamer decode WMV and
# WMA: gst-libav with FFmpeg linked in, as libgstlibav.dylib for both
# processors.
# `just gst-plugin` runs it; README.md says what the plugin is and why it is
# built this way.
#
#   build.sh <work folder> <output folder> <minimum macOS, such as 15.0>
#
# The output folder gets libgstlibav.dylib, and what check.sh needs to check
# it. It is rebuilt only when an input of the build changes.
# Downloads are kept in the work folder and checked against sources.txt
# every time.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$1"
out="$2"
min="$3"

# What the output is built from, so a change to a pin, a patch, the stub or
# this script rebuilds it, and one to the documents beside them does not.
key="$(cd "$here" && shasum -a 256 sources.txt build.sh install-name.txt pbutils-stub.c patches/*.patch | shasum -a 256 | cut -d' ' -f1)"
if [ -f "$out/key" ] && [ "$(cat "$out/key")" = "$key" ] \
    && [ -f "$out/libgstlibav.dylib" ]; then
    echo "$out is up to date"
    exit 0
fi

for tool in meson ninja pkg-config nasm; do
    if ! command -v "$tool" > /dev/null; then
        echo "the plugin's build needs $tool: brew install meson ninja pkgconf nasm" >&2
        exit 1
    fi
done
brew_prefix() {
    local prefix
    if ! prefix="$(brew --prefix "$1" 2> /dev/null)" || [ ! -d "$prefix" ]; then
        echo "the plugin's build needs Homebrew's $1: brew install $1" >&2
        exit 1
    fi
    printf '%s' "$prefix"
}
# GStreamer includes libintl.h even with its translations off, and GLib
# needs PCRE2. Neither ships: both are used only to build GLib and GStreamer
# for their headers.
gettext="$(brew_prefix gettext)"
pcre2="$(brew_prefix pcre2)"
sdk="$(xcrun --sdk macosx --show-sdk-path)"
jobs="$(sysctl -n hw.ncpu)"

rm -rf "$work/src" "$work/build" "$work/prefix" "$work/ffmpeg" "$work/pc" "$work/headers" "$out"
mkdir -p "$work/downloads" "$work/src" "$work/build" "$work/pc" "$work/headers" "$out"

# Fetches each tarball unless a copy with the pinned hash is there, and
# refuses one whose hash differs.
while read -r file sha256 address; do
    case "$file" in '' | '#'*) continue ;; esac
    tarball="$work/downloads/$file"
    if [ ! -f "$tarball" ] || ! echo "$sha256  $tarball" | shasum -a 256 -c --status -; then
        curl -fsSL --retry 3 -o "$tarball.part" "$address"
        if ! echo "$sha256  $tarball.part" | shasum -a 256 -c --status -; then
            echo "$file from $address does not have the SHA-256 sources.txt pins" >&2
            rm -f "$tarball.part"
            exit 1
        fi
        mv "$tarball.part" "$tarball"
    fi
    tar -xf "$tarball" -C "$work/src"
done < "$here/sources.txt"

src="$work/src"
prefix="$work/prefix"
glib="$src/glib-2.78.6"
gstreamer="$src/gstreamer-1.24.13"
base="$src/gst-plugins-base-1.24.13"
libav="$src/gst-libav-1.24.13"
ffmpeg="$src/ffmpeg-7.1.6"

# GLib's gdbus-codegen, run during its build, needs Python's distutils,
# which Python 3.12 removed; the system's Python still has it.
cat > "$work/native.ini" <<EOF
[binaries]
python = '/usr/bin/python3'
python3 = '/usr/bin/python3'
EOF
# The system's libffi, which GLib links, has no pkg-config file.
cat > "$work/pc/libffi.pc" <<EOF
Name: libffi
Description: the system's libffi, from the macOS SDK
Version: 3.4.0
Cflags: -I$sdk/usr/include/ffi
Libs: -lffi
EOF

# GLib, GStreamer and gst-plugins-base for this Mac's processor. Their
# headers detect the processor as they are compiled, so one set serves
# both builds of the plugin.
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig:$work/pc:$pcre2/lib/pkgconfig"
export CPPFLAGS="-I$gettext/include"
export LDFLAGS="-L$gettext/lib"
common=(--native-file "$work/native.ini" --prefix="$prefix" --wrap-mode=nodownload -Dbuildtype=release)
meson setup "$work/build/glib" "$glib" "${common[@]}" --force-fallback-for=gvdb \
    -Dtests=false -Dinstalled_tests=false -Dman=false -Dgtk_doc=false -Dnls=disabled -Dselinux=disabled \
    -Dxattr=false -Dlibmount=disabled -Ddtrace=false -Dsystemtap=false -Dsysprof=disabled -Dlibelf=disabled
meson install -C "$work/build/glib"
off=(-Dauto_features=disabled -Dexamples=disabled -Dtests=disabled -Dtools=disabled -Ddoc=disabled
    -Dnls=disabled -Dintrospection=disabled)
# GStreamer's launch-line parser needs a newer bison than macOS has, and
# nothing here parses launch lines.
meson setup "$work/build/gstreamer" "$gstreamer" "${common[@]}" "${off[@]}" -Dbenchmarks=disabled \
    -Dptp-helper=disabled -Dcheck=disabled -Dlibunwind=disabled -Dlibdw=disabled -Dbash-completion=disabled \
    -Dgst_parse=false
meson install -C "$work/build/gstreamer"
meson setup "$work/build/base" "$base" "${common[@]}" "${off[@]}"
meson install -C "$work/build/base"
unset CPPFLAGS LDFLAGS PKG_CONFIG_PATH

# What the plugin may bind to: the functions of the libraries winegstreamer.so
# loads, which check.sh holds the plugin's undefined symbols to.
for library in glib-2.0 gobject-2.0 gstreamer-1.0 gstbase-1.0 gstvideo-1.0 gstaudio-1.0 gsttag-1.0; do
    nm -gUj "$prefix/lib/lib$library.0.dylib"
done | LC_ALL=C sort -u > "$out/loaded-symbols.txt"

# Their pkg-config files with nothing to link: the plugin takes their
# headers, and binds to the copies already in the Wine process.
for file in "$prefix"/lib/pkgconfig/*.pc; do
    sed -E 's/^(Libs(\.private)?|Requires\.private):.*/\1:/' "$file" > "$work/headers/$(basename "$file")"
done

printf '_gst_plugin_libav_get_desc\n' > "$work/exports.txt"

for host in x86_64 aarch64; do
    case "$host" in x86_64) arch=x86_64 ;; aarch64) arch=arm64 ;; esac
    # Empty for the runner's own processor. macOS's bash 3.2, which CI's
    # runners use, takes an empty array as unset under `set -u`, so it is
    # expanded as ${cross[@]+...}.
    cross=()
    if [ "$arch" != "$(uname -m)" ]; then cross=(--enable-cross-compile --target-os=darwin); fi

    # nasm writes no platform into its objects unless told, and the linker
    # warns about each such object.
    cat > "$work/nasm-$arch" <<EOF
#!/bin/sh
exec nasm --before '%pragma macho build_version macos, ${min%%.*}, 0' "\$@"
EOF
    chmod +x "$work/nasm-$arch"

    # FFmpeg with only the WMV, VC-1 and WMA decoders, static, under the
    # LGPL: no --enable-gpl, --enable-version3 or --enable-nonfree. gst-libav
    # needs libavformat and libavfilter to be there, empty as they are.
    built="$work/build/ffmpeg-$arch"
    mkdir -p "$built"
    (
        cd "$built"
        "$ffmpeg/configure" --prefix="$work/ffmpeg/$arch" --arch="$arch" ${cross[@]+"${cross[@]}"} --cc="clang -arch $arch" \
            --x86asmexe="$work/nasm-$arch" \
            --extra-cflags="-mmacosx-version-min=$min" --extra-ldflags="-mmacosx-version-min=$min" \
            --disable-everything --disable-programs --disable-doc --disable-network --disable-autodetect \
            --disable-avdevice --disable-swscale --disable-swresample --disable-postproc --disable-iconv \
            --enable-static --disable-shared --enable-pic \
            --enable-decoder=wmv1,wmv2,wmv3,vc1,wmav1,wmav2,wmapro,wmalossless,wmavoice
        make -j"$jobs"
        make install
    )
    for setting in GPL VERSION3 NONFREE; do
        if ! grep -q "^#define CONFIG_$setting 0$" "$built/config.h"; then
            echo "FFmpeg for $arch was configured with CONFIG_$setting: the plugin must be LGPL 2.1 only" >&2
            exit 1
        fi
    done
    # Every FFmpeg source file and header the build compiled, for
    # `just gst-plugin-advisories`.
    # FFmpeg's build names its source tree `src/`.
    find "$built" -name '*.d' -exec cat {} + | tr ' \\' '\n\n' | sed -nE 's|^src/+||p' \
        | LC_ALL=C sort -u > "$out/ffmpeg-files-$host.txt"

    # gst-libav, with Cuvee's patches, linked so that its GStreamer and GLib
    # calls bind to the libraries already in the process: no library of
    # theirs is named, every symbol is bound when the plugin is loaded, so a
    # missing one fails the load and GStreamer only skips the plugin, and
    # only the plugin's descriptor is exported.
    tree="$work/build/gst-libav-$arch"
    cp -R "$libav" "$tree"
    for patch in "$here"/patches/*.patch; do patch -p1 -d "$tree" < "$patch"; done
    clang -arch "$arch" -mmacosx-version-min="$min" -c "$here/pbutils-stub.c" -o "$work/build/pbutils-stub-$arch.o" \
        $(PKG_CONFIG_LIBDIR="$work/headers" pkg-config --cflags gstreamer-1.0)
    case "$host" in x86_64) family=x86_64 ;; aarch64) family=aarch64 ;; esac
    cat > "$work/cross-$arch.ini" <<EOF
[binaries]
c = 'clang'
pkg-config = 'pkg-config'
python = '/usr/bin/python3'

[properties]
pkg_config_libdir = ['$work/ffmpeg/$arch/lib/pkgconfig', '$work/headers']

[built-in options]
c_args = ['-arch', '$arch', '-mmacosx-version-min=$min']
c_link_args = ['-arch', '$arch', '-mmacosx-version-min=$min', '$work/build/pbutils-stub-$arch.o', '-undefined', 'dynamic_lookup', '-Wl,-bind_at_load', '-Wl,-no_fixup_chains', '-Wl,-exported_symbols_list,$work/exports.txt', '-Wl,-dead_strip', '-Wl,-fatal_warnings']

[host_machine]
system = 'darwin'
cpu_family = '$family'
cpu = '$arch'
endian = 'little'
EOF
    meson setup "$tree/_build" "$tree" --cross-file "$work/cross-$arch.ini" -Dbuildtype=release -Dtests=disabled -Ddoc=disabled
    meson compile -C "$tree/_build"
    cp "$tree/_build/ext/libav/libgstlibav.dylib" "$work/build/libgstlibav-$arch.dylib"
    # Cuvee's own name for it, by which the engine tells its build from any
    # other gst-libav at the same place. Nothing loads it by this name.
    install_name_tool -id "$(cat "$here/install-name.txt")" "$work/build/libgstlibav-$arch.dylib"
    # Local symbols' names are of no use to anyone loading it.
    strip -x "$work/build/libgstlibav-$arch.dylib"
done

# One file for both processors: the loader takes the part for the process
# it loads into, so the engine installs one file and bin/wine needs no
# processor of its own to pick it by.
lipo -create "$work"/build/libgstlibav-{x86_64,arm64}.dylib -output "$out/libgstlibav.dylib"

"$here/check.sh" "$out" "$min"
printf '%s\n' "$key" > "$out/key"
