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
DXMT, and patches CrossOver so games do not see `WINELOADER`, launcher
apps keep the bottle's variables, Intel bottles get the CPU features
Rosetta lacks, and its video decoder gives games' own video players a
format they take and plays WMV and WMA. Games on D3DMetal can also have 3x and
4x frame generation. On Yaagl it installs and updates DXMT.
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
- **Fill in CPU features Rosetta lacks** in CrossOver's Intel bottles, for
  copy protection that checks the CPU against real hardware.
- **Fix in-game videos** in CrossOver: black MP4 videos in Intel and Arm
  bottles, for games that play their videos with a player of their own, and WMV
  videos and sound that don't play.
- **Keep more compiled shaders** in CrossOver, so a game with many of them does
  not compile the same ones again on every launch.
- **Fix ray tracing crashes** in CrossOver, for games that Apple's D3DMetal
  stops as soon as ray tracing is on.
- **Generate more frames** in CrossOver: 3x and 4x, where games with DLSS Frame
  Generation offer only 2x on D3DMetal.
- **Show what games are told**, layer by layer, for each runner and bottle,
  with what is left to do.

- **Each runner has its own page.** Changes are queued and applied
  together; one queued for a running runner waits until it quits.
- **The window follows the Mac.** A runner opened or quit, a bottle added or
  removed, or files changed by another tool show without Check Again.
- **Every change can be put back.** Cuvee keeps each original it replaces
  and restores it only onto the build it came from.
- **It never overwrites a kept file it does not recognise**, which may be
  another build's original: patching refuses and names it.
- **One exception:** a DXMT folder another tool built and signed is replaced
  without being kept, since the vendor's files were already gone. The Log
  says so.

## How each part works

### A part and its switch

Each part of a runner's page is a switch. On means that Cuvee's change is on
the disk, or goes there with the next Apply; off means the runner's own
files. Turning a switch back takes back what it queued.

- Where the change is from an earlier version, only partly there or not
  signed, the switch reads on and a button beside it puts that right.
- Picking another version, build or card queues it, with *Undo* beside it.
- A part that is whole can be done again from scratch: its ⓘ has the button.

### Turning everything on

The switch at the top of a runner's page turns on everything below it: GPU
identity, the Fixes and features switches, the Game Porting Toolkit, DXMT
and the bottles. A line under it names the parts.

- It queues what you could turn on by hand, so nothing changes until Apply.
  What is there from an earlier version is updated.
- It never changes the card, a version or a setting you picked, and never
  goes back to an older version. What is greyed out stays as it is.
- It reads on once nothing that can be on is off or from an earlier version.
- Signed out of Apple, it says that the Game Porting Toolkit needs a sign-in.
  What signing in makes possible, such as multi frame generation, is then
  queued too.
- Turning it off takes back what is queued on the page. With everything
  applied, it queues *Put everything back* instead, one change for the next
  Apply. Review names what that takes out, and nothing else on the page can
  be changed until then. A bottle keeps its files while another CrossOver has
  Cuvee's GPTK or DXMT.

### GPU identity

D3DMetal and DXMT present the Apple GPU to a game as an NVIDIA card, but
only through DXGI and NVAPI. Wine still says the GPU is Apple's: in the
device list, in `EnumDisplayDevices` and in WMI (`Win32_VideoController`).
A game that asks there finds no NVIDIA card and hides features such as DLSS.

- Cuvee patches Wine (`winemac.so`, `win32u.so`) and the settings of each
  bottle that uses D3DMetal or DXMT, so every layer reports the card picked
  on the runner's page, driver 999.99.
- A bottle whose graphics backend is Auto, DXVK or WineD3D takes no card from
  its settings, and a CrossOver without Arm Wine can't run an Arm bottle.
  Cuvee leaves both out, and the Log says so.
- The card is the GeForce RTX 4090 unless the RTX 5090, 4070 or 4080 is
  picked. A runner with no pick whose Wine already reports one of them, from
  Cuvee or an earlier tool Cuvee recognises, keeps it.
- Every CrossOver runs the same bottles, so they get the card only while
  every CrossOver reports the same one.
- CrossOver Preview 27 runs Arm bottles beside Intel ones, each with its own
  Wine. Cuvee patches both, and a bottle's row says which kind it is.
- A CrossOver without Arm Wine, such as 26.3, leaves Arm bottles off its
  page, and one line under its bottles names them.
- On Yaagl, DXMT's settings (`dxmt.conf`) and its NVIDIA mode are set too.
  Each Yaagl edition, such as Yaagl OS or Yaagl ZZZ OS, has its own page.

### Game Porting Toolkit

- Downloaded from Apple with your own Apple Account and installed into
  CrossOver. The picker offers Apple's five newest versions from 3.0 on,
  betas included, and starts on the newest.
- Each D3DMetal bottle gets GPTK's `nvapi64.dll` and `nvngx.dll`. On macOS 26
  or later DLSS is turned on as CrossOver's own setting does it:
  `D3DM_ENABLE_METALFX=1` and `DXMT_ENABLE_NVEXT=1`, where the bottle sets
  none. Without it D3DMetal reports an AMD card.
- D3DMetal keeps a list of games that get the Apple GPU while DLSS is off.
  Cuvee leaves the list alone and names those games in the Log; with DLSS on
  and the bottle's card applied, they are told the card like every game.
- Turned on from a CrossOver's page, a bottle takes that CrossOver's GPTK.
- From 4.0 beta 4, D3DMetal holds Intel and Arm code; both are given the
  card.
- Arm bottles get GPTK's Arm DLLs where their CrossOver's Arm Wine loads
  D3DMetal, with Apple's CrossArchitecture beside it. Turning GPTK off
  puts back CrossOver's own copy of both.
- Elsewhere D3DMetal does not run in Arm bottles, as CrossOver's Graphics
  menu shows, so GPTK leaves them alone.

### DXMT

- A [DXMT](https://github.com/3Shain/dxmt) release, or a recent build of its
  main branch, installed into CrossOver or Yaagl. The picker starts on the
  newest release, or on Choose a build while the runner holds a build DXMT
  no longer lists.
- A release newer than the newest offered, without an archive Cuvee can
  take, is named in the Log, with why.
- Its NVAPI is made to report the runner's card. When it cannot be, the
  install reads "Partly done" and says why.
- The x86_64 and 32-bit files go in, and on a CrossOver that runs Arm
  bottles the Arm files too. The picker marks a build without them "Intel
  only"; it leaves Arm bottles on CrossOver's own DXMT, which still works,
  and each Arm bottle's row says so.
- Direct3D 12 is optional, on CrossOver only. DXMT builds it for Intel
  bottles, so Arm bottles get none; the runner's page says so.
- Each DXMT bottle gets DXMT's `nvapi64.dll` and `nvngx.dll`, and
  `DXMT_ENABLE_NVEXT=1` where it sets none: games see no NVAPI without it.
- Each CrossOver's page shows the shared bottles as that CrossOver runs
  them. Turned on from a page, a bottle takes that CrossOver's DXMT, even
  with no new build.
- Older DXMT builds, such as CrossOver 26's, have an NVAPI that names no
  card. Installing Cuvee's DXMT replaces it.

### What games are told

- Each runner and bottle shows the card and driver that Wine's device list,
  DXGI and NVAPI tell games, each driver written as NVIDIA writes it.
- When every layer tells the picked card, it says so: "Games are told RTX
  4090". Otherwise "Left to do" lists each layer that tells something else,
  such as the Apple GPU, an old driver or no card, with a Queue button per fix.
- A layer each bottle decides for itself, such as DXGI on CrossOver, is
  marked "per bottle". A bottle whose only fix is on its runner points there.
- A DXMT NVAPI Cuvee cannot patch is still read: the page names its card and
  offers to pick that card or install another DXMT build.
- Where a CrossOver's Intel and Arm files tell games different things, each
  gets its own reading, named for whose bottles it is.
- In the sidebar, a runner as it shipped keeps a grey dot, "Not changed by
  Cuvee", though its games are told the Apple GPU.

### Fixes and features

CrossOver only. Seven switches in the Fixes and features row, below GPU
identity, each with its own badge and status line. Each turns on and off on
its own; turning one off and applying takes only its own changes out, and a
file no switch changes any more is CrossOver's own again.

A switch reads on while any of its patch is in place, since games use what
is there. Its badge says how that stands: *Patched*, or *Earlier version*
for a patch an earlier Cuvee wrote, *Partly patched* or *Not signed*. In
those three a button beside the badge, Update, Finish or Sign Again, queues
putting it right for the next Apply. Turning the switch off takes the patch
out, whichever it is.

Chips under each switch say what it reaches on the CrossOver shown: "Intel
bottle" and "Arm bottle" for each kind of bottle it changes something for,
and "D3DMetal" or "DXMT" when it helps games on that layer alone. They come
from what Cuvee reads on disk, so a CrossOver without Arm Wine, such as
26.3, shows no "Arm bottle". A file Cuvee leaves as shipped reaches
nothing, and a switch Cuvee does not support there shows no chips.

- *Hide WINELOADER from games.* Some games read Wine's `WINELOADER` variable
  as a sign of Wine and turn NVIDIA features off: Horizon Forbidden West then
  offers no DLSS Frame Generation.
  - The switch renames the variable in Wine's `ntdll.so` and each
    `dbghelp.dll`, and has CrossOver's launcher (`bin/wine`) remove it.
  - Where only some of the files hide it, it reads *Partly patched*. It is
    off on a build Cuvee does not know.
- *Start launcher apps with the bottle's variables.* A game double-clicked
  in CrossOver, or opened from `~/Applications/CrossOver`, starts through a
  launcher app without the bottle's variables. A setting read at start, such
  as `ROSETTA_ADVERTISE_AVX`, is lost. Run with Options and Run Command are
  not affected.
  - The switch adds a block to `bin/wine` that starts the launcher app again,
    once, with all of the bottle's variables. It works in Intel and Arm
    bottles alike.
  - Metal reads its `MTL_` settings once, as the launcher app starts, so
    they are passed too, the HUD's (`MTL_HUD_`) and frame capture's
    (`MTL_CAPTURE_ENABLED`) included. Metal's HUD and frame capture in a
    launcher start need this switch.
  - With either of those on, Metal opens the app's shader cache as it
    starts, before Cuvee's library can raise its limit. So while Keep more
    compiled shaders is on, the block sets the cache's folder aside first:
    it renames Metal's folder for that app in your cache folder, leaves an
    empty file in its place, and the library puts the folder back once the
    limit is in place, seconds later. Until then Metal compiles without its
    cache. If the app cannot be started again, the block puts the folder
    back itself, and turning either switch off puts back any left aside.
  - It is off on a launcher without the line the block goes after.
  - A launcher Cuvee 0.3.0 patched, whose block missed Arm bottles' launcher
    apps, or 0.4.0 patched, whose block let the HUD open the cache with
    Metal's limit, reads *Earlier version*. Update writes the current block.
- *Fill in CPU features Rosetta lacks.* Rosetta does not announce some CPU
  features it has, stops a program at a few instructions a real CPU runs,
  reports some faults differently and never fires hardware breakpoints.
  Copy protection that checks the CPU then refuses to start or crashes.
  - The switch adds a load command for Cuvee's library to CrossOver's Intel
    `ntdll.so` and puts the library beside it. The library announces
    CLFLUSHOPT, PREFETCHW, CLWB and RDPID, runs the instructions Rosetta
    lacks, RDSEED and SERIALIZE among them, reports faults as Windows does
    and makes hardware breakpoints fire.
  - It does not announce RDSEED and SERIALIZE, so a program keeps to RDRAND
    and CPUID, which never stop. Nor does it announce fast `REP MOVSB` (ERMS
    and FSRM): Rosetta runs it, but slower than the copy a program picks
    otherwise.
  - Each instruction it runs costs about 18 µs, and a breakpoint makes the
    code on its page slow. Arm bottles are not affected.
  - It is off on an `ntdll.so` with no room for the load command. Turning it
    off takes its changes out of `ntdll.so`, keeping what the other switches
    changed there, and removes the library unless another switch uses it.
- *Fix in-game videos.* Some games play their videos with a player of
  their own, which hands them to Windows' H.264 decoder. CrossOver's decoder
  does not list NV12, the video format such players need, when it runs on a
  Mac, and says it can give its frames to Direct3D, in a kind of texture
  D3DMetal and DXMT cannot make. The video then stays black. Other games'
  videos or sound are WMV or WMA, which CrossOver has no decoder for.
  - The switch changes CrossOver's `winegstreamer.dll` so the decoder lists
    NV12 and decodes in memory instead of Direct3D, for every Intel and Arm
    bottle of that CrossOver. CrossOver 27's Arm build holds the decoder
    twice, for Arm programs and for Intel ones, and both are changed.
  - Under DXVK and WineD3D that costs one more copy of each frame.
  - It is off when Cuvee does not know the 64-bit Intel build of the DLL.
    Another build Cuvee does not know is left as shipped, and a line under
    the switch names it.
  - It also adds Cuvee's own WMV and WMA decoder, gst-libav with FFmpeg's
    WMV and WMA decoders (`tools/gst-plugin`). One copy, in
    `~/Library/Application Support/Cuvee/GStreamer`, serves every CrossOver
    with the switch on; a line in each one's `bin/wine` has its GStreamer
    look there. A file Cuvee did not write in that place is left alone.
  - Turning it off takes the line out, and the decoder too once no other
    CrossOver's `bin/wine` holds the line. After an update of Cuvee's
    decoder the switch reads *Earlier version* until it is updated too.
- *Keep more compiled shaders.* macOS keeps at most 1 GB of compiled shaders
  for each game. A game that needs more compiles the rest again on every
  launch. The switch raises that limit to 5, 10 or 20 GB for each game in
  that CrossOver's bottles, Intel and Arm.
  - The size is a limit, not space taken up front. A line warns when the
    disk has less free than the size picked.
  - The first launch still compiles everything, and a game that needs less
    than 1 GB gains nothing.
  - The switch adds a load command for Cuvee's library to CrossOver's
    `ntdll.so` and puts the library and its settings beside it. The library
    raises the limit inside the running game; no file of macOS changes.
  - Cuvee looks for the limit in Metal's code each time it reads a
    CrossOver. Where it doesn't find it, the switch is off and says why.
    Where only one kind of bottle can have it, a line names the other.
  - Turning it off brings back macOS's own 1 GB, and Metal cuts larger
    caches down to it.
- *Fix ray tracing crashes.* Some games use opacity micromaps, an NVIDIA
  feature for ray tracing through leaves and fences. Apple's D3DMetal stops
  at them, so the game closes as soon as ray tracing is on. The switch has
  games in that CrossOver's bottles, Intel and Arm, run without them.
  - The picture stays the same, unless a game marks such geometry as solid,
    and ray tracing gets no faster.
  - It needs the D3DMetal of the newest Game Porting Toolkit 4. With an
    older one, or none, the switch is off and says what to install. A Game
    Porting Toolkit install queued in the same Apply lets it turn on: the
    install runs first, and if the D3DMetal it brings can't take the fix,
    the fix is refused, with why, and nothing is written.
  - The switch adds a load command for Cuvee's library to CrossOver's
    `ntdll.so` and puts that library, one for D3DMetal and their settings
    beside it. No file of D3DMetal changes.
  - The library for D3DMetal, which is not open source
    ([Licence](#licence)), works only while a released Cuvee is in the
    Applications folder, the one of all users or your own. Without one,
    games run as without the switch, and a line under it says so.
  - It is off on an `ntdll.so` or a D3DMetal Cuvee does not know. Where only
    one kind of bottle can have it, a line names the other.
- *Multi frame generation.* Games that offer DLSS Frame Generation in a
  D3DMetal bottle offer only 2x. The switch lets them offer 3x and 4x too,
  with every frame between two real ones made by Cuvee's library for
  D3DMetal, at 2x as well.
  - It reaches each D3DMetal bottle of that CrossOver with DLSS turned on in
    CrossOver's settings for it: D3DMetal makes frames between real ones only
    with DLSS on. Bottles that use DXMT or Wine's own Direct3D cannot use it.
  - Games offer 3x and 4x only on an RTX 50 card. With another card picked
    they offer 2x alone, and a line under the switch says to pick the RTX
    5090 for more.
  - Its frames take the Apple GPU longer than D3DMetal's own 2x. A game that
    keeps the GPU busy all the time can show fewer frames at 2x than without
    the switch.
  - *Pace frames to the display*, a switch under it that shows while it is
    on, is on by default. On, every frame, made or real, is shown in order
    on a display refresh of its own, and the game is held back to the
    display's pace rather than running ahead of what the screen can show.
    That pace follows the display while the game runs: a refresh rate
    changed in macOS or on the monitor, and a screen that takes fewer frames
    than its rate, as a MacBook's 120 Hz screen can in Low Power Mode.
    Off, each frame is shown as soon as it is made, as V-Sync off would:
    a little less lag, but motion looks uneven, and since D3DMetal waits
    for the display, games make fewer real frames. A bottle that sets
    `CUVEE_MFG_PACING` to `paced` or `uncapped` itself in its
    `cxbottle.conf` keeps its own choice. Where that goes the other way than
    the switch, a line under it names the bottle.
  - It needs macOS 26 and the D3DMetal of the newest Game Porting Toolkit 4,
    in Intel and Arm bottles alike. As with *Fix ray tracing crashes*, a
    Game Porting Toolkit install queued in the same Apply lets it turn on.
  - After an update of Cuvee brings a new library, it reads *Earlier
    version*: games still use the old one. *Update* puts the new one in
    place.
  - The switch puts the same libraries in place as *Fix ray tracing
    crashes*, but neither needs the other: each has a setting of its own
    beside them, and the libraries stay while any switch uses them. This one
    needs a released Cuvee in the Applications folder too.
  - A bottle that sets `CUVEE_MFG` itself in its `cxbottle.conf` keeps its
    own choice: `1` has it on there, and `0` keeps D3DMetal's own 2x. Where
    that goes the other way than the switch, a line under it names the
    bottle. Nothing in a bottle changes.

## What it changes on your Mac

Cuvee changes files inside software you installed. Read this before using it.

- **Runner files.** It patches binaries in the runner's app bundle and
  re-signs them ad hoc, and replaces its D3DMetal and DXMT folders. The
  runner's own signature no longer covers them.
- **`dbghelp.dll` and `winegstreamer.dll`.** Either Windows DLL, once Cuvee
  changes it, loses CodeWeavers' signature, which no longer matches it.
- **CrossOver's `ntdll.so`** gets a load command for Cuvee's own library,
  which goes beside it with its settings file, `cuvee.conf`, so every Wine
  program of the bottle runs it. The Intel one is `cuvee.dylib`; the Arm one,
  for compiled shaders and D3DMetal only, is `cv`.
- **D3DMetal.** While *Fix ray tracing crashes* or *Multi frame generation*
  is on, a second library, `cuvee-d3dmetal.dylib`, goes beside those. A game
  on D3DMetal then runs it between the game and Apple's D3DMetal, whose own
  files stay as they are.
- **The shader cache.** In a running game the library raises how much Metal
  keeps on disk. The cache itself stays Metal's own file.
- **Metal's cache folder.** While Keep more compiled shaders is on, the
  launcher block renames Metal's cache folder of a launcher app it starts
  again, in your cache folder, and the library puts it back. The cache
  itself stays Metal's own file.
- **CrossOver's launcher** (`bin/wine`) gets one line to hide WINELOADER and
  a block that starts launcher apps again, through `/usr/bin/open`, with the
  bottle's variables. The block reads which variables the app started with.
- **Bottles.** It changes `cxbottle.conf` (the card, `D3DM_ENABLE_METALFX`,
  `DXMT_ENABLE_NVEXT`), adds Cuvee's root certificate to `user.reg`, and puts
  DLLs into `system32`. Turning its row off takes out only what Cuvee added.
- **Restore.** Turning a part off, and *Put everything back*, which the
  switch at the top of a page queues, wait for Apply. *Restore Originals*,
  for the whole page and its bottles, runs at once. All put back what was
  there before Cuvee, never an earlier patch, however often you applied
  since, and each row then says what is back. A bottle keeps Cuvee's files
  while another CrossOver has Cuvee's GPTK or DXMT; its row says which one.
  A part turned off leaves the others as they are: with CrossOver's own GPTK
  back, for one, GPU identity is no longer in its D3DMetal, and What games
  are told lists that as left to do. Cuvee keeps an original once, before
  its first change, and takes a file for one only when it knows it as the
  vendor's: a file Cuvee or another tool changed is never kept. An original
  goes back only onto the build it came from.
- **Signing.** Those DLLs are signed by Cuvee's own certificate chain. Its
  key is made on this Mac when first needed and kept in Cuvee's secrets
  file, sealed with a key that only your Keychain holds, never synced.
  If that key is lost, as after a Keychain reset, the next Apply makes a
  new chain and moves every bottle that trusted the earlier one to it.
- **Unknown files.** Anything it does not recognise exactly is left
  untouched and reported as unsupported.
- **When it waits.** It does not start while the runner, or a Windows
  process of it or of a bottle it would change, is running; while a file it
  needs is not writable or its disk is full; or on a runner never opened.
  It says what is in the way.
- **Leftover processes.** Wine processes of a runner no longer installed
  block nothing. Cuvee lists them with Force Quit, which ends only those,
  after checking each again. A process is listed only when the Wine it runs
  on is deleted or in the Trash, so never a game of one still on the Mac,
  wherever that is.
- **Crash handlers.** A game's crash handler, `crashpad_handler.exe` or
  `UnityCrashHandler64.exe`, can keep running after the game has closed.
  It keeps the game's shader cache locked, so the next launch may compile
  its shaders again, and the runner counts as in use. The runner's page
  names it, with Force Quit, which ends only that handler, after checking
  again that its game is still closed and nothing else holds its cache. A
  handler is named only while no process of its game runs.
- **Anti-cheat** may object to a modified runner or to the GPU it is shown.
  That risk is yours to weigh.
- **Runner updates** bring the runner's own files back. Cuvee then shows it
  as not patched.

Cuvee keeps its files in `~/Library/Application Support/Cuvee`:

- `Originals/<runner>/<version>` and `Bottles/`: the original of each file
  it replaced, kept once for each version of the runner. Where a runner's
  own GPTK or DXMT is another than the one kept for its version number,
  Cuvee leaves it alone rather than lose it. `Installed/`: what it
  installed. `Signing/`: its public certificates.
- `Downloads/`: downloads. The last two GPTK images and DXMT builds stay in
  `Downloads/Kept` for reuse, checked again first; one Cuvee cannot remove
  is named in the Log, to remove by hand. Activity shows their size, with
  Clear Downloads.
- `Licences/gptk.json`: the GPTK builds whose licence you agreed to, each
  by its disk image's SHA-256 and version.
- Activity's Runs, each with its own log, are kept in
  `~/Library/Caches/com.cuvee/Runs.json`: the last 50, each log cut to 1,000
  lines. Clear Runs deletes them. The full Log is gone when Cuvee quits.

Cuvee ships no part of CrossOver, Yaagl, the Game Porting Toolkit or DXMT.

- The Game Porting Toolkit is downloaded from Apple under Apple's terms, with
  the account you sign in with on Apple's page. Cuvee never sees your
  password; it keeps the sign-in cookies in its secrets file, sealed with a
  key that only your Keychain holds. When that file can't be read, Cuvee
  shows you signed out and the Log says why. Signing in again starts a new
  file and keeps the old one beside it; a file from a newer Cuvee is left
  untouched, and the sign-in lasts until Cuvee quits.
- Each GPTK build carries Apple's licence in its disk image. Before the
  first install of a build, Cuvee downloads the image and shows the licence
  with Agree and Cancel. Cancel installs nothing and keeps the image, so
  Apply shows the licence again without a download. Agreeing is kept for
  that build only; another build asks again.
- DXMT's releases come from DXMT's repository, and its recent builds from
  [l7aromeo/dxmt-builds](https://github.com/l7aromeo/dxmt-builds), which
  republishes DXMT's CI builds, so no GitHub sign-in is needed.

## Updates

- Each time Cuvee opens, before its window shows, it installs any newer
  release; none can be skipped. The update and the release list must be
  signed with Cuvee's update key.
- When the check cannot finish, for example offline, Cuvee opens as usual
  and says why. `just run` and `just run-release` builds never check.
- It updates in whatever folder you put it in, but not from the mounted disk
  image: copy it out first. When it cannot update, the bottom of the sidebar
  says why.
- A copy still marked as downloaded runs from a read-only temporary copy.
  Cuvee checks the copy in your folder holds the same code, removes its
  download mark, and opens again from there.
- After each update macOS asks once whether the new version may use the
  key to Cuvee's secrets. Enter your login password and choose Always
  Allow. The first version with the secrets file asks up to twice more,
  once for each Keychain item it moves into the file.
- The question returns with every update, because Cuvee is not signed by a
  developer Apple has identified.

## What it connects to

- `developer.apple.com` and Apple's sign-in pages, to sign in and to list
  and download the Game Porting Toolkit. The sign-in window loads Apple's
  pages only.
- `api.github.com`, `github.com` and `release-assets.githubusercontent.com`,
  to list and download DXMT builds.
- Cuvee's own releases on `github.com`, to check for and download updates.

Nothing else: no analytics and no account of Cuvee's own.

Listing and downloading GPTK and DXMT agree TLS keys with the post-quantum
group X25519MLKEM768 where the server offers it, and with X25519 where it
does not. macOS checks the certificates, so a root you or your organisation
added to the Keychain is trusted. When a firewall or proxy drops the larger
first message, Cuvee connects once more without ML-KEM and says so in the
Log.

## Supported runners

Cuvee finds each place it patches by the code around it, not by a version
number or an address, so it requires no particular version. It has been
tested with:

- CrossOver 26 and CrossOver Preview 27, its Intel and Arm bottles alike.
- Yaagl's Wine.
- GPTK 3 and the GPTK 4 betas 3 and 4.
- DXMT as CrossOver ships it, and the builds Cuvee installs.

A part Cuvee does not recognise is left as it is, and the runner's page says
so in one line, such as "<part>: not supported yet, left as shipped. It
tells games the Apple GPU." The Log has the detail.

CrossOver's launcher holding lines another version of Cuvee wrote, in a
form this version doesn't know, is left as it is too. The switches that edit
it read *Another version's edit* and say how to take the lines out: turn
that switch off in the version of Cuvee that wrote them, or reinstall
CrossOver.

## Requirements

- macOS 15 or later on Apple silicon.
- CrossOver or Yaagl, installed and opened at least once.
- For GPTK, an Apple Account that can sign in to developer.apple.com.
- An internet connection for GPTK, DXMT and updates; patching Wine needs
  none.

## Install

Download `Cuvee-<version>.dmg` from the [latest release](https://github.com/l7aromeo/cuvee/releases/latest),
open it and drag Cuvee onto the Applications folder beside it. Cuvee runs from
any other folder too, but *Fix ray tracing crashes* and *Multi frame
generation* have no effect in games until it is in the Applications folder,
where their library looks for it.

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

The first time, Cuvee shows what it changes on your Mac and what that can cost
you, and goes on once you agree. Until then it reads and changes nothing of
your runners. It asks again only when something in that text changes. *Help >
Cuvee's Terms* shows it any time.

## Remove Cuvee

1. Press *Restore Originals* on each runner's page. Do this first: the
   originals are in Cuvee's own folder.
2. Quit Cuvee and move it from the Applications folder to the Trash.
3. Delete `~/Library/Application Support/Cuvee`. It holds the originals, the
   downloads and your Apple sign-in.

A few small things stay, and you can delete them too: Cuvee's settings in
`~/Library/Preferences/com.cuvee.plist`, folders and files named `com.cuvee` in
`~/Library/Caches`, `~/Library/HTTPStorages` and `~/Library/WebKit`, and in the
Keychain items whose names begin with `com.cuvee`. The key among them only
opened Cuvee's secrets file, which is gone with its folder.

If you deleted the folder before you pressed *Restore Originals*, reinstall
CrossOver: that brings its own files back, and your bottles stay.

## Build from source

You need Xcode 26 or later, a current stable [Rust](https://rustup.rs/) and
[just](https://github.com/casey/just). `just` lists every recipe, and
[CONTRIBUTING.md](CONTRIBUTING.md) has the checks a change must pass. The
library in front of D3DMetal is not built here: the first build downloads it,
finished, from Cuvee's releases
([its README](sidecar/cuvee-d3dmetal/README.md)). It works beside a released
Cuvee only: to use *Fix ray tracing crashes* or *Multi frame generation* with
a build of your own, keep a release in the Applications folder.

- `just sample` opens the app on sample data: a made-up disk in your
  temporary folder, so nothing on your Mac changes. `just sample allStates`
  shows one of every state the window has.
- `just run` opens it on the real engine, which changes your runners and
  bottles when you apply. Its engine is unoptimised and many times slower
  than a release: use it while working on a change.
- `just run-release` builds `build/Cuvee.app` as `just bundle` does, without
  the update key, and opens it on the real engine: use it to judge speed.
- `just bundle` builds `build/Cuvee.app`, signed ad hoc. `just dmg` packs it
  into `build/Cuvee-<version>.dmg` with its SHA-256, and `just check-dmg`
  checks the image against the app.
- `just bundle` and `just dmg` need macOS 26 or later, where Xcode compiles
  the app icon without crashing.

## How it is built

- `crates/cuvee-core`: the engine, plain Rust. All logic lives here.
- `crates/cuvee-ffi`: the engine's Swift-facing surface, through
  [UniFFI](https://mozilla.github.io/uniffi-rs/); `crates/uniffi-bindgen`
  writes the bindings.
- `app`: a Swift package. `Cuvee` is the SwiftUI app, `CuveeKit` its model
  and everything testable without a window, `CuveeBackend` the generated
  bindings.
- `sidecar`: parts of Cuvee that are built elsewhere and go into the app
  finished. `sidecar/cuvee-d3dmetal` says which version of the library in front
  of Apple's D3DMetal that is, and a build downloads the file into it. It is the
  one part that is not open source ([Licence](#licence)).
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
[MIT license](LICENSE-MIT), at your option, except for one file.
`cuvee-d3dmetal.dylib`, the library behind *Fix ray tracing crashes* and *Multi
frame generation*, is not open source: its source is not published. It is free
to use as part of Cuvee, under
[terms of its own](sidecar/cuvee-d3dmetal/LICENSE), which Cuvee shows before
its first use. Only those two switches need it.

The third-party code in a build is listed in
[THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt), which the app carries in
`Contents/Resources`.

Cuvee is an independent project. It is not affiliated with or endorsed by
CodeWeavers, Apple, NVIDIA, the Yaagl project or the DXMT project. CrossOver,
Game Porting Toolkit, GeForce and the other names used here belong to their
owners.
