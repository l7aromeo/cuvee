## What changed

<!-- What this does and why. -->

Fixes #

## How it was tested

<!-- The commands you ran and what they printed: what failed before this change and passes now. -->

## Release impact

<!--
A change users notice carries its own changelog entry: add `changelog.d/<this pull request's
number>.md`, as changelog.d/README.md describes. Judge by what someone using the app sees, not by
which file you edited.
-->

- [ ] A changelog fragment is added
- [ ] No fragment: users notice nothing

## Checklist

- [ ] `just check` passes
- [ ] A new test fails without this change, or the change alters no behaviour
- [ ] The docs and the code comments it affects are updated
- [ ] `THIRD_PARTY_NOTICES.txt` is regenerated, or neither `Cargo.lock`, the app's Swift packages nor its fonts changed
- [ ] Nothing wrote to a real install: tests work on copies
- [ ] No files or copied bytes from CrossOver, the Game Porting Toolkit or Yaagl beyond what a patch site needs
- [ ] No plans, notes or other working files are committed
- [ ] Nothing private: no Apple ID, cookie, token, host or local path
