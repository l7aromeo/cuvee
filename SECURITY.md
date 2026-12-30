# Security

Cuvee rewrites binaries of other apps on your Mac and re-signs them. It
adds its own root certificate to CrossOver bottles and signs the DLLs it
puts there with a key sealed in its secrets file, whose own key only your
Keychain holds. It downloads software, holds an Apple Developer sign-in,
updates itself at every launch and can end leftover Wine processes and the
crash handlers closed games leave running. A flaw in any of those matters.

## Report a vulnerability

Report it privately, through GitHub's private vulnerability reporting: open
the repository's **Security** tab and choose **Report a vulnerability**
([new advisory](https://github.com/l7aromeo/cuvee/security/advisories/new)).
Please do not open a public issue or pull request for it.

Include a reproduction, so it can be confirmed and fixed:

- the Cuvee version, your macOS version, and the runner and its version
  (for example CrossOver 27.0);
- the steps that show the problem, what you expected and what happened.

Leave out your Apple ID, cookies and tokens. The report stays private until
a fix is released, and the release notes say what was fixed.

## Supported versions

Fixes go into the next release. Only the latest release is supported.

## What is in scope

- The patching engine: what it writes, where, and what it refuses. Examples:
  a way to make it write outside the runner it was pointed at, patch a
  binary it does not recognise, or restore a file onto another build.
- The libraries Cuvee puts into CrossOver's Wine, `cuvee.dylib`, `cv` and
  `cuvee-d3dmetal.dylib`: anything that has one of them run code or open a file
  that is neither Cuvee's nor the bottle's own. The source of the last is not
  public; a report on it is handled like any other.
- The block Cuvee adds to CrossOver's launcher script (`bin/wine`) to start
  launcher apps with the bottle's variables: anything that makes it open a
  program other than that launcher app, pass variables other than the
  bottle's, or open it again and again.
- The Apple sign-in: anything that lets the password reach Cuvee, lets the
  sign-in page load from a host that is not Apple's, puts the session
  cookies anywhere but the sealed secrets file, including a log, or lets
  that file be read without the key the Keychain holds.
- Cuvee's signing chain: anything that makes Cuvee sign a file it did not
  install, gets its signing key out of the secrets file or its Keychain
  copy, or has a bottle trust a root that is not Cuvee's.
- Downloads: anything that lets a download be replaced on the way, a kept
  download be reused after it changed, or either be installed without the
  check it should pass, including DXMT's builds from
  [l7aromeo/dxmt-builds](https://github.com/l7aromeo/dxmt-builds).
- Updates: anything that gets an update installed without a signature from
  Cuvee's update key, or a list of releases the key did not sign.
- Force Quit: anything that makes Cuvee end a process that is not a
  leftover Wine process or the crash handler of a closed game.
- The release builds and the workflow that makes them: anything that gets a
  file into a release that this repository neither builds nor pins.

Out of scope: that a patched runner no longer carries its vendor's code
signature, and how a game or its anti-cheat reacts to a patched runner.
Both are what Cuvee does by design, and the README says so.
