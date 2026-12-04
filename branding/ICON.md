# Loyal Defender — App Icon

`icon.png` (512×512 RGBA) is the single committed source art for the app icon.
It is a pixel-art scene emblem committed as a PNG; there is no generated-icon
script in this repository. CI expands this one file into every Android launcher
resource (see below). To change the icon, replace `icon.png` and let CI
regenerate the mipmaps.

## What it depicts

A heroic scene-emblem framed by a gold coin ring:

- **The loyal AA gunner** (bottom-center-right): olive soldier silhouette standing
  behind his tripod-mounted paragun, barrel aimed up-left — small but readable,
  with a gold upgrade band on the receiver.
- **A gold tracer beam** fires diagonally up-left from the muzzle flash toward
  **a menacing bomber silhouette** (top-left, dark ink-navy with a steel rim light).
- **A bold orange-red fireball with glow** where the beam meets the plane's
  nose/wing edge — the payoff moment of every Air Attack run.
- **Deep navy → steel gradient sky**, 2–3 tiny cloud puffs, and a two-layer
  mountain ridge line (the gunner stands on a flat "gun emplacement" shelf).
- **Two gold stars** (upper-right sparkle + tiny lower-left), echoing the
  in-game upgrade/score stars.

## Why it fits the rebuilt game

- **Loyal gunner defending**: the composition is one diagonal story — lone gunner
  → tracer → bomber hit — the core loop of the game in a single read.
- **Gold accents**: gold is reserved in the UI for score, upgrade stars and the
  supply economy; the coin ring, tracer beam, stars and gun band all reuse it.
- **Enhanced palette match**: navy/steel sky, olive soldier, warm fire — the same
  steel-blue/olive military tones and orange-red explosion glow as the
  modernized in-game art.
- **Crisp pixel-art**: all structure is drawn on a 128×128 logical grid
  (chunky 4–8px pixels at 512) and nearest-upscaled; the only soft edges are the
  explosion/beam/muzzle glow and the corner vignette.

## Sizes / Android adaptive icons

- The emblem is designed as a square that crops safely into adaptive icons:
  all meaningful content (plane, fireball, beam, gunner) sits within the inner
  ~66% safe-zone circle (~radius 170px of 512); the gold ring, corner studs and
  sky are decorative and may be cropped by launcher masks.
- Readability is verified at 48px (`icon-preview-48.png`, nearest-neighbor) and
  192px (`icon-preview-192.png`): the ring, fireball, beam and plane/gunner
  silhouettes survive downscale.

## Palette

| Role | Hex |
| --- | --- |
| Navy sky (top) | `#121e36` |
| Navy sky (mid) | `#1b2a4a` |
| Steel sky (horizon) | `#3d5878` |
| Far ridge / rim | `#3f5878` / `#5d7ba0` |
| Near ridge / rim | `#24334e` / `#4a6a8a` |
| Deep ground | `#1a2740` |
| Cloud light / shade | `#d8e3f5` / `#a2b5d8` |
| Plane ink / shade / rim | `#0d1526` / `#070c16` / `#2c4166` |
| Gunner olive / lit / dark | `#3e4a2a` / `#55653a` / `#2a331f` |
| Helmet | `#333d22` |
| Gun metal / rim | `#2e3d4f` / `#55708c` |
| Gold (primary) | `#f2c14e` |
| Gold light / pale | `#ffdf7e` / `#fff3c4` |
| Gold dark / deep | `#b8862e` / `#8a5f22` |
| Fire orange / red / ember | `#f97a2d` / `#d84426` / `#7e241c` |
| Fire yellow / core | `#ffc95c` / `#fff3c4` |

## CI

CI (`release.yml`, via `scripts/prepare_assets.sh`) generates **all** Android
launcher assets — legacy mipmaps (48/72/96/144/192) and adaptive icon layers
(`mipmap-anydpi-v26/ic_launcher.xml`, with a transparent
`ic_launcher_foreground.png` and a solid-color `ic_launcher_background.png` per
density) — automatically from this single `branding/icon.png`. The adaptive
background is a PNG bitmap, not a `res/values/colors.xml` entry. No other icon
files need to be committed, and `game/res/` is a generated, git-ignored build
product.
