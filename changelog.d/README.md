# Changelog fragments

A pull request that users will notice adds its changelog entries here, in a
file of its own, instead of editing `CHANGELOG.md`. Edited directly, that
file is shared by nearly every pull request, so each merge would leave the
rest needing `main` merged in and CI run again.

- The file is `<n>.md`, `<n>` being the pull request's number.
- It holds sections and entries in the changelog's own form. An entry is one
  line: a bold sentence saying what changed for someone using the app, then
  a link to the pull request or its issue. A Breaking entry adds one
  indented line saying what to do.

```markdown
### Fixed

- **A runner that is open is no longer patched.** ([#12](https://github.com/l7aromeo/cuvee/pull/12), [#9](https://github.com/l7aromeo/cuvee/issues/9))

### Breaking

- **Originals are kept per runner version.** ([#12](https://github.com/l7aromeo/cuvee/pull/12))
  Restore with the previous version before updating.
```

- The sections are `Breaking`, `Security`, `Fixed`, `Added` and `Changed`,
  and a release lists them in that order.
- A change users do not notice (a refactor, a test, CI) needs no fragment.
- Until the first release, no pull request adds a fragment of its own:
  nobody has had a version to compare with. One fragment, kept by the
  first release's own pull request, says in `Added` what that version
  does, and changes as other pull requests land.

`just check-changelog`, which `just check` and CI run, refuses a fragment
with another name, an empty one, a section the changelog does not have, a
section twice or with no entry, an entry without a link, and anything that
is neither a section nor an entry.

When a release is prepared, `just changelog-assemble <version>` writes the
fragments into `CHANGELOG.md` as that version's section, the newest pull
request first in each section, and removes them. It refuses a version that
`Cargo.toml` does not carry yet, one the changelog already has, and a
release with no fragment. The release workflow takes the release notes from
that section, with `just changelog-notes <version>`.
