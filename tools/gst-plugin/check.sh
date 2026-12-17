#!/usr/bin/env bash
# Checks the plugin build.sh made, for each processor it holds, as the
# engine relies on it:
#
#   check.sh <output folder of build.sh> <minimum macOS, such as 15.0>
#
# - It holds an x86_64 and an arm64 part and nothing else.
# - It names no library but libSystem and has no run path, so one file
#   serves every runner, wherever that runner's GStreamer is.
# - Every other symbol it uses is a function of a library winegstreamer.so
#   loads, and all are bound when it is loaded (no lazy binds), so where one
#   is missing the load fails and GStreamer skips the plugin.
# - It carries Cuvee's install name (install-name.txt), by which the engine
#   tells it from any other gst-libav.
# - It exports only its descriptor, so nothing else in Wine binds to the
#   FFmpeg inside it.
# - It is built for Cuvee's minimum macOS, and fits the size budget.
set -euo pipefail

out="$1"
min="$2"

# The most the plugin may take, both processors' parts together, in bytes:
# 8 MiB. Measured at
# about 4 MB; the budget leaves room for FFmpeg's growth across point
# releases while stopping a build that pulled in far more than the decoders.
budget=$((8 * 1024 * 1024))

sdk="$(xcrun --sdk macosx --show-sdk-path)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# libSystem's functions, from the SDK's text stubs of it and the libraries it
# re-exports.
cat "$sdk/usr/lib/libSystem.B.tbd" "$sdk"/usr/lib/system/*.tbd \
    | grep -oE "_[A-Za-z0-9_\$.]+" | LC_ALL=C sort -u > "$work/libsystem"
LC_ALL=C sort -u "$out/loaded-symbols.txt" "$work/libsystem" > "$work/allowed"

problems=0
fail() {
    echo "$1" >&2
    problems=1
}
universal="$out/libgstlibav.dylib"
if [ ! -f "$universal" ]; then
    echo "$universal is missing" >&2
    exit 1
fi
total="$(stat -f %z "$universal")"
archs="$(lipo -archs "$universal" | tr ' ' '\n' | LC_ALL=C sort | tr '\n' ' ')"
if [ "$archs" != "arm64 x86_64 " ]; then fail "it holds parts for ${archs}rather than arm64 and x86_64"; fi
for host in x86_64 aarch64; do
    case "$host" in x86_64) arch=x86_64 ;; aarch64) arch=arm64 ;; esac
    plugin="$work/$arch.dylib"
    if ! lipo -thin "$arch" "$universal" -output "$plugin" 2>/dev/null; then
        fail "$host: no $arch part"
        continue
    fi
    size="$(stat -f %z "$plugin")"

    # otool -L prints the file, its own name, then the libraries it loads.
    libraries="$(otool -L "$plugin" | tail -n +3 | awk '{ print $1 }')"
    if [ "$libraries" != /usr/lib/libSystem.B.dylib ]; then
        fail "$host: loads $(echo "$libraries" | tr '\n' ' ')rather than libSystem alone"
    fi

    commands="$(otool -l "$plugin")"
    if grep -q 'cmd LC_RPATH' <<< "$commands"; then fail "$host: has a run path"; fi
    if grep -q 'cmd LC_DYLD_CHAINED_FIXUPS' <<< "$commands"; then
        fail "$host: uses chained fixups, which do not bind everything at load"
    fi
    lazy="$(awk '/lazy_bind_size/ { print $2 }' <<< "$commands")"
    if [ "$lazy" != 0 ]; then fail "$host: $lazy bytes of lazy binds, so a missing symbol would fail only when called"; fi
    minos="$(awk '/cmd LC_BUILD_VERSION/ { found = 1 } found && /minos/ { print $2; exit }' <<< "$commands")"
    if [ "$minos" != "$min" ]; then fail "$host: built for macOS $minos, not $min"; fi

    name="$(otool -D "$plugin" | tail -n +2)"
    if [ "$name" != "$(cat "$(dirname "$0")/install-name.txt")" ]; then
        fail "$host: named $name, not Cuvee's name for the plugin"
    fi

    exports="$(nm -gUj "$plugin")"
    if [ "$exports" != _gst_plugin_libav_get_desc ]; then
        fail "$host: exports $(echo "$exports" | tr '\n' ' ')rather than its descriptor alone"
    fi

    nm -uj "$plugin" | LC_ALL=C sort -u > "$work/undefined-$host"
    unknown="$(LC_ALL=C comm -23 "$work/undefined-$host" "$work/allowed")"
    if [ -n "$unknown" ]; then
        fail "$host: uses symbols that neither libSystem nor a library winegstreamer.so loads has: $(echo "$unknown" | tr '\n' ' ')"
    fi
    echo "$host: $size bytes, $(wc -l < "$work/undefined-$host" | tr -d ' ') symbols bound at load from libSystem and winegstreamer.so's libraries, macOS $minos"
done

if [ "$total" -gt "$budget" ]; then fail "the plugin takes $total bytes, over the budget of $budget"; fi
echo "the file: $total bytes of $budget"
exit "$problems"
