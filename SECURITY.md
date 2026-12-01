# Security

Cuvee rewrites binaries of other apps on your Mac, re-signs them, downloads
software and holds an Apple Developer sign-in. A flaw in any of those
matters.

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
- The Apple sign-in: anything that lets the password reach Cuvee, lets the
  sign-in page load from a host that is not Apple's, or puts the session
  cookies anywhere but the Keychain, including a log.
- Downloads: anything that lets a download be replaced on the way, or
  installed without the check it should pass.
- The release builds and the workflow that makes them.

Out of scope: that a patched runner no longer carries its vendor's code
signature, and how a game or its anti-cheat reacts to a patched runner.
Both are what Cuvee does by design, and the README says so.
