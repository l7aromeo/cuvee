# Cuvee

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/banner-dark.webp" />
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/banner-light.webp" />
  <img src="assets/brand/banner.webp" alt="Cuvee: a champagne bubble of glass, lit gold from within, beside the name" width="1280" />
</picture>

A macOS app that patches Wine-based game runners so Windows games see the
graphics setup they expect. It works on [CrossOver](https://www.codeweavers.com/crossover)
and [Yaagl](https://github.com/yaagl/yet-another-anime-game-launcher).

> **Status: early development.** Nothing is released, and the app on `main`
> does not patch anything yet. This page describes what is being built; it
> is updated as each part lands.

## What it is for

A graphics backend such as D3DMetal or DXMT presents the Mac's GPU to a game
as an NVIDIA card, but only through DXGI and NVAPI. Wine itself still tells
Windows that the GPU is Apple's: in the device list, in `EnumDisplayDevices`
and in WMI (`Win32_VideoController`). A game that asks there concludes that
no NVIDIA card is present and hides features such as DLSS.

Cuvee makes the three agree, and keeps the runner's graphics components
current:

- **Patch Wine.** The GPU identity Wine reports (`winemac.so`, `win32u.so`),
  and the matching settings of each bottle.
- **Patch GPTK.** Apple's Game Porting Toolkit (D3DMetal), downloaded from
  Apple with your own Apple Developer account and installed into the runner.
- **Patch DXMT.** A [DXMT](https://github.com/3Shain/dxmt) build from its
  GitHub releases or recent builds, installed into the runner.

Every change can be put back: Cuvee keeps the original of each file it
replaces and restores it only onto the build it came from.

## What it changes on your Mac

Cuvee changes files inside software you installed. Read this before using
it.

- It replaces bytes in binaries inside the runner's app bundle and re-signs
  them ad hoc. The runner's own code signature no longer covers those files.
- It refuses to guess. A binary it does not recognise exactly is left
  untouched and reported as unsupported.
- It does not start while the runner is open, and it does not touch a
  runner that was downloaded and never opened.
- A game with anti-cheat may object to a modified runner or to the GPU it is
  shown. That risk is yours to weigh.
- Updating the runner brings its own files back. Cuvee then shows the runner
  as not patched.

Cuvee ships no part of CrossOver, Yaagl, the Game Porting Toolkit or DXMT.
The Game Porting Toolkit is downloaded from Apple under Apple's terms, with
the account you sign in with on Apple's own page. Cuvee never sees your
Apple ID password; it keeps the sign-in cookies in your Keychain.

## Requirements

- macOS 15 or later on Apple silicon.
- CrossOver or Yaagl, installed and opened at least once.

## Install

Open `Cuvee-<version>.dmg` and drag Cuvee onto the Applications folder
beside it.

Cuvee is signed with its own certificate, not by a developer Apple has
identified, so macOS stops it the first time it opens:

1. Open Cuvee. macOS says “Cuvee” Not Opened: Apple could not verify
   “Cuvee” is free of malware that may harm your Mac or compromise your
   privacy. Click Done.
2. Open System Settings → Privacy & Security. Under Security it says
   “Cuvee” was blocked to protect your Mac. Click Open Anyway and confirm
   with your password or Touch ID.
3. Open Cuvee again. If macOS asks once more, choose Open Anyway.

After that it opens like any other app.

## Build from source

You need Xcode 26 or later, a current stable [Rust](https://rustup.rs/) and
[just](https://github.com/casey/just).

```bash
just run
```

`just bundle` builds `build/Cuvee.app`, signed ad hoc, and `just dmg` packs
it into `build/Cuvee-<version>.dmg` with its SHA-256 beside it.

`just` lists every recipe. [CONTRIBUTING.md](CONTRIBUTING.md) has the checks
a change must pass.

## How it is built

- `crates/cuvee-core`: the patching engine, plain Rust. All logic lives
  here.
- `crates/cuvee-ffi`: the engine's Swift-facing surface, through
  [UniFFI](https://mozilla.github.io/uniffi-rs/).
- `app`: the SwiftUI app, a Swift package.

## Contributing

Issues and pull requests are welcome. Start with
[CONTRIBUTING.md](CONTRIBUTING.md); the [Code of Conduct](CODE_OF_CONDUCT.md)
applies to every space of the project. Report a security problem privately,
as [SECURITY.md](SECURITY.md) describes.

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option. The third-party code in a build
is listed in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt), which the app
carries in `Contents/Resources`.

Cuvee is an independent project. It is not affiliated with or endorsed by
CodeWeavers, Apple, NVIDIA, the Yaagl project or the DXMT project. CrossOver,
Game Porting Toolkit, GeForce and the other names used here belong to their
owners.
