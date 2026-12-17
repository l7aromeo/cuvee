# The WMV and WMA decoder plugin

CrossOver's Wine plays a game's videos and sounds through GStreamer, loaded by
Wine's `winegstreamer.so`. CrossOver ships no decoder for WMV video or WMA
sound, so games using them show nothing or stay silent. Cuvee builds one:
gst-libav with an FFmpeg that holds only the WMV1, WMV2, WMV3, VC-1, WMA1,
WMA2, WMA Pro, WMA Lossless and WMA Voice decoders, as one
`libgstlibav.dylib` with a part for each processor. The engine puts it in
Cuvee's own folder and points the runner's GStreamer at it; nothing goes
inside CrossOver's app.

`just gst-plugin` builds it with `build.sh` and checks it with `check.sh`.

## Why it is built this way

- **One file serves every runner and both processors.** The loader takes
  the part for the process it loads into. The plugin names no
  GStreamer or GLib library and has no run path: it is linked with
  `-undefined dynamic_lookup`, so its calls bind to the copies
  `winegstreamer.so` has already loaded, wherever the runner keeps them.
  GStreamer scans plugins inside the Wine process, as CrossOver ships no
  plugin scanner, so they are always there.
- **A missing function makes GStreamer skip it, not crash.** It is linked
  with `-bind_at_load` and without chained fixups, so every symbol is bound
  when it is loaded, and a symbol the process lacks fails the load.
  `check.sh` holds every symbol it uses to libSystem and the libraries
  `winegstreamer.so` loads. `pbutils-stub.c` stands in for the one function
  of another library that gst-libav calls, for a decoder left out.
- **It loads in the GStreamer of every supported runner.** It is built
  against GStreamer 1.24 and GLib 2.78 headers, the oldest a supported
  runner carries: GStreamer loads a plugin built for its own or an older
  minor version, and newer GLib headers make the plugin call functions 2.78
  lacks. GLib, GStreamer and gst-plugins-base are built only for those
  headers; none of their code ships.
- **It carries Cuvee's own install name** (`install-name.txt`). Nothing
  loads it by that name; it is how the engine tells its build from any other
  gst-libav someone put at the same place, which it leaves alone.
- **Only the plugin's descriptor is exported**, so nothing else in Wine can
  bind to the FFmpeg inside it.
- **LGPL only.** FFmpeg is configured without its GPL, version 3 and
  non-free parts, and the build fails if it ever is. Each release that
  carries the plugin attaches its source and this folder
  (`just gst-plugin-sources`), and `THIRD_PARTY_NOTICES.txt` names both
  components (`notice.txt`).

## Changes to gst-libav

`patches/` holds Cuvee's changes, applied in order:

- `0001-avauddec-drain.patch`: WMA Voice ended every stream in a decode
  error, as the samples the decoder still held at the end were handed to the
  base class as part of a frame that had already been finished.

## Updating

The pins are in `sources.txt`. FFmpeg follows its 7.1 branch: before a
release, `just gst-plugin-advisories` lists the commits on that branch since
the pin that touch a file the plugin is built from; any hit moves the pin to
the newest 7.1 release. After changing a pin, run `just notices`.
