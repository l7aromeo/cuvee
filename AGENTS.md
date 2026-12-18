# AGENTS.md

The rules a change to Cuvee is held to, for anyone making one, by hand or
with a tool. [CONTRIBUTING.md](CONTRIBUTING.md) covers setting up and
checking a change; this file links to it rather than repeating it.

This file changes only with the maintainer's approval: propose a change in
an issue, and a pull request that edits it passes its check only once the
maintainer has given it the `agents-md-approved` label.

## AI-assisted contributions

Using AI tools is permitted. The person submitting a change is its sole
author and is fully responsible for it, just as they would be for code
written by hand.

AI tools are considered development tools, not contributors or co-authors.
Commits, pull requests, and source code must not include AI tool attribution
(including `Co-Authored-By` trailers), generated-by notices, or descriptions
of how the work was produced. Include only information relevant to
understanding, reviewing, and maintaining the change.

## Instruction files and working documents

- AGENTS.md is the only instruction file in the repository. A tool that
  reads another name, such as `CLAUDE.md`, gets a local link to this file,
  never committed.
- The repository holds maintained material only. Plans, specs, task lists
  and progress notes stay out of it.

## Where things live

- `crates/cuvee-core` holds all of the engine's logic, as plain Rust that
  knows nothing of the app. `crates/cuvee-ffi` is the thin surface Swift
  sees, through UniFFI; it shapes types and maps errors and decides nothing.
- `crates/cuvee-cpu` and `crates/cuvee-cpu-shim` build the library Cuvee
  loads into CrossOver's Wine, `cuvee.dylib` for x86_64 and `cv` for arm64,
  and `cuvee-metal-check`, which says whether the library's shader part
  works on this Mac. `cuvee-cpu` holds their decoding and decisions as safe
  Rust. `cuvee-cpu-shim` is the thin layer around it, with `unsafe` only at
  the boundaries: the library's constructor, dyld's callback for loaded
  images, the signal handler's entry and registers, the functions Metal
  and Apple's D3DMetal files call in place of the system's, and the memory
  it reads and changes in its own process.
- `crates/cuvee-d3dmetal` and `crates/cuvee-d3dmetal-shim` build
  `cuvee-d3dmetal.dylib`, the library that stands in front of Apple's
  D3DMetal and answers the NVAPI calls D3DMetal cannot. `cuvee-d3dmetal`
  holds what those calls do as safe Rust. `cuvee-d3dmetal-shim` is the thin
  layer around it, with `unsafe` only at the boundaries: the library's
  constructor, the arguments a game passes, and the calls to D3DMetal. It
  links against a text stub with D3DMetal's name, never a file of Apple's.
- `crates/cuvee-ngx` and `crates/cuvee-ngx-shim` build `nvngx.dll`, the
  Windows library a bottle loads in front of the Game Porting Toolkit's NGX
  library, answering the calls that make the frames D3DMetal's frame
  generation cannot and passing every other call to it.
  `cuvee-ngx` holds what it decides, and the generator's shaders, as safe
  Rust; their DXIL is compiled with the open-source DirectX Shader Compiler
  and committed. `cuvee-ngx-shim` is the thin layer around it, with `unsafe`
  only at the boundaries: the DLL's exports, the NGX library it passes calls
  to, and the D3D12 objects it calls.
- `app` is a Swift package: `Cuvee` is the SwiftUI app, `CuveeKit` holds its
  model and everything testable without a window, and `CuveeBackend` holds
  the generated bindings. `just ffi` writes the bindings and the static
  library the package links; neither is committed.
- `crates/xtask` holds the repository's own chores, such as the changelog.
- `just` is the task runner and the `justfile` is the authority on how
  anything is built, checked or released. Add a recipe rather than document
  a command.

## What the engine must never do

Cuvee changes binaries that belong to other vendors, on a machine someone
plays on. These hold for every patch, and a change that weakens one needs
its own issue first.

- **Refuse rather than guess.** A patch site is found exactly once and holds
  bytes the engine knows: the vendor's original, the current patch or a
  patch an earlier version wrote. Anything else is an unsupported build and
  is left untouched, with the reason reported.
- **Keep the original, once.** The untouched file is kept before the first
  change. A file with patched bytes is never kept as an original, and a kept
  original is never overwritten by a different build's.
- **Restore only onto the same build.** A kept file goes back only where
  everything outside the patch sites and the signature matches.
- **Write atomically, sign, verify, roll back.** A changed binary is
  replaced in one rename and re-signed; when signing fails the previous file
  goes back. No state may read as patched while its signature is invalid.
- **Do not start on a runner in use.** Patching refuses while the runner or
  a process of its Wine is running, before a downloaded bundle's first
  launch, and when a file it needs is not writable.
- **Report what is there.** The app shows the state the engine read from
  disk, never one it assumes. After every run it reads again.

## What development must never do

- Never write to a real CrossOver install, a real bottle or Yaagl's folders
  from a test, a script or by hand. Everything that writes runs on copies in
  a temporary folder. Tests that read real binaries take their location from
  an environment variable and skip, saying so, when it is absent.
- Never commit files from the software Cuvee patches, or more of their
  bytes than a site needs to be found. Fixtures are synthetic.
- Never sign in to Apple from a test or a script. Tests of the sign-in use
  made-up cookies.

## The Apple sign-in

- The password is typed into Apple's own page and never reaches Cuvee. The
  sign-in view loads Apple's hosts only.
- Only the resulting cookies are kept, sealed in Cuvee's secrets file with
  a key held only in the Keychain, never readable from the file alone. A
  cookie's value is never logged, printed or put in an error message.
- Cuvee's signing key is kept the same way, and a development build
  reaches it only through its own Keychain copy, never through the
  release's secrets.

## Nothing private

Public material never carries an Apple ID, a cookie, a token, a host name,
or a local path with a user name: not in code, tests, sample data, commit
messages, issues or pull requests. Sample data is invented.

## Code

- Fix the cause, not the symptom. A known defect is fixed or written up in
  an issue, never left quietly. A new feature handles its edge cases and
  errors fully.
- Rust: edition 2024; a module is `foo.rs` beside `foo/`, never `mod.rs`.
  A failure that can happen is a `Result`; a panic is for a broken
  invariant only, and `unwrap` and `expect` stay in tests (clippy denies
  them elsewhere). `unsafe` is forbidden outside `cuvee-ffi`,
  `cuvee-cpu-shim`, `cuvee-d3dmetal-shim` and `cuvee-ngx-shim`. In
  `cuvee-ffi` only UniFFI's generated code uses it. In the three shims each
  `unsafe` block carries a comment saying why it is sound, and every
  decision stays in safe code.
- Swift: Swift 6 with strict concurrency. Every engine call may block and
  runs off the main thread.
- No magic values: a literal that means something is a named constant with
  a comment saying why it has that value.
- Comments say what the code is and why, never its history, and stay short.
  A comment that no longer matches the code is a defect.
- Check what a dependency already exports before writing a helper.

## Tests

- New behaviour comes with a test, and a fix with a test that fails without
  it. One case per distinct way it can fail.
- A test that has never been seen to fail proves nothing. Mutation testing
  (`just mutants`) is how the Rust tests are checked for that; CI runs it on
  the lines a pull request changes. `just mutants-app` (Muter) does the same
  for CuveeKit, run locally.
- Evidence is the command and what it printed.

## Changes

- Every fix or feature starts as an issue and lands through a pull request
  that closes it.
- A change updates the docs and code comments it affects in the same
  change, adds a changelog fragment when users notice it
  ([changelog.d](changelog.d/README.md)), and regenerates
  `THIRD_PARTY_NOTICES.txt` when `Cargo.lock` or `app/Package.resolved`
  change (`just notices`).
- Commits follow Conventional Commits: an imperative subject under 70
  characters and a body that says why.
- In CI, use the latest stable release of each action and toolchain, pinned
  by commit.
