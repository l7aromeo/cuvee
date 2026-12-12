# Cuvee

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/banner-dark.webp" />
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/banner-light.webp" />
  <img src="assets/brand/banner.webp" alt="Cuvee: a champagne bubble of glass, lit gold from within, beside the name" width="1280" />
</picture>

A macOS app that manages the Game Porting Toolkit and DXMT, and patches the
Wine-based game runners [CrossOver](https://www.codeweavers.com/crossover)
and [Yaagl](https://github.com/yaagl/yet-another-anime-game-launcher). On
CrossOver it installs and updates the Game Porting Toolkit (D3DMetal) and
DXMT, and patches CrossOver so games do not see `WINELOADER` and launcher
apps keep the bottle's variables. On Yaagl it installs and updates DXMT.
On both it can make every layer report the same NVIDIA card, so games
offer features such as DLSS. It changes the runner, never a game.

Get Cuvee from the [latest release](https://github.com/l7aromeo/cuvee/releases/latest): download
`Cuvee-<version>.dmg` and follow [Install](#install). To build it yourself,
see [Build from source](#build-from-source).

<p>
  <img src="https://raw.githubusercontent.com/l7aromeo/cuvee/main/assets/screenshots/before.webp" width="49%" alt="Cuvee's CrossOver page before Apply: not every layer tells RTX 4090 yet, a Left to do list, and five changes queued for CrossOver and two bottles" /><img src="https://raw.githubusercontent.com/l7aromeo/cuvee/main/assets/screenshots/patched.webp" width="49%" alt="The same CrossOver page after Apply: games are told RTX 4090, every part is patched or installed, and both bottles' games are told RTX 4090 too" />
</p>

*Before and after: a CrossOver page with changes queued, and the same page once they are applied.*

## What it is for

- **Install and update the Game Porting Toolkit** (D3DMetal) in CrossOver,
  from Apple, with your own Apple Account.
- **Install and update DXMT** in CrossOver and Yaagl: a release or a recent
  build of its main branch.
- **Give games one NVIDIA card**, if you want: Wine, DXGI and NVAPI all report
  the card you pick, so games offer features such as DLSS.
- **Hide WINELOADER from games** in CrossOver, for games that turn NVIDIA
  features off when they see Wine.
- **Start launcher apps with the bottle's variables** in CrossOver, so a game
  double-clicked in CrossOver keeps settings such as `ROSETTA_ADVERTISE_AVX`.
- **Show what games are told**, layer by layer, for each runner and bottle,
  with what is left to do.

Each runner has its own page; changes are queued and applied together.
The window follows the Mac while it is open: a runner opened or quit, a
bottle created or removed, or a runner's files changed by another tool
show without Check Again, and a change queued for a runner that is running
waits until it quits.

Every change can be put back: Cuvee keeps the original of each file it
replaces and restores it only onto the build it came from. It never writes
over a kept file it does not recognise, which may be another build's
original: patching refuses and names that file. One exception: a
DXMT folder another tool built and signed is replaced without being kept,
because the vendor's files were already gone; the log says so.

## How each part works

### GPU identity

A graphics backend such as D3DMetal or DXMT presents the Apple GPU to a game
as an NVIDIA card, but only through DXGI and NVAPI. Wine itself still tells
Windows that the GPU is Apple's: in the device list, in `EnumDisplayDevices`
and in WMI (`Win32_VideoController`). A game that asks there concludes that
no NVIDIA card is present and hides features such as DLSS.

Wine (`winemac.so`, `win32u.so`) reports an NVIDIA card,
and each bottle's settings give D3DMetal or DXMT the same one. Each
runner reports the card picked on its page, with driver 999.99: the
GeForce RTX 4090 unless the RTX 5090, 4070 or 4080 is picked. A runner
with no pick whose Wine is already patched as one of them, by Cuvee or
by an earlier tool Cuvee recognises, keeps it. Bottles are shared by
every CrossOver, so they get the card only while every CrossOver reports
the same one. CrossOver Preview 27 runs Arm bottles beside Intel ones,
each with its own Wine; Cuvee patches both, and a bottle's row says which
kind it is. On Yaagl, DXMT's settings (`dxmt.conf`) and its NVIDIA
mode are set too. Each Yaagl edition, such as Yaagl OS or Yaagl ZZZ OS,
has its own Wine and its own page.

### Game Porting Toolkit

Apple's Game Porting Toolkit (D3DMetal), downloaded
from Apple with your own Apple Account and installed into CrossOver. The
picker offers Apple's five newest versions from 3.0 on, betas included,
and starts on the newest. Each D3DMetal bottle gets GPTK's `nvapi64.dll`
and `nvngx.dll`, and DLSS turned on as CrossOver's own setting does it
(`D3DM_ENABLE_METALFX=1` and `DXMT_ENABLE_NVEXT=1`, each where it sets
none) on macOS 26 or later. Without that switch D3DMetal reports an AMD
card. D3DMetal keeps its own list of games that get the Apple GPU while
DLSS is off; Cuvee leaves that list as it is and names those games in
the Log. With DLSS on and the bottle's card applied, they are told the
card like every other game. A bottle ticked on a CrossOver's page takes
that CrossOver's GPTK, as with DXMT below. D3DMetal does not run in Arm
bottles, as CrossOver's own Graphics menu shows, so GPTK leaves them
alone.

### DXMT

A [DXMT](https://github.com/3Shain/dxmt) release, or a
recent build of its main branch, installed into CrossOver or Yaagl with an
NVAPI that reports the runner's card. When a build's NVAPI cannot be made
to report the picked card, the install reads "Partly done" and says why.
The picker starts on the newest release, or on Choose a build while the
runner holds a build DXMT no longer lists. A release newer than the newest
one offered, without an archive Cuvee can take, is named in the Log, with
why. The x86_64 and 32-bit builds are installed, and on a CrossOver that
runs Arm bottles the build's Arm files too, each NVAPI made to report the
card. A build without Arm files leaves Arm bottles on CrossOver's own
DXMT, which still works; the runner's page and each Arm bottle's row say
so, and installing a build that has Arm files gives them Cuvee's. Recent
builds have Arm files where DXMT's CI built them; on a CrossOver that runs
Arm bottles, the picker marks one without them "Intel only", and the Log
says why. Direct3D 12 is optional, and on CrossOver only; DXMT builds it
for Intel bottles, so Arm bottles get none, and the runner's page says so. Each DXMT bottle gets DXMT's `nvapi64.dll` and
`nvngx.dll`, and `DXMT_ENABLE_NVEXT=1` where it sets none, since games see
no NVAPI without it. Every CrossOver runs the same bottles, so each
CrossOver's page shows them as that CrossOver runs them, and a bottle
ticked on a page takes that CrossOver's DXMT, even one it already has with
no new build. Older DXMT builds, such as the one
CrossOver 26 ships, have an NVAPI that names no card; installing Cuvee's
DXMT replaces it.

### What games are told

Each runner and bottle shows, layer by layer, the
card and driver that Wine's device list, DXGI and NVAPI tell games, each
driver written as NVIDIA writes it. When every layer tells the picked card
it says so, as in "Games are told RTX 4090". Otherwise "Left to do" lists
each layer that tells something else, such as the Apple GPU, an old driver
or no card at all, with one Queue button for each distinct fix. A layer
each bottle decides for itself, such as DXGI on CrossOver, is marked "per
bottle". A bottle whose only fix is on its runner points up to the
runner's section. A DXMT build whose NVAPI Cuvee cannot patch is still
read: the page says which card it names and offers to pick that card or
install another DXMT build. Where a CrossOver's Intel and Arm files tell
games different things, each gets its own reading, named for whose
bottles it is. In the sidebar, a runner as it shipped keeps a
grey dot, "Not changed by Cuvee", though its games are told the Apple GPU;
its page still lists what is left to do.

### Game compatibility

On a CrossOver's page, the Game compatibility
row, right below GPU identity, has two switches, each with its own badge
and its own line saying what is queued, how the last run ended or why it
cannot be turned. Each turns on and off without touching the other.
Turning one off and applying puts CrossOver's own files back, as Restore
Originals does. CrossOver only.
- *Hide WINELOADER from games.* Wine tells every Windows program where its
  loader is, in a variable named `WINELOADER`, and some games read it as
  a sign of Wine and turn NVIDIA features off: Horizon Forbidden West
  then offers no DLSS Frame Generation. The switch renames the variable
  in Wine's `ntdll.so` and in each `dbghelp.dll`, and has CrossOver's
  launcher (`bin/wine`) remove it before Wine starts. It reads on only
  when every file hides it, and is off on a build Cuvee does not know.
- *Start launcher apps with the bottle's variables.* A game
  double-clicked in CrossOver, or opened from its app in
  `~/Applications/CrossOver`, starts through that launcher app, which
  started without the bottle's variables, so a setting read only when a
  program starts, such as `ROSETTA_ADVERTISE_AVX`, is lost; Run with
  Options and Run Command are not affected. The switch adds a block to
  `bin/wine` that starts the launcher app again with all of the bottle's
  variables, once, when it lacks any of them or holds another value. It
  is off on a launcher without the line the block goes after.

## What it changes on your Mac

Cuvee changes files inside software you installed. Read this before using
it.

- It replaces bytes in binaries inside the runner's app bundle and re-signs
  them ad hoc, and it replaces the runner's D3DMetal and DXMT folders. The
  runner's own code signature no longer covers those files. A Windows
  `dbghelp.dll` Cuvee changes is left without CodeWeavers' signature, which
  no longer matches it. CrossOver's launcher script gets one line to hide
  WINELOADER, and a block to start launcher apps with the bottle's
  variables; when that block starts a launcher app again, it runs
  `/usr/bin/open` with the bottle's variables, and reads which variables
  the running launcher app started with.
- In a CrossOver bottle it changes `cxbottle.conf` (the card the backend
  reports, `D3DM_ENABLE_METALFX` and `DXMT_ENABLE_NVEXT`), adds Cuvee's own root certificate to
  the trusted roots in `user.reg`, and puts DLLs into `system32`. Restore
  takes out only what Cuvee added.
- The DLLs it puts into bottles are signed by Cuvee's own certificate
  chain, which the bottle trusts through that root. The signing key is made
  on this Mac the first time it is needed and kept in your Keychain, for
  this Mac only; it is never synced or written to a file.
- It refuses to guess. A binary or folder it does not recognise exactly is
  left untouched and reported as unsupported.
- It does not start while the runner is open, while a Windows process of
  the runner or of a bottle it would change is running, while a file it
  needs is not writable or its disk has no room, or on a runner that was
  downloaded and never opened. The refusal names what is in the way.
- A Wine process left by a runner that is no longer installed blocks
  nothing, but Cuvee lists it, with a Force Quit button. That ends only the
  processes listed, after checking again that each is still such a
  leftover.
- A game with anti-cheat may object to a modified runner or to the GPU it is
  shown. That risk is yours to weigh.
- Updating the runner brings its own files back. Cuvee then shows the runner
  as not patched.

Cuvee keeps what it needs in `~/Library/Application Support/Cuvee`: the
originals under `Originals/<runner>/<version>`, each bottle's under
`Bottles/`, a record of what it installed under `Installed/`, its public
certificates under `Signing/`, and its downloads under `Downloads/`. The
last two GPTK images and DXMT builds stay in `Downloads/Kept`, so installing
one again downloads nothing; each is checked again as a fresh download is
before it is used. Activity shows the space they take, with Clear Downloads.
Activity's Runs, each with the lines of its own log, are kept for the
next launch in `~/Library/Caches/com.cuvee/Runs.json`: the last 50 runs,
each log cut to 1,000 lines, keeping its start and end. Clear Runs deletes
them. The full Log stays in memory only and is gone when Cuvee quits.

Cuvee ships no part of CrossOver, Yaagl, the Game Porting Toolkit or DXMT.
The Game Porting Toolkit is downloaded from Apple under Apple's terms, with
the account you sign in with on Apple's own page. Cuvee never sees your
Apple ID password; it keeps the sign-in cookies in your Keychain. DXMT's
releases come from DXMT's own repository; its recent builds come from
[l7aromeo/dxmt-builds](https://github.com/l7aromeo/dxmt-builds), which
republishes the builds DXMT's CI makes, so no GitHub sign-in is needed.

## Updates

Each time Cuvee opens, before its window shows anything else, it checks for
a newer release and installs it; there is no way to skip one. An update is
installed only if it carries a signature from Cuvee's update key, and the
list of releases must be signed too. When the check cannot finish, for
example offline, Cuvee opens as usual and says why. The app `just run`
starts carries no update key and does not check, and neither does the one
`just run-release` opens.

Cuvee updates itself in whatever folder you put it in. A copy that still
carries the mark of its download is run by macOS from a temporary, read-only
copy, where no update can be installed. Cuvee then checks that the copy in
your folder holds exactly the code that is running, removes the download
mark from that copy only, and opens again from there, before its window
shows. It cannot update while it runs from the mounted disk image: copy it
out of the disk image first. If it cannot update where it is, the window
opens as usual and says why at the bottom of the sidebar.

After each update, macOS asks whether the new version may use what Cuvee
kept in your Keychain, once for each item: the Apple sign-in, and the key
that signs the DLLs it puts into bottles, the next time it signs one. Enter
your login password and choose Always Allow, which covers that version. The
question comes back with the next update, because Cuvee is not signed by a
developer Apple has identified.

## What it connects to

- `developer.apple.com` and Apple's sign-in pages, to sign in and to list
  and download the Game Porting Toolkit. The sign-in window loads Apple's
  pages only.
- `api.github.com`, `github.com` and `release-assets.githubusercontent.com`,
  to list and download DXMT builds.
- Cuvee's own releases on `github.com`, to check for and download updates.

Nothing else: no analytics and no account of Cuvee's own.

## Supported runners

Cuvee finds each place it patches by the code around it, not by a version
number or an address, so it requires no particular version. It has been
tested with:

- CrossOver 26 and CrossOver Preview 27, its Intel and Arm bottles alike.
- Yaagl's Wine.
- GPTK 3 and the GPTK 4 beta.
- DXMT as CrossOver ships it, and the builds Cuvee installs.

A part Cuvee does not recognise is left as it is, and the runner's page says
so in one line, such as "<part>: not supported yet, left as shipped. It
tells games the Apple GPU." The second sentence names what the part tells
games, and is left out when Cuvee could not read it or Left to do already
says it. For the NVAPI of a DXMT build Cuvee installed, the first sentence
reads "DXMT's NVAPI: not supported yet, installed as DXMT ships it." The Log
has the detail.

## Requirements

- macOS 15 or later on Apple silicon.
- CrossOver or Yaagl, installed and opened at least once.
- For GPTK, an Apple Account that can sign in to developer.apple.com.
- An internet connection for GPTK, DXMT and updates; patching Wine needs
  none.

## Install

Download `Cuvee-<version>.dmg` from the [latest release](https://github.com/l7aromeo/cuvee/releases/latest),
open it and drag Cuvee onto the Applications folder beside it, or into any
other folder.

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
just sample
```

opens the app on sample data: the engine on a made-up disk in your
temporary folder, so no runner or bottle on your Mac changes;
`just sample allStates` shows one of every state the window has.
`just run` opens it on the real engine, which changes your runners and
bottles when you apply. Its engine is built unoptimised and
reads runners and bottles many times slower than a release, so
`just run-release` builds `build/Cuvee.app` as `just bundle` does, without
the update key, and opens it on the real engine. Use `just run` while
working on a change, and `just run-release` to judge how fast it is.

`just bundle` builds `build/Cuvee.app`, signed ad hoc, and `just dmg` packs
it into `build/Cuvee-<version>.dmg` with its SHA-256 beside it;
`just check-dmg` checks the image against the app. Both need macOS 26 or
later, where Xcode compiles the app icon without crashing.

`just` lists every recipe. [CONTRIBUTING.md](CONTRIBUTING.md) has the checks
a change must pass.

## How it is built

- `crates/cuvee-core`: the engine, plain Rust. All logic lives here.
- `crates/cuvee-ffi`: the engine's Swift-facing surface, through
  [UniFFI](https://mozilla.github.io/uniffi-rs/); `crates/uniffi-bindgen`
  writes the bindings.
- `app`: a Swift package. `Cuvee` is the SwiftUI app, `CuveeKit` its model
  and everything testable without a window, `CuveeBackend` the generated
  bindings.
- `crates/xtask`: the repository's chores, such as the changelog and the
  sample disks sample mode reads.
- `tools/brand`: draws the artwork in `assets/brand`.
- `tools/release`: what a release needs besides the code, such as the
  app's entitlements and the licences of the Swift packages.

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
