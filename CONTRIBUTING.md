# Contributing

Thank you for helping with Cuvee. This page has what every change needs;
[AGENTS.md](AGENTS.md) has the full rules a change is held to. AGENTS.md
itself changes only with the maintainer's approval, given as the
`agents-md-approved` label on the pull request.

## Start with an issue

Open an issue first, describing the problem or the need; the templates ask
for what a fix needs. Then open a pull request that closes it, so the issue
and the change stay linked: its description says `Fixes #N` for a
`type: bug` issue and `Closes #N` for any other, one line per issue it
closes. Security issues are the exception: report those privately, as
below.

An issue goes through these steps:

1. It is filed with the `status: needs triage` label, which the templates
   add.
2. The maintainer triages it, and an accepted issue loses that label.
3. It is assigned to whoever picks it up for work, not before.
4. It is closed by the pull request that says `Fixes #N` or `Closes #N`,
   when that pull request merges.

If you are not a maintainer, wait until a feature request is accepted
before you build it, so the work is not wasted on something that will not
merge. A bug fix or a documentation fix may go to a pull request as soon
as its issue is filed.

## Set up

You need a Mac with:

- Xcode 26 or later: the app's code needs Swift 6.2, although
  `app/Package.swift` declares tools version 6.0;
- [rustup](https://rustup.rs/). `rust-toolchain.toml` has it build with the
  current stable Rust and add both macOS targets, for the libraries Cuvee
  installs inside CrossOver's x86_64 and arm64 Wine (`just cpu-dylib`);
- [just](https://github.com/casey/just), the task runner. `just` alone lists
  every recipe, and the `justfile` is the authority on each;
- [cargo-nextest](https://nexte.st/), which runs the Rust tests
  (`cargo install cargo-nextest --locked`);
- [cargo-machete](https://github.com/bnjbvr/cargo-machete), which finds
  dependencies no code uses (`cargo install cargo-machete --locked`);
- [Periphery](https://github.com/peripheryapp/periphery) 3.8.0, which finds
  Swift declarations nothing uses (`brew install periphery`). 3.8.0 is its
  last open-source release, and CI pins it. It runs on its own and is no
  dependency of the app.

A few more tools are needed only for the checks named beside them:

```bash
cargo install cargo-about --locked    # just notices, just check-notices
cargo install cargo-mutants --locked  # just mutants
brew install muter-mutation-testing/formulae/muter  # just mutants-app
brew install meson ninja pkgconf nasm gettext pcre2  # just gst-plugin, which just run and just bundle need
```

## Try the window

```bash
just sample
```

opens the app on sample data, so no runner or bottle on your Mac changes.
It runs the real engine on a made-up disk: `just sample-disk <scenario>`
builds one in `$TMPDIR/cuvee-tests/sample/<scenario>`, with runners,
bottles, GitHub's answers about DXMT and made-up running processes, and
the engine reads and writes nothing outside it, lists no process of your
Mac and keeps its signing key in memory, never in the Keychain or a
secrets file. Each launch
runs on its own copy of the disk, `<pid>-<scenario>` beside it, so it starts
from the scenario as built whatever an earlier launch applied; a launch
removes the copies of launches that have ended. Add runner and the bottle
picker open on the disk's folders, and a pick off the disk is refused before
the engine reads it. Only what lies outside the Mac is made up in the app
(`SampleWorld`): Apple's GPTK listing, sign-in and downloads, where a GPTK
install writes nothing; macOS refusing App Management; a check of the disk
that fails.

A first word names the scenario, built first, and the rest go to the app;
with none, it is `typical`. `just sample allStates` shows one of every
state the window has, `just sample typical --appearance=light` shows
another in light mode. `just sample-disks` builds every scenario's disk;
`SCENARIOS` in `crates/cuvee-core/src/testing/sample.rs` lists the
scenarios, and `app/Sources/CuveeKit/LaunchArguments.swift` the other
options. The
app refuses an option or a value it does not know, listing what it accepts,
and a scenario whose disk was not built. Try every change to the window
this way. `just run` opens it on the real engine, which changes real
runners and bottles when you apply. Its engine is built unoptimised, which
makes reading runners and bottles many times slower than in a release; `just run-release` builds `build/Cuvee.app`
as `just bundle` does, without the update key, and opens it on the real
engine. Use `just run` while working on a change, and `just run-release` to
judge how fast it is. Both keep their settings, such as the terms agreed to
and the picked cards, in the app's own defaults domain; sample data keeps
none, nor the window's size or layout, and starts with the terms agreed to
unless `--sample-terms` asks for the first start. Two things reach that domain
still: an open panel (Add runner, Choose Bottle) browses your Mac, and
AppKit may keep where it was; `--sample-update=sparkle` runs Sparkle,
which writes its caches and last check time for the app.

A build not signed with Cuvee's own certificate is a development build:
one signed ad hoc, as `just run`'s binary and a `just bundle` without an
identity are, and one signed with another certificate, such as
`just test-signing-certificate`'s. The app tells a release by comparing
the certificate it is signed with against `signing_certificate_sha1`,
which `just bundle` writes into its Info.plist. A development build keeps
its Apple sign-in in a secrets file of its own, sealed with a Keychain key
of its own, so it starts signed out and never reads or deletes the release
app's session. It signs with the release's key, since bottles trust one
root, reading it from the copy the release keeps in the Keychain, and
makes no chain of its own while the release keeps one. A build signed ad
hoc is a new app to the Keychain after each rebuild, so the first launch
after a rebuild asks for its secrets key, and the first GPTK or DXMT
install asks for the signing key's copy.

The library in front of D3DMetal goes by that certificate too. It works only
where a Cuvee signed with it is in the Applications folder, so keep a release
there to try *Fix ray tracing crashes* or *Multi frame generation* in a game
with a development build. Without one, both switches say that they have no
effect, as `just sample frameGenerationNoRelease` shows.

## Check a change

```bash
just check
```

It first checks that CI's Check job installs its tools only through
`.github/actions/check-tools` and that the release workflow uses that
action too, so the release has every tool these checks need. It then runs
`cargo fmt --check`, `swift-format lint --strict`, clippy with
warnings as errors, rustdoc with warnings as errors (so a broken link in a doc
comment fails), cargo-machete, Periphery, the Rust tests, the Swift tests,
the changelog check and the checks of the finished libraries that games load.
Clippy also reports unused Rust code: the workspace's `unreachable_pub` lint
keeps an item no other crate reaches `pub(crate)`, where `dead_code` sees it
once nothing calls it. It runs a second time on the two libraries the app
links, built as a release builds them, so Rust code only tests use is reported
too. Periphery reports unused Swift, as
`app/.periphery.yml` sets it up: the tests are scanned with
the app, so a declaration only tests use counts as used, and the bindings
`just ffi` writes are left out. A declaration Periphery cannot see used
takes a `// periphery:ignore - <why>` comment. The Swift tests build with
warnings as errors, so an unused value or a deprecated call fails them too.
cargo-nextest runs the Rust tests, each in its own process, under the
profiles in `.config/nextest.toml`: locally it stops at the first failure,
and CI's `ci` profile reports every failure instead. `cargo test` then runs
the doc tests, which nextest cannot. CI runs the same recipe on every pull
request on macos-15, the oldest macOS Cuvee runs on, then
`just check-notices`. It then installs a released Cuvee, without which the
library in front of D3DMetal does nothing ([its
README](sidecar/cuvee-d3dmetal/README.md)), and runs
`just check-d3dmetal-library` once more. Once all pass, it mutation-tests the
Rust lines the pull request changed, two mutants at a time, in one shard per
60 mutants and at most six, dealt out in turn so that one file's mutants
spread over every shard. A change whose lines hold no mutant runs none. Beside
them, it packs the DMG with `just dmg` and checks it with `just check-dmg` on
the release job's image, xcode-27 with Xcode 27.2, runs the UI tests on that
app with `just ui-test`, and checks the library there as well.

`just mutants` mutation-tests the Rust code, four mutants at a time; set
`CARGO_MUTANTS_JOBS` or pass `-j <n>` to run another number. Each mutant
running at once takes its own copy of the tree and its own build, about
9 GB here. A mutant is caught by the first test that fails, so nextest's
`mutants` profile runs the tests that take seconds each last, after the
fast ones that catch most mutants; a new test that takes seconds joins its
filter. cargo-mutants also counts a mutant as caught when nextest only ended
a test for its time, so `just mutants` then reads each caught mutant's log
and fails, naming the mutant and the test, when no test failed or the log
shows no result. A mutant that makes code wait forever is listed in
`.cargo/caught-by-time.toml`, saying why. The results go to `mutants.out`;
set `CARGO_MUTANTS_OUTPUT` for another folder, since `just mutants` refuses
`-o`.

A large pull request's mutants can keep CI busy for hours. When the same
mutants were run locally, a maintainer may give it the
`mutants: checked locally` label, and CI's shards then test none and
`Mutants on changed lines` passes. The pull request must first hold the
command, `just mutants --in-diff` on its whole diff against `main`, and
what it printed: no mutant missed and none caught only by a time limit. A
later push that changes Rust lines needs a new local run, or the label
taken off. The mutants jobs read the label when they run, so after adding
it, cancel the run if it is still going and re-run its failed jobs. Check
and the DMG run as before.

`just mutants-app` mutation-tests CuveeKit with Muter, four mutants at a
time, each in its own clone of the package: `mutationTestWorkers` in
`app/muter.conf.yml` sets the number, and Muter 17 or later reads it.

`just fmt` formats the Rust with rustfmt and the Swift with the swift-format
that comes with Xcode. `.swift-format` keeps swift-format's defaults except
two that match how the code is written: 4-space indentation, and lines up to
120 characters, since SwiftUI modifier chains and test names run long.

Cuvee patches other vendors' software, so its tests never write to a real
install: they work on copies in temporary folders. Some Rust tests read real
binaries, only where a variable names them, and skip, saying so, when it is
not set: `CUVEE_ORIGINALS` and `CUVEE_CROSSOVER_APP` for CrossOver
Preview, `CUVEE_CROSSOVER_26_APP` for CrossOver 26.3,
`CUVEE_YAAGL_WINEMAC` and `CUVEE_YAAGL_APP` for Yaagl, `CUVEE_USER_REG` for a
bottle's `user.reg`, `CUVEE_BOTTLE` for a CrossOver bottle,
`CUVEE_DXMT_NVAPI` for DXMT's `nvapi64.dll`, `CUVEE_GPTK_IMAGE` for the
`redist/lib` folder of Apple's mounted GPTK image, `CUVEE_GPTK_4B3` for the
`apple_gptk` folder of a CrossOver with D3DMetal 4.0 beta 3 and
`CUVEE_LIBRARIES` for the folder `just cpu-dylib` builds Cuvee's own
libraries in. The `real` module in `cuvee-core` says what each must hold.
Nextest shows each `SKIPPED` line even though the test passes.

Name a CrossOver as shipped. A test that needs a file as its maker shipped
it skips one that Cuvee changed, naming the file and the reason, and checks
nothing of it.

Every folder a test makes goes in `$TMPDIR/cuvee-tests/`, named after the
test's process, `<pid>-…`, and is removed when the test ends. Rust tests
take theirs from `cuvee_core::testing::tempdir`, and clippy refuses
`tempfile::tempdir`, `TempDir::new` and `std::env::temp_dir` elsewhere;
Swift tests take theirs from `scratchFolder()`. A run stopped partway
(Ctrl-C, or a timeout in nextest or cargo-mutants) removes nothing, so each
Rust test process first removes the folders of processes that have ended,
detaching any disk image left mounted in one and unlocking read-only or
`chflags uchg` files. A folder goes only when two separate checks both say
its process has ended: the mutants `just mutants` tests at once share the
folder, and a mutant of either check must not remove another mutant's. A
leftover that still cannot be removed fails the run, saying how to clear
it. What every test of a run needs alike and takes seconds to make, such as
the made-up GPTK image, is made once per run in
`<pid>-shared`, named after the process running the tests, and goes like a
test's folder once that process has ended. A run whose tests all end leaves
only that folder there, until the next run removes it.

One download test checks that a root macOS trusts on top of its own list,
as one added to the Keychain is, is trusted. It needs a root the System
keychain trusts, which only CI's throwaway runner makes and trusts:
`CUVEE_SYSTEM_TRUSTED_ROOT` names that root's folder, and without it the
test skips, saying so. Never trust a made-up root on a Mac someone uses.

The secrets vault's tests run over a Keychain in memory. The few that use
the real one write to the login keychain, so they run only where
`CUVEE_KEYCHAIN_ROUND_TRIP=1`, which CI's Check job sets on its throwaway
runner; elsewhere they skip, saying so. A local `just check` writes
nothing to your Keychain.

The Authenticode tests sign DLLs with throwaway keys. When
`CUVEE_OSSLSIGNCODE` names an `osslsigncode` binary, they also check the
signatures with its `verify`; without it that check is skipped.

`cuvee-d3dmetal.dylib`, the library in front of D3DMetal, is not built here
and not open source ([its README](sidecar/cuvee-d3dmetal/README.md)).
`just d3dmetal-library`, which every recipe that needs the file runs first,
downloads the finished one from Cuvee's releases into `sidecar/cuvee-d3dmetal`,
once, and holds it to the SHA-256 pinned there and to what the engine counts on.

Swift tests that write defaults take a suite from `withTemporaryDefaults`,
kept in a temporary folder and removed afterwards. A suite named like a
domain leaves an empty file in `~/Library/Preferences` on every run, since
removing a domain does not delete its file.

The disk image tests make small HFS+ images of made-up files with
`hdiutil`, as Apple's GPTK image is (`diskutil image` makes no HFS+), and
compress them with `diskutil image create`. They attach them side by side,
each under its own temporary folder, with `hdiutil`, which checks an image's
checksums, and eject them with `diskutil`. They detach every image they
attach; one left behind by an interrupted run is detached by the next run.

`just ax-probe` presses the sample window's sidebar rows through the
accessibility API, as VoiceOver does, and fails on one that ignores the
press. SwiftUI builds no accessibility tree for a view inside a test, so
this check launches the app with `--sample` and drives it from outside. The
terminal running it must be allowed under System Settings > Privacy &
Security > Accessibility; run it locally after changing the sidebar.

The UI tests in `app/UITests` drive the window as a user does: they launch
`build/Cuvee.app` with `--sample`, on the disks `just sample-disks` builds,
click, type and read what it shows, through the labels it reads out and,
where a label is not enough, the identifiers in
`app/Sources/CuveeIdentifiers`, which views and tests share.
SwiftPM cannot build UI tests, so `just ui-test-build` writes an Xcode
project around them from `app/UITests/project.yml`, with XcodeGen built by
SwiftPM from `tools/generate-xcodeproj`, and builds them without running
them. The project is not committed.

`just ui-test` builds the app and runs them. They take over the mouse and
keyboard until they end, so leave the Mac alone meanwhile. A test that takes
longer than three minutes is ended. Where the Mac itself stopped a test, by
hanging or by not opening the app, that test runs once more, and a warning
names it; one that fails by itself does not. Two in a row that the Mac
stopped end the run: it most likely opens no app any more. Run them again on
another one, or after a restart. macOS asks for
your password the first time, to turn on Automation Mode for UI testing.
Whether it asks again is your choice:
`sudo automationmodetool enable-automationmode-without-authentication` lets
UI tests turn it on without asking, as CI's image does, and
`sudo automationmodetool disable-automationmode-without-authentication` goes
back. A pull request that changes the window adds UI tests for what it
changes, and CI runs them all.

While working on one part of the window, run only its tests by naming
them: a class, as in `just ui-test WindowTests`, or one test, as in
`just ui-test WindowTests/testName`, and as many as you like in one call.
Each name goes to xcodebuild as `-only-testing:CuveeUITests/<name>`. A
name that matches no test fails before any test runs, so a typo never
passes with nothing run. CI always runs the whole suite.

## What a change includes

- **Tests.** New behaviour comes with a test, and a fix with a test that
  fails without it. One case per distinct way it can fail.
- **Docs.** A change updates the docs and code comments it affects, in the
  same change.
- **A changelog fragment**, when users notice the change: a file
  `changelog.d/<pull request number>.md`, as
  [changelog.d/README.md](changelog.d/README.md) describes. Do not edit
  `CHANGELOG.md`; it is assembled from the fragments when a release is
  prepared.
- **Third-party notices**, when `Cargo.lock` or the app's Swift packages
  change: run `just notices` and commit `THIRD_PARTY_NOTICES.txt`. Each
  package `app/Package.resolved` pins has its licence in
  `tools/release/licenses/<identity>.txt`, copied unchanged from the pinned
  release under a first line naming that version.
- **Commits.** [Conventional Commits](https://www.conventionalcommits.org/):
  an imperative subject under 70 characters, such as `fix(core): refuse a
  bundle that is running`, and a body that says why.

## What must never be committed

- Files, or more than the few bytes a patch site needs, from CrossOver, the
  Game Porting Toolkit, Yaagl or any other software Cuvee patches.
- Anything private: an Apple ID, cookies, tokens, host names, local paths
  with a user name. Sample data is invented.
- Plans, notes and other working files.
- The finished files a build downloads into `sidecar`, which git ignores.

## Signing a release

A local `just bundle` or `just dmg` signs the app ad hoc. A release is
signed with Cuvee's own self-signed certificate, so every version has the
same designated requirement, the one each Keychain item Cuvee makes trusts.
Cuvee keeps its secrets in one file sealed with a key in a single Keychain
item, and the Keychain still asks once per version for that item: an app
without an Apple Team ID has its items partitioned by its code hash
(`cdhash:…`), which every build changes, and Always Allow on that prompt
lets the new version in. Only a Team ID, which an Apple Developer ID brings, avoids it.

`just signing-keychain <p12> <folder>`, with the `.p12` file's password in
`CUVEE_SIGNING_P12_PASSWORD`, opens the certificate in a new keychain file,
`<folder>/signing.keychain-db`, and prints its SHA-1;
`just bundle <sha1> <folder>/signing.keychain-db` signs with it.

`just bundle` puts the frameworks the app links, Sparkle's among them, in
`Contents/Frameworks` and signs everything inside the app before the app.
The app's signature carries `tools/release/Cuvee.entitlements`, which turns
off library validation: a self-signed certificate has no Apple team, and
without it the app could not load the Sparkle it carries.

Nothing in a shipped app may name the machine it was built on. A release
build of the engine, and every build `just cpu-dylib` makes, renames the
Cargo and rustup homes and the checkout to `/cargo`, `/rustup` and
`/cuvee`, `just bundle` strips the executable's debug map, and `just dmg`
refuses a bundle in which `just check-bundle-paths` still finds a home
folder.

Nor may it carry the engine's test support. xtask builds the sample disks
from cuvee-core's `test-support` feature, and Cargo turns a feature on for
everything one build selects, so the release engine is built with
`-p cuvee-ffi` alone. Before it signs anything, `just bundle` runs
`just check-release-lib`, which refuses an engine library holding any of
that support: a marker every such build keeps, its modules, or the seams
it adds to the engine.

The maintainer creates the certificate and the update key once, in their
own terminal; the private halves never leave their Mac and its backups:

```bash
read -rs CUVEE_SIGNING_P12_PASSWORD && export CUVEE_SIGNING_P12_PASSWORD
just signing-certificate <folder>
just sparkle-key <file>
```

`signing-certificate` writes `<folder>/Cuvee.p12` and prints the
certificate's name, its expiry and `signing_certificate_sha1: <hash>`;
`sparkle-key` writes the private key to `<file>` and prints
`sparkle_public_key: <key>`. Neither overwrites an existing file, both
files are readable by their owner only, and neither prints anything
private. The two printed values go into the justfile's constants of the
same names.

`just release-dmg <folder>/Cuvee.p12`, with the same password set, builds
the DMG as a release is built: signed with that certificate, which must be
`signing_certificate_sha1`'s, and carrying `sparkle_public_key`. It then
runs `just check-build-kind release`, which refuses an app that would not
read itself as a release and so would not find the user's Apple session
after the update. It publishes nothing.

`release-dmg` refuses any other certificate. To try signing without
Cuvee's, `just test-signing-certificate <folder>` makes a throwaway one,
`<folder>/Cuvee Test.p12`; open it with
`just signing-keychain "<folder>/Cuvee Test.p12" <folder>` and pass the
printed SHA-1 and the keychain to `just dmg`. Keep both in a temporary
folder, never in the login keychain, and delete them with
`security delete-keychain` and `rm`. Such a build is a development build:
its Info.plist names Cuvee's certificate, not the one it is signed with,
so it starts signed out and cannot reach the release app's Apple session.
`just check-build-kind development` confirms that `build/Cuvee.app`
reads as one.

Updates are signed apart from the app, with an EdDSA key Sparkle checks
before it installs anything. `just sparkle-key <file>` creates one without
the Keychain and prints its public half, which goes in the justfile's
`sparkle_public_key`. After `just dmg`, `just appcast` writes the update
feed for the DMG with the private key from `SPARKLE_ED_PRIVATE_KEY`, then
checks it with `just check-appcast`. Both refuse a key whose public half is
not `sparkle_public_key`, since no installed copy would accept what it
signs.

Two secrets cannot be replaced without cost, so the maintainer keeps a
backup of each outside GitHub:

- **The certificate's `.p12` file and its password.** A new certificate
  changes the designated requirement, and every user's Keychain asks again
  after the update that brings it. The library in front of D3DMetal has the
  certificate it looks for built in, so it needs a new version then, and one
  already installed does nothing until its switch's *Update* is applied. CI's
  check of that library then needs a release signed with the new certificate
  (`.github/actions/released-cuvee`).
- **The private EdDSA key that signs updates.** Cuvee's certificate is not
  an Apple Developer ID, so Sparkle cannot rotate to a new key: without this
  one, installed copies can never update again.

## Releasing

A release goes in this order. No DMG reaches users before the maintainer
has tried it on a Mac.

1. Bring every dependency to its latest version. Settle Dependabot's open
   pull requests, then look at what it does not watch: Sparkle, pinned in
   `app/Package.swift`, whose file in `tools/release/licenses` moves with it;
   FFmpeg, as
   [the plugin's README](tools/gst-plugin/README.md#updating) says; and the
   artwork tool's own lock file in `tools/brand`, with which `just brand-check`
   must still draw the same pictures.
2. Set the version in `Cargo.toml` and run
   `just changelog-assemble <version>`. Cargo then rewrites `Cargo.lock`,
   whose workspace crates carry the version: commit it with the other two,
   and merge that.
3. On the merged commit, run `just dmg` and `just check-dmg`, install Cuvee
   from the image and try it. This build is signed ad hoc, so it is a
   development build.
4. Tag `v<version>` on that commit. The tag runs
   `.github/workflows/release.yml` on GitHub's xcode-27 image with Xcode
   27.2; on macos-15, the icon compiler of the Xcode 26 versions tried there
   crashes on the app icon. It refuses a tag that does not name the version
   in `Cargo.toml`, and an empty `sparkle_public_key` or
   `signing_certificate_sha1`. It installs the tools through
   `.github/actions/check-tools`, as CI's Check job does, then runs
   `just check` and `just check-notices`, then `just release-dmg` and
   `just appcast`, and attaches the DMG, its checksum and the update feed to
   a draft release whose notes are `just changelog-notes <version>`. The
   `.p12` file is deleted however the run ends. The workflow reads three
   secrets: `CUVEE_SIGNING_P12` (the `.p12` file in base64),
   `CUVEE_SIGNING_P12_PASSWORD` and `SPARKLE_ED_PRIVATE_KEY`.
5. Download the draft's DMG, check it against its `.sha256`, install it and
   try it again. It is the build users get, signed with Cuvee's
   certificate. Downloaded, it is the first copy macOS stops when it opens,
   so check that macOS's messages still read as [Install](README.md#install)
   quotes them.
6. Publish the draft. Installed copies see the version only then, because a
   draft never becomes the latest release the feed address leads to, so
   the update from the previous version can be tried only now: open an
   installed copy of it and check that it updates.

## Security issues

Report them privately, as [SECURITY.md](SECURITY.md) describes, not in an
issue.

## Licence

Unless you say otherwise, a contribution you submit for inclusion is
licensed as the project is, under MIT OR Apache-2.0, without any additional
terms or conditions.
