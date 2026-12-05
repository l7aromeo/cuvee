# Cuvee's artwork

Drawn by [`tools/brand`](../../tools/brand) with
[meo-canvas](https://crates.io/crates/meo-canvas). Regenerate with
`just brand` and commit what it writes, after looking at it: a regeneration
is a visible change.

| File               | What it is                                                         | Used by                                   |
| ------------------ | ------------------------------------------------------------------ | ----------------------------------------- |
| `AppIcon.icon/`    | the app icon, an Icon Composer document around a 1024 px master    | `just app-icon`, `just app-icon-png`      |
| `icon-loop.webp`   | the icon breathing: 256 px, 60 frames, 2.4 s at 25 fps, lossy      | pages that show the icon moving           |
| `banner-dark.webp` | the banner, animated, dark palette                                 | GitHub, `prefers-color-scheme: dark`      |
| `banner-light.webp`| the banner, animated, light palette                                | GitHub, `prefers-color-scheme: light`     |
| `banner.webp`      | the banner, animated, a mid-slate palette                          | anything that ignores `<picture>`         |
| `banner.png`       | the banner's first frame, mid-slate                                | anywhere that will not animate            |

## The app icon

The master is full bleed: no margin, shadow or rounded corners of its own,
since macOS cuts an app icon to its rounded square itself.

It ships as an Icon Composer document because that is the format macOS 26
and later read natively, and `actool` compiles it from the command line, with
no Xcode project. `just app-icon <folder>` writes what an app bundle's
Resources take: `Assets.car` for macOS 26 and later, `AppIcon.icns` for the
earlier systems the app supports, and the two `Info.plist` keys naming them.
It needs Xcode 26 or later. Those files are built, not committed: the
document here is their only source.

`just app-icon-png` renders the document once more, as the 512 px
`app/Sources/Cuvee/Resources/Icon/AppIcon.png` the app shows when it runs
outside an app bundle, as `just run`'s binary does. That file is committed:
run the recipe after `just brand` changes the icon, and
`just check-app-icon-png` fails while it is out of date. It needs Xcode 26
or later too, and gives the same bytes only with the Xcode it was written
with, so `just check` leaves it out.

Seen on 2026-12-01 on macOS 27.2.1 with Xcode 27.2: an app bundle built
that way, one with a full-bleed `.icns` from `iconutil`, and one with an
`.icns` drawn the old way, inside a transparent margin, all showed in Finder
cut to the same rounded square, with no grey frame. Look again when a macOS
release changes how it treats app icons.

## The loop

Each moving part runs 0 → 1 → 0 on a cosine, so the loop eases at both
ends and its last frame leads into its first with no seam. The still icon is
the loop's resting frame: the bubble lifts and its light swells, and the two
small bubbles rise a little further, the higher one a moment behind.

## The banner

The name is set in DM Sans Bold, slightly tightened, and the line beneath
it in DM Sans: a sans without bracketed serifs, as the app's own text is.
The font is in [`tools/brand/fonts`](../../tools/brand/fonts), in its own
folder beside its licence, the SIL Open Font License 1.1, as published in
[google/fonts](https://github.com/google/fonts). The banner uses no font of
the machine drawing it, so the type does not change with the machine.

`just brand-check` compares every file here with what the code draws, byte
for byte. The files were drawn on macOS on Apple silicon; Skia's output can
differ in the last bit on another CPU, so a mismatch elsewhere is worth
looking at before redrawing.

The light palette has a plain field. A warm glow as faint as the other two
palettes' shows its few 8-bit steps as rings on a near-white field.

## Size

README images are fetched on every view, so each animated file stays under
half a mebibyte. If a change pushes one past that, cut frames or size rather
than commit it.
