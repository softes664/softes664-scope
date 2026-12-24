<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Assets

The product's artwork.

- `assets/icon/softes664.svg`: the icon, the "S from frames" mark (128×128 viewBox). It is the
  source of every other size.
- `assets/icon/softes664-256.png`: the icon rendered at 256×256 px. The viewer embeds it as
  its window and Dock icon.

## Rendering other sizes

The commands use `rsvg-convert` (librsvg) and, for the `.icns`, `iconutil` (macOS). Run them from
the root of the repository; those that make other sizes write into `target/`, which git ignores.
Create that folder first when nothing has been built yet.

The 256 px render that the viewer embeds:

```
rsvg-convert -w 256 -h 256 assets/icon/softes664.svg -o assets/icon/softes664-256.png
```

A favicon:

```
rsvg-convert -w 32 -h 32 assets/icon/softes664.svg -o target/favicon-32.png
```

A macOS `.icns` (for an app bundle), from an iconset of every size `iconutil` expects:

```
mkdir target/softes664.iconset
for s in 16 32 128 256 512; do
  rsvg-convert -w $s -h $s assets/icon/softes664.svg -o target/softes664.iconset/icon_${s}x${s}.png
  rsvg-convert -w $((s * 2)) -h $((s * 2)) assets/icon/softes664.svg \
    -o target/softes664.iconset/icon_${s}x${s}@2x.png
done
iconutil -c icns target/softes664.iconset -o target/softes664.icns
```

Only the SVG and the 256 px render are kept here; render the others when they are needed.
