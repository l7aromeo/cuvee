# cuvee-d3dmetal.dylib

The library Cuvee puts in front of Apple's D3DMetal. A game on D3DMetal runs it
between the game and D3DMetal, whose own files stay as they are. Two switches
need it, *Fix ray tracing crashes* and *Multi frame generation*; each turns on
its own part by a line of `cuvee.conf`.

It is the one part of Cuvee that is not open source. Cuvee's author builds it in
a repository of its own, which is private, and publishes the built file with
Cuvee's releases, as `d3dmetal-shim-<version>`. A version still being worked on
has a pre-release's number, such as `0.5.0-beta.1`. You may use the library free
of charge as part of Cuvee, under [its terms](LICENSE).

It works only on a Mac with a Cuvee its author released, in the Applications
folder of all users or in your own, and knows it by the certificate it is signed
with. Without one it does nothing: games run as they do without it, and Cuvee
says so under both switches.

This folder holds what goes into the app:

- `cuvee-d3dmetal.dylib`: the library itself. The first build downloads it here;
  git ignores it.
- `built-from`: its version, the commit it was built from and its SHA-256.
- `LICENSE`: its terms. Cuvee shows them before its first use, so a changed text
  fails a test that says when users are asked again.
- `THIRD_PARTY_NOTICES.txt`: the open-source code in it, with its licences.
  Cuvee's own notices end with them.

`just d3dmetal-library` downloads the file and refuses any other than the one
with that SHA-256. `just take-d3dmetal-library <folder>` puts a new build here
and pins it, and `just publish-d3dmetal-library` publishes it.

`just check-d3dmetal-library`, a part of `just check`, starts a small made-up
game on the library and says what the game gets with each line of `cuvee.conf`.
On a Mac without a released Cuvee in the Applications folder of all users it
checks that every part stays off. CI does both.

Report a problem with either switch as an [issue of
Cuvee's](https://github.com/l7aromeo/cuvee/issues), like any other.
