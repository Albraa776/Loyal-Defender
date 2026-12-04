# Air Attack (Loyal Defender) — Complete Gameplay Specification

> **What this document is.** This is the reverse-engineered specification of the
> **original Air Attack** game. It describes the original's rules, not the
> Loyal Defender rebuild's deliberate changes. Where the shipped game differs,
> the canonical description of the rebuild is
> [SHIPPED_PROFILE.md](SHIPPED_PROFILE.md); the deliberate deltas are listed in
> [ENHANCEMENTS.md](ENHANCEMENTS.md). Unless a section says otherwise, treat
> this page as original-authority behavior.

Faithful reverse-engineered spec of **Air Attack** by LogiSoft/FourPixels, extracted from
`dk.logisoft.airattackfull` versionName **4.52**, versionCode **237** (minSdk 14, targetSdk 26,
landscape-only, `android:isGame`). Everything below is read from the decompiled bytecode
(jadx 1.5.7). Class references use the decompiled layout:

- Obfuscated engine classes live in package `d` → `_tools/decompiled/sources/d/<name>.java`
- Named classes → `_tools/decompiled/sources/dk/logisoft/airattack/...`

All pixel speeds/lengths are expressed in the game's relative unit system, see [Scale system](#1-scale-system).

---

## 1. Scale system

The game has **no fixed resolution**. It renders to whatever SurfaceView size the device gives
it (`AirAttackView.surfaceChanged` → `bxf.a(w,h)` stores it, prefs `DisplayWidth`/`DisplayHeight`).

- Global scale `d()` = `bzg.c = max(1, canvasHeight / 480)` (`d/bzg.java:24`).
- Every bitmap is decoded with `inScaled=false` then scaled by `d()` (`d/bxi.java:f(int)`).
- Text size = `points * d()` px, font = `assets/joystix.otf` (`AirAttackActivity.d()`).
- All entity speeds are `base * game.e() * d()` per frame where `game.e()` is the difficulty
  ratio (below); all spawn distances are fractions of `width` (`bzg.d()`).

**Difficulty speed ratios** (`d/buz.java` spawn helper + `Game.e()`, `Game.f()`):
| Difficulty | `game.e()` | set by |
|---|---|---|
| Easy | `0.13333334` | `Game.n()` |
| Hard | `0.17777778` | `Game.o()` |
| Classic ("BottomLess") | `0.15111111` | `Game.p()` |

`Game.f()` is a *constant* `0.17777778f` (always the Hard ratio) used for gun/rocket speed
(`d/Game.java:77-79`).

Terrain: `bve` is created with ground fraction **0.16** of screen area
(`Game` constructor: `bve.a(w, h, 0.1599999964237213d)`).

---

## 2. Rendering architecture

- Pure Android **SurfaceView + Canvas** software rendering (no libGDX). Verified:
  `AirAttackView extends SurfaceView`, game thread = `GameUiController extends Thread`
  named `"AirAttack-GameThread-GameUiController"` (`dk/logisoft/airattack/AirAttackView.java:33`,
  `ui/GameUiController.java:127`).
- Frame composition (`Game.a(Canvas)`):
  1. Terrain composite (`bzf` = `background.png` stretched to screen + dynamic terrain bitmap,
     drawn full-screen) — `d/bzf.java:a(Canvas)`, background bitmap from `bxi.b(w,h)` (drawable
     `background` 2131165186).
  2. Particle system (up to 2500 particles, `d/bxc.java`).
  3. Entity lists in fixed z-order (`Game.a(Canvas)` `d/Game.java:236`):
     `i` (misc: texts, crates, fallout, fire), `d` aircraft, `e` bombs, `f` ground units,
     `g` ground effects, `h` (unused `bvx` list), then dig-mode shovel overlay.
  4. HUD (lives icons) / menu overlay / dim overlay (`byl`, `GameUiController.a(Canvas)`).
- Terrain is a per-pixel `int[]` + ARGB_4444 bitmap; digging modifies pixels directly and
  recomposites dirty rects (`d/bzf.java`).
- Objects draw with `Canvas.drawBitmap` + Matrix (flip by facing `f()`, rotate by `G()` radians
  around center) — `d/bzg.java:a(bwh)`.

## 3. Game loop & states

`GameUiController.run()` loop → per frame `k()`: dispatch queued inputs (`o()`), update
(`GameStateController.d()`), draw (`GameUiController.a(Canvas)`), sleep
(`GameStateController.f()` sleeps until `nextFrameNanos`).

Frame time targets (`GameStateController.s()/w()/u()`, `d/GameUiController.java` run loop):
| State | frame budget |
|---|---|
| `PLAYING`, `PLAYING_WAVE_READY` | `now + 40 ms` (**25 FPS**) |
| `WELCOME`, `GAMEOVER` | `now + 100 ms` (10 FPS) |

States (`GameStateController.State`): `WELCOME`, `PLAYING`, `PLAYING_WAVE_READY`, `GAMEOVER`.

Pause: on window-focus loss (`AirAttackView.onWindowFocusChanged`) or surface destroy the
thread waits (`GameUiController.f()`/`b()`); resume via touch/key (`bzi` handlers call
`g()` when paused). No in-game pause menu.

## 4. Screens & UI flow

1. **Loading** — layout `main` (2131361807) shows `LoadingImageView`: `loadingimage_480.png`
   if surface height ≤ 480 else `loadingimage_720.png`, stretched to fill
   (`dk/logisoft/views/LoadingImageView.java:46`). Activity ready after ≤ 8 s timer
   (`AirAttackActivity.o()`, `buo` 8000 ms).
2. **WELCOME / main menu** — the live game world (fresh terrain + gun) renders behind
   horizontal menu buttons centered at `y = height/2, bottom = height - adBannerHeight
   (- 7% height when no ads)` (`GameUiController.I()`). Buttons are bitmap sprites
   (`bxm` + `byp` icon table), click = mouseclick.ogg (`bxg.h()`, `d/bxm.java:39`).
   Menu (`GameUiController.q()`):
   - **Play** (`button_play.png`, id 22) — first launch shows Help pages (pref
     `prefKeyShowHelpPagesDialogueHasBeenShown` 2131493011), afterwards → difficulty menu.
   - **Highscores** (`button_highscores.png`, 24) → `HighscoreActivity` with category
     `bzx.a()` and title `bzx.b()`.
   - **Help** (`button_controls.png`, 19) → help pages overlay (`d/bym.java`).
   - **Settings** (`button_settings.png`, 25) → `PreferenceActivity`.
   - **Submit Highest Score and Exit** (`button_exit.png`, 3) — exits app (`GameUiController.p()`).
3. **Difficulty menu** (`GameUiController.H()`): **Classic Game** (`button_bottomless.png`, 21),
   **Easy Game** (`button_easy.png`, 17), **Hard Game** (`button_hard.png`, 18),
   **Generate New Terrain** (`button_terrain.png`, 5), **Back** (`button_prev.png`, 20).
   Generate New Terrain → `GameStateController.c()` regenerates the whole world.
   Last difficulty is persisted (`PREF_KEY_LAST_DIFFICULTY`, `d/bzx.java`).
4. **Help pages** (`d/bym.java`) — 5 full-screen pages, prev/next/ok:
   `move.jpg`, `jump.jpg`, `fire.jpg`, `dig.jpg`, `background.png`(+hints). Titles/texts =
   strings `help_title_*` / `help_text_*` (Walking/Jumping/Shooting/Digging/Hints).
5. **Settings** (`res/xml/preferences.xml`): **Sound** checkbox (`prefKeySound`),
   **Options for controlling walking** List (`gestures` default / `accelerometer`,
   `prefKeyControls`), **Accelerometer Sensitivity** 10..1 (default 5, `prefKeyAccelerometerSensitivity`),
   **Max tap time to shoot** 700/600/500/400/**300 (default)**/200 ms (`prefKeyWalkShootCutoff`),
   **Particle Density** most/many/**medium**/lower/lowest (`prefKeyParticles`).
6. **In-game HUD** (`d/byl.java`): top-right row of `soldier_small.png` icons = remaining gun
   lives (`Game.o`), icon height `3*h/480` scaled. Floating in-world texts via `bwa`.
7. **Game over** — dim overlay (62% black, `byl.a()`) + same menu buttons over the last frame
   (`GameUiController.a(Canvas)` case GAMEOVER).
8. **Score dialog** (`d/byy.java`, layout `score_dialog`): after game over, shows
   `"Your score: N (waves)"`, rank line (`"You achieved the rank of X"` / next-rank info,
   10 ranks `Beggar…Freedom Fighter`, array `ranks`), OK (`score_dialog_ok`) → restart flow.

### Highscores (`dk/logisoft/highscore/*`)
- Score = **waves completed** (see §9). Local best per category stored in default
  SharedPreferences key `prefKeyAllTimeGreatestScore2<category>` + MD5 signature
  (`HighscorePreferenceManager.c/d`, salt in `d/cci`-style constant).
- Category (`d/bzx.java`): TV → `"42"+difficulty`; screen height ≥ 480 → `difficulty`;
  else `"<width><height><difficulty>"`.
- `HighscoreActivity` dialogs: **name dialog** (`cax.a`, string
  "Please choose your name for the highscore:", shown when `highscorename` pref empty),
  **radius dialog** (`caz.a`: highscore *radius* = Global / Country / City / ZipCode, pref
  `prefkeyhighscoreradius`), **location unavailable** dialog.
- Online lists fetched from `http://fourpixelsgames.com/highscore/php/getHighscores.php`
  (`d/cai.java:43`) and rank thresholds from `getRanks.php` (`d/can.java`).
  **For the rebuild: treat online highscores as dead — keep local best + name entry.**
- Google Play Games sign-in/leaderboards (`dk/logisoft/gameservices/basegameutils`) — ads-era,
  **drop from rebuild**.

## 5. World / terrain

Generated per game by `d/bve.java` + `d/bzf.java` (heightmap `d/bzh.java`):
- Ground occupies **16%** of screen area; top of ground between `4/5·h` and `19/20·h`.
- **Midpoint displacement** hills: `bve.e(0, w-1)`, roughness `f` = random pick of
  `{1, 2, 4, 6, 8, 25}` (`bve.a()`), displacement `(rnd(span) - span/2) / roughness`.
- Grass: top 7 px of every column randomly colored from `grassColors`
  (9 greens, e.g. `0xff336600…0xff669900`).
- **Houses**: `house.png` placed at local terrain minima (1..3 stacked floors from
  `houseFoundationColors`), spaced `rnd(300..1600)+100` px (`bve.c/d()`).
- **Trees**: `tree1-3.png` random pick (`bxi.f()` = `rnd(8)` incl. stumps/bushes), scale
  `0.45..0.55` (`0.5 - rnd()*0.1`, `bve.a(int,Bitmap)`).
- Heightmap lifted/lowered until ground area == 16% (`bve.i()/j()`).
- Water: in Easy/Hard the area **below the terrain silhouette** is not solid (entities falling
  past screen bottom are removed; gun drowns). Classic/BottomLess sets `bzf.a(true)`
  (`m=true`) making everything below screen bottom solid — "no water" (`Game.a(boolean)` →
  `GameStateController.m()/n()/o()`).
- Digging (`bzf.a(x, y, radius, op, removeLoose)`): op 1 = carve circle (pixels → 0) with
  flood-fill removal of loose patches within `radius+15` (15‰/20‰ helpers `bzf.g()/h()`),
  op 2 = mark `-22016`, op 0 = darken 0.7× (scorch).

## 6. Player gun (`d/bwm.java`)

- Spawned at x = `width/2`, y = 0 (screen top), **falls from the sky onto the terrain**
  (`Game.a(bwm,int)` → `bwm.h()`: `a(width/2, 0, true)`).
- Sprite: `soldier11/12` walk cycle (frame = `|x / (8·d())| % 2`); multiplayer skins 2..4 use
  `soldier21/22`, `soldier31/32`, `soldier41/42` (`d/bxi.java:a(bwh)` group table `bxi.m`).
- Hit points **80**; regenerates **+1 hp/frame** after damage (`d/bwt.java:d()`); damaged gun
  blinks (odd frames skipped) and shows `Taking a deep breath` text (`in_game_taking_a_deep_breath`).
- Speed multiplier `v = Game.f()·15 = 2.667` (`bwm.a(...): this.v = game.f()*15.0f`).
- **Lives**: `Game.o` starts at **3** (`Game.B = cdy.K ? 1 : 3`, `cdy.K=false` → 3).
  Consumed: 1 at initial spawn, 1 per respawn (`bwm.j()`); when destroyed with 0 left the gun
  is removed → game-over countdown. HUD shows `Game.o` icons.
- **Walking** (`bzi.a(GameStateController, events)` + `bwm.a(int)/Q()/R()`): horizontal speed
  `O = ±1.2` → `1.2 · 2.667 · d()` ≈ 3.2 px/frame at 480p; gun snaps to terrain surface while
  walking (`bwh.d(float)`, surface search depth = `house.png` height/2).
- **Jumping** (`bwm.a(float dx, float dy)` = swipe): max **2 jumps** per airborne sequence
  (`b = c = 2`; Multi-Jump Boots crate → `c = Integer.MAX_VALUE` = unlimited).
  Impulse vector = swipe (dx,dy) normalized to magnitude `p + 2.6` (normal) or `p·2.6 − 0.8`
  (last jump), where `p = min(|dy/dx|, 3)/4 + 1` (`bwm.a(float,float)`). Jump integration
  `bwm.O()`: quadratic decay `M -= M²·0.05`, `N -= N²·0.05`, gravity `N += 0.2` (airborne) /
  `0.1`; jump ends when horizontal and vertical moves are both blocked. Fall velocity
  (`bwm.d()`): `N = min(2, N + 0.2)` per frame, applied as `N · v · d()`.
  If the gun falls below screen bottom → **drown**: splash.ogg (`bwt.K()`) + 60-frame sink.
- **Rocket weapon** (`dk/logisoft/airattack/objects/weapons/RocketLauncher.java`):
  - `b = 1` rocket "in the air" allowed (Extra Rocket crate → `b = 2`, `j()`).
  - Fire: `e()` — only if `used < b` and **≥ 200 ms** since previous shot; spawns `bwq` at
    (launcher.x, launcher.y + 4) toward last aim point; **rocketlaunch.ogg** (`bxg.c()`).
    Rocket returns to ammo when it explodes (`bwq.b(boolean)` → `h()`).
  - Aim: launcher angle = `atan2(dx, dy)` to last tap / dig-cursor (`b(int,int)`, `bxd`).
  - **Armor Piercing Rockets** crate → `f = true` (bwq passes through aircraft/soldiers/bombs
    without exploding; `bwq.i`).
  - Upgrades lost on gun respawn, random rolls in `bwm.P()`: 1/3 lose boots, 1/2 lose armor,
    always lose 1 extra rocket (texts `lost_multi_jump_boots` / `lost_penetrating_rockets` /
    `lost_one_rocket`).
- **Dig cursor** (`d/bxd.java`, sprite `cursor.png`): in dig mode follows finger, limited to
  `90‰` width from launcher; gun aims at it. Dig-mode visual: `shovel.png` above gun +
  dashed circle radius **110** (`Game.a(Canvas,f,f2)`, gated on `bzi.c`).

## 7. Touch / controller input (`d/bzi.java`, thresholds from `AirAttackActivity.r()`)

- `bzi.a(density)` sets: jump/swipe threshold `h = 2500·density²` px², dig-start radius
  `i = 1600·density²` px². `bzi.a(cutoffMs)`: tap window `g = cutoff·10⁶ ns`,
  walk-start delay `f = (cutoff − 100)·10⁶ ns` (default cutoff 300 ms → 300/200 ms).
- **Tap** (< tap window) anywhere → fire rocket at tap point.
- **Hold** (> tap window) away from gun → walk toward finger (`bwm.a(±10000)`).
- **Swipe** (move > `h` px within 1 s of touch-down) → jump with impulse (dx, dy).
- **Touch on gun** (within `i` px of gun) held **> 300 ms** → **dig mode**; drag digs a tunnel
  (path steps of `4‰` width, `GameStateController.a(x1,y1,x2,y2)`, digging.ogg at end,
  `GameStateController.f = (int)(d()·4)`).
- Moving > 110 px from gun cancels dig mode.
- **Accelerometer mode** (`bxk`): tilt walks (sensitivity pref), tap fires; tap window set to
  100000 ms (always fire).
- **Gamepad/DPad** (`d/bzm.java`, `JoyPadHandler`): left stick = walk/jump (stick flick up =
  jump, `bzm.b(...)`), menus navigable by DPad keycodes (button ids are keycodes 3,5,17..25),
  gun hole-dig flags `m()`/`c(boolean)` are gamepad-only.
- Trackball supported (`AirAttackView.onTrackballEvent`).

## 8. Entities

Base class `bwh` (position top-left `t,u`, center `v(),w()`, size `D()×E()`, rotation `G()`,
speed multiplier `v`, terrain collision `B()`, bounding-box collisions `a(bwh)`).
Ground-unit base `bwt` (hp 80, regen, death anims).

### 8.1 Aircraft (`d/bvk.java` base; transports `bwl`, choppers `bvz`)
Spawn (`buz.a(int,int,int,boolean)`, x from `buz.g()`):
- x off-screen: `±(600 + 50·wave + rnd(600 + 50·wave)) + 100·d()` beyond edge
  (`iA = wave*50+600`; direction toward screen, `l = ±1`).
- y: transports/bombers `rnd(band)`, choppers mid-band `rnd(band/2)+band/2`, paradropper
  `rnd(band/3)`; `band = max(height/2 − planeH, highestTerrain − 2·planeH) − adBannerHeight`.
- Speeds: transport `e()·(rnd(15)+20)`; rocket chopper `e()·(rnd(12)+25)`; bullet chopper
  `e()·(rnd(10)+33)`; supply plane `e()·14`. "Fast" blue-star plane: **×1.6** (`bvk.a(boolean)`).
- Transport drop interval: `c(160)` → a drop every `rnd(160)·2` frames (`bvk.k()/n()`).
  Cluster plane ×1.3, paradropper ×2.35 (values 208 / 376).
- **Upgrade stars** bought from wave budget (`buz.a(int,int)`): flak 0–2 (`bvk.a(int)`,
  blackstar icons), firerate 0–3 (`bvk.b(int)`, interval `base/2^level`, redstar icons),
  fast once (bluestar). Icons drawn above plane every 6 px (`bvk.c(Canvas)`).
- **Bullet hit** (`bvk.a(bwq)`): if already crashing → full explosion. If the plane has
  flak (`flak ≥ 1`) and is off cooldown (`h == 0`) → the bullet merely explodes on the
  hull; the cooldown is `215 − 2^flak·35` frames, i.e. **180 / 145 / 75** for flak levels
  **0 / 1 / 2** (deflection only applies at level ≥ 1). Otherwise
  `rnd(crashOnHitProbability=8) == 0` → catch fire and crash (`c()`), else immediate
  fireball `c_()` (**crash.ogg**).
- **Crash** (`bvk.c()/g()`): spin `c = 0.01`, `e = 1.1..1.4`, drift `±0.01`; on end:
  1/3 → fireball (**crash.ogg**), else terrain crash: crater + **crashland.ogg**.
  **Pilot eject**: `rnd(pilotEjectProbability=4) == 0` → spawn `bvu` pilot with parachute
  (see 8.3).
- Plane→gun proximity: crashing/hovering plane touching the gun damages it (`bvk.e()` → `gun.g()`).

Plane types (`buz.a(int,int)` / `bvn,bwe,bvs,bws,bvp,bwi`). The type roll is
`rnd(7)`; a roll of **6 becomes the bomber (type 0) 50% of the time, otherwise it
re-rolls `rnd(6)`** (0–5):
| roll | class | sprite | attack |
|---|---|---|---|
| 0 | `bvn` | `bomberplane.png` | drops `bomb.png` bombs (`bwp`) |
| 1 | `bwe` | `napalmbomber.png` | drops `napalmbomb.png` (`bwd`) → 4 fire fragments `bwc`, **napalmexplosion.ogg** |
| 2 | `bvs` | `clusterbomber.png` | drops `clusterbomb.png` (`bvr`) → 3 fire patches `bvv`, **clusterbombexplosion.ogg** |
| 3 | `bws` | `rocketchopper1-4.png` (25 ms anim) | hovers near gun, fires `rocket.png` bullets (`bwr`, speed `e()·4`), **rocketlaunch.ogg**, aim jitter ±25 |
| 4 | `bvp` | `bulletchopper1-4.png` (25 ms anim) | hovers near gun, fires `bullet.png` bullets (`bvo`, speed `e()·4.5`, interval 8), **gunfire.ogg**, aim jitter ±25 |
| 5 | `bwi` | `paradropper.png` | drops **parachuting bomb-carriers**: 1/4 gas carrier `bwb`, 3/4 dud carrier `bwk` |

- **Chopper hover** (`bvz`): at screen edge locks onto nearest gun, bobs vertically
  (`j = (rnd(3)−1)/1.5` per 10 frames, clamped to terrain/air-top), after 100 frames fires
  while `E < 30`, leaves at `E == 0`.
- **Supply plane** (`bxa`, sprite `supplyplane.png`): spawns every 4th wave at very top,
  drops one supply crate when crossing the middle of the map (once).

### 8.2 Projectiles
- **Player rocket** `bwq` (`bwo` base): sprite `rocket.png`, speed per frame
  `dir · f5 · (10·f5) · d()` with `f5 = Game.f()·6 = 1.0667` → ≈ `11.4·d()` px/frame;
  explosion radius / crater `10‰` width; **rocketexplosion.ogg** on any impact.
  Trail particles behind tail. Armor-piercing ignores hits (`bwq.d()`).
  Chain-reacts: dud bombs within crater radius are force-detonated (`bwq.a()`).
- **Chopper bullets** `bwr` (rocket.png, radius 10‰, speed `e()·4·10·d()`), kill any ground
  unit on touch.
- **Chopper rockets** `bvo` (bullet.png, radius 2‰, speed `e()·3.5..4.5`), kill ground units
  except shooter; terrain impact → `bullethitsground.ogg` + 2‰ crater.
- **Grenade** `bvy` (sprite `grenade.png`, from dud-bomb carrier): bounce coefficient 2.0,
  fuse **5000 ms**, explode radius `45‰` width, **clusterfragmentexplode.ogg**.

### 8.3 Parachuting ground units (`d/bvu.java` + subclasses; base `bwt`)
All parachute down attached to `bwj` (parachute.png) and land by feet-touching-terrain →
detach + snap up (`A()`). Free-falling > **9.5 frames** then hitting terrain = death on impact
(`bvu.d()` case 0 → `g()`); that is how shot-off parachutes kill their rider.
- **Wounded pilot** `bvu` — sprite `enemypilot_injured1/2`; ejects from crashing planes
  (25%). Parachute.ogg on spawn + "Wounded Pilot - Take him Captive!" text. Horizontal drift
  `(rnd(5)−2)/10` re-rolled every 150 frames. **Touching the gun (or another ground unit) =
  capture**: pilot removed, **pilotcapture.ogg**, text "Prisoner Exchange - Extra Life!",
  `Game.h()` → **+1 gun life and gun respawn** (`d/bvu.java:a(bwt)`, `Game.h()` = `o++; q.a()`).
- **Gas-bomb carrier** `bwb` (extends bvu) — sprite `paratrooper1/2`; text
  "Paratrooper - beware!" on spawn; drifts **toward the gun** at `(rnd()/6 + 0.15)`;
  touching the gun **kills it** (`bwtVar.g()`); 1/80 chance per frame of blood particles while
  falling.
- **Dud-bomb carrier** `bwk` (extends bvu) — sprite `paragunner1/2` + attached `paragun.png`
  rocket launcher (`bxe`); drift `(rnd(5)−2)·2/10`; harmless on touch; while falling/standing,
  1/200 chance per frame when gun is near: **fire rocket at gun** (gunfire.ogg) or (1/2)
  **throw a grenade**.
- All three have hp 80 + regen; killed by explosions/bullets/fire/gas like any ground unit
  (**ooh.ogg** on death, `bwt.a(boolean)`).

### 8.4 Bombs (`d/bvm.java` base + subclasses)
- Fall at constant `e()·30·scale·d()` px/frame while spinning `+0.1 rad/frame`
  (`bvm.a(...): v = e()·30`, `bvm.d(): b(0.1f)`).
- **1/80 chance to be a DUD** (`bvh.a(80)==0`): a ground-unit touch starts a **3 s
  ticking fuse** (75 ticks at 25 Hz; `bvm.e()` counts `2 - elapsed_seconds` down to
  **−1**, so the on-bomb countdown shows 2, 1, 0 — an earlier "2 s" reading misread
  the display). It plays **dudbombticking.ogg** each second and explodes normally
  after; a touch only arms the fuse, it does not detonate early.
- Normal ground hit: crater radius `25‰` width flood-dug in terrain, all ground units in
  radius killed (`Game.a(x,y,radius)`), explosion particles from sprite palette,
  screen shake/flash hooks, **bombexplosion.ogg**.
- Bomb touching a ground unit mid-air: kills it, explodes without crater.
- Sub-classes:
  - `bwp` plain bomb (`bomb.png`).
  - `bwd` napalmbomb (`napalmbomb.png`): burst → 4 × fire fragment `bwc`
    (**napalmexplosion.ogg**). `bwc` = flame patch (invisible sprite, particle-rendered):
    kills ground units on touch, spits fire particles every 4 frames, shrinks (1/5 chance
    −1 px height per frame), dies at height ≤ 3.
  - `bvr` clusterbomb (`clusterbomb.png`): burst → 3 × fire patch `bvv`
    (**clusterbombexplosion.ogg**). `bvv` = `fragment.png` sprite projectile: random radial
    speed `3..4.5`, gravity `+0.15/frame`, bounces (restitution `/1.5`,
    **clusterfragmentbounce.ogg** first 10 bounces), kills ground units, dissipates into
    terrain (1/2 chance per ground contact) with `20‰` crater + **clusterfragmentexplode.ogg**.
  - `bvw` gas bomb (`gasbomb.png`, high-altitude): burst → 6 × gas cloud `bvx`
    (**gasbombexplosion.ogg**); ground hit → particles + **clusterfragmentexplode.ogg**.
    `bvx`: invisible, lifetime `rnd(250)+650` frames, green gas particles every 4 frames,
    poisons ground units on touch (`bwt.N()` → hp drain → death).
  - `bwf` **nuke** (`nuke.png`, dud → `nuke_dud.png`, high-altitude): falls slower
    (`e()·18`, scale 0.8). Air-burst (shot by player): particles +
    **clusterfragmentexplode.ogg**; it **always disarms** — the decompiled fuse check
    is `bvh.a(1) == 0`, which `nextInt(1)` makes always true (an earlier 50% reading
    was wrong), so it becomes a dud ("Disarmed! Get the warhead!"). If the gun touches
    the dud a supply crate drops from 250 px above ("Warhead traded on black market!",
    **supplycratepickup.ogg**). Ground hit →
    **uranium detonation** `bwg`: frame 1: flash + crater `75‰` + **nuke_part1.ogg**;
    frame 50: **nuke_part2.ogg** + 4 fire fragments + crater `1.8·75‰` + text
    "Depleted Uranium Polution. Clean before it spreads."; frames 60/70: craters
    `1.9·75‰` / `2·75‰`; fallout particles rise; **kills all ground units inside radius J**
    each frame (J grows 75‰ → 150‰); gone at frame 180.

### 8.5 Supply crates (`d/bwu.java`, sprite `supplycrate.png`)
Dropped by supply plane and dud nukes. Fall; picked up by gun touch. 4 equal-random types
(strings `supply_crate_*`), all play **supplycratepickup.ogg**:
1. **EMP Explosion** (`bwv`): every aircraft on screen immediately explodes (`Game.g()`).
2. **Extra Rocket** (`bww`): rocket ammo `b++` (max 2 while armored).
3. **Armor Piercing Rockets** (`bwx`): if already armored → acts as Extra Rocket instead
   (crate sprite label swaps, `bwu.f = b`).
4. **Multi-Jump Boots** (`bwy`): jump count `c = MAX` (unlimited jumps).

### 8.6 Misc objects
- Floating texts `bwa`: lifetime **100 frames**, rise 1 px/frame, one-time texts deduplicated
  by a static HashSet; sizes: wave announce 48, bonus-wave announce 24, in-game messages 12.
- Fallout cloud `bwg` (see nuke) — wave is not complete while it lives.

## 9. Wave system (`d/buz.java`)

Wave counter `bzy` (obfuscated counter: value stored as `(b−d)/c` to resist memory scans).
Wave flow:
1. Game start (`GameStateController.v()`): `buz.b()` → wave 1.
2. **Every `buz.b()` call = next wave**: `wave++`, then `d()`:
   - announce text `"Wave" + " " + N` (48 pt, `in_game_wave_prefix` + `in_game_wave`) at
     screen center − 60 px, **nextwave.ogg** (`bxg.m()`), GC.
   - spawn **`(int)pow(N, 1.12)` planes' worth of budget** (`buz.a(int)`):
     - loop: group size `A = rnd(budget)+1`, per-plane cost `B = rnd(budget)+1`, retry while
       `A·B > budget`; remaining budget = `budget − A·B`.
     - each `a(remaining, B)` picks **one plane type** (`rnd(7)`; a 6 becomes the bomber 50% of the time, otherwise re-rolls `rnd(6)`) and spawns
       `B` planes of it (via `a(B, type, flak, firerate, fast)`), then upgrades are bought:
       while `remaining ≥ B` and `rnd(10) < wave`, up to 10 rolls: roll `rnd(5)`:
       `≤1 && flak<2` → flak++; `≤3 && firerate<3` → firerate++; `==4 && !fast` → fast;
       each costs B from budget; combined 4 or 6 stars cost one extra B.
     - recurse with remaining budget until 0.
   - **every 4th wave** (`N % 4 == 0`): additionally spawn a supply plane (`buz.h()`).
3. **Wave complete** (`buz.c()` = `Game.i() == 0 && !Game.m()`): all aircraft resolved
   (spawned − destroyed == 0) **and** no falling nukes/gas bombs/uranium fallout left.
   Then 40 frames (1.6 s) → `PLAYING_WAVE_READY` → next wave.
4. **Bonus wave**: when `wave == g` (initially **6**): no planes spawn; text
   "High Altitude Bomber Detected" (24 pt) shows for 100 frames, then `f` bombs fall from
   **y = −25** (above screen): **40% nuke (`bwf`), 60% gas (`bvw`)** (`bvh.a(5) <= 1`),
   x random. `f` starts at 1 and grows +1 per bonus wave (Easy caps it at **3**; Hard/Classic
   unbounded). Next bonus wave `g += rnd(4) + 3` (i.e. +3..6).
5. **Game over**: gun destroyed and `Game.o == 0` → gun removed → **40 frames (1.6 s)** →
   `t()`: gameover.ogg music, score dialog. **Score = `wave − 1`** (completed waves) —
   `GameStateController.t()` passes `k().a() − 1`; dialog prints "Your score: N (waves)".
   Planes destroyed (`Game.j()`) is only reported to Google Games (drop).

## 10. Sound trigger map (all 26 files in `res/raw`)

SoundPool manager `d/bxg.java` (26 loads, 6 concurrent streams, play volume 1.0, priority 1,
loop 0). MediaPlayer music `d/bxh.java`.

| ogg | trigger | call site |
|---|---|---|
| titlesong.ogg | menu music (restarted every time WELCOME entered) | `bxh.b()` ← `GameStateController.b(boolean)` |
| gameover.ogg | game-over music | `bxh.c()` ← `GameStateController.t()` |
| rocketlaunch.ogg | player fires rocket | `RocketLauncher.e()` → `bxg.c()` |
| rocketlaunch.ogg | rocketchopper fires | `bws.m()` → `bxg.k()` |
| rocketexplosion.ogg | player rocket explodes (planes/pilots/bombs/terrain) | `bwq.d()`/`bwo.a()` → `bxg.d()` |
| gunfire.ogg | bulletchopper fires | `bvp.m()` → `bxg.l()` |
| gunfire.ogg | paragunner (dud carrier) fires rocket at gun | `bxe.a()` → `bxg.l()` |
| bullethitsground.ogg | enemy rocket terrain impact | `bwo.a()` (bvo branch) → `bxg.r()` |
| bombexplosion.ogg | bomb ground explosion | `bvm.a(boolean)` → `bxg.j()` |
| bombexplosion.ogg | flak plane deflects a bullet | `bvk.b(bwq)` → `bxg.j()` |
| clusterbombexplosion.ogg | cluster bomb (`bvr`) bursts into fire patches | `bvr.a(boolean)` → `bxg.n()` |
| napalmexplosion.ogg | napalm bomb (`bwd`) bursts into fragments | `bwd.a(boolean)` → `bxg.i()` |
| clusterfragmentexplode.ogg | gas bomb air burst / nuke air burst / grenade / fire dissipating | `bvw.a()`, `bwf.a()`, `bvy.e()`, `bvv.a()` |
| clusterfragmentbounce.ogg | fire patch bounces (first 10 bounces) | `bvv.d()` → `bxg.t()` |
| gasbombexplosion.ogg | gas bomb bursts into clouds | `bvw.a(boolean)` → `bxg.z()` |
| dudbombticking.ogg | dud bomb fuse starts / each second | `bvm.g()`/`e()` → `bxg.p()` |
| crash.ogg | plane explodes mid-air (fireball) | `bvk.c_()` → `bxg.g()` |
| crashland.ogg | plane crashes into terrain | `bvk.g()` → `bxg.u()` |
| ooh.ogg | any ground unit dies (soldier/pilot/gun) | `bwt.a(boolean)` → `bxg.e()` |
| splash.ogg | gun falls below screen (drowns) | `bwt.K()` ← `bwm.d()` case 1 |
| jump.ogg | **loaded (`bxg.D`) but never played** — vestigial [VERIFY: silent jump is original behavior] | — |
| parachute.ogg | pilot/parachutist spawn | `bvu.a(...)` → `bxg.v()` |
| pilotcapture.ogg | pilot captured (extra life) | `bvu.a(bwt)` → `bxg.s()` |
| digging.ogg | dig gesture finished | `GameStateController.a(x1,y1,x2,y2)` → `bxg.w()` |
| nextwave.ogg | wave announcement | `buz.d()` → `bxg.m()` |
| nuke_part1.ogg | uranium detonation, phase 1 | `bwg.a()` → `bxg.x()` |
| nuke_part2.ogg | uranium detonation, spread phase | `bwg.c()` → `bxg.y()` |
| supplycratepickup.ogg | crate picked up / warhead crate spawns | `bwv/bww/bwx/bwy`, `bwf.d()` → `bxg.q()` |
| mouseclick.ogg | menu button click | `bxm.b()` → `bxg.h()` |

Music toggling: settings Sound checkbox → `bxh.a(boolean)` + SoundPool `bxg.a(boolean)`.
Pause stops music (`bxh.e()`), resume restarts (`bxh.f()`).

## 11. Game over / survivability rules

- The player dies when the **gun** dies: hp 80 reaches 0, or below-screen drown.
- Gun damage sources: bombs (direct hit/blast radius 25‰), cluster fragments & fire patches
  (`bwc`/`bvv` touch = instant kill), gas clouds (poison drain), gas-carrier landing on gun,
  grenades (45‰ blast), chopper bullets/rockets, crashing planes touching the gun, uranium
  fallout radius.
- Pilot capture while the gun is dead respawns a gun (prisoner exchange).
- Everything else (planes, bombs) is survivable; soldiers/pilots regen hp.

## 12. Ads / analytics / services — EXCLUDED from rebuild

Present in the APK but **not part of gameplay**; do not rebuild:
- AdMob/GMS Ads (`com.google.ads`, `AdActivity`, `dk/logisoft/ads/*` — `AdSet`,
  `GlobalAdHolder`, `LargeAdActivity`, `OwnAdView`, wrappers `bsu/bsv/btp/buk`).
  Note: the ad banner offset (`d/btu.java`) subtracts from plane spawn Y (`buz.a(...)`);
  with ads removed it is 0.
- Firebase analytics/ads, GMS analytics, Crashlytics/Fabric, tagmanager.
- Google Play Games (`dk/logisoft/gameservices/basegameutils`, achievements/leaderboards).
- Online highscore/rank servers (`fourpixelsgames.com`), message-of-the-day (`ccc`/`cbp`),
  "rate the game" dialog (`byu`), "buy the game"/market dialogs (`bxr/bza/bxn/cdu`),
  trial gating (`Game.a = freeTrialVersion = false` in this full APK).
- Multiplayer: `GameUiController` supports multiple guns (`bzr` gun slots 0..19, 4 soldier
  skins); in this build only gun 0 is created (`bzr` constructor) — touch/accelerometer
  single-player. [VERIFY: second-gun join path is controller-only ("Multiplayer: Press any
  key on additional controller to join")].

## 13. Rebuild checklist (mapping to Rust)

- Game state machine + 25 FPS fixed-step loop (40 ms), 10 FPS menus.
- Virtual coordinate scaling `d() = max(1, h/480)` and difficulty ratios above.
- Terrain: heightmap midpoint displacement + per-pixel dig bitmap + 16% area constraint.
- Entities & exact formulas: §6–§8 with the constants quoted (all from decompiled sources,
  no invented numbers).
- Wave/upgrade/bonus logic §9 (the "wave budget → planes + upgrade stars" algorithm is the
  heart of difficulty progression).
- Sounds per §10; music: titlesong on menu, gameover on death (both non-looping restarts).
- Highscores: local per-(difficulty[,resolution]) best + name; drop online/Google parts.
- Settings: sound, controls mode, accel sensitivity, tap-time cutoff, particle density.
- Input: tap-fire, hold-walk, swipe-jump, press-gun-dig (§7); gamepad optional.

## 14. Known gaps / [VERIFY]

- `jump.ogg` loaded but never played — kept silent to match the APK byte-for-byte. [VERIFY]
- `bwt.K()` splash/drown path only reachable for the player gun; soldiers falling off-screen
  are silently removed (`bvu.d()` case 1). [VERIFY: no other splash triggers exist]
- `hostilePilotProbability` (=4) is loaded and validated but unused in logic. [VERIFY]
- Jump integration feel (`bwm.O()` quadratic decay + 0.2 gravity) is transcribed exactly but
  should be play-tested against the original. [VERIFY]
- `bvk.a(bwq)` flak cooldown uses `215 − 2^flak·35` frames (145/75) — unusual but exact. [VERIFY]
- Wave grouping (`buz.a(int,int)`) spawns `B` planes per call and consumes budget for
  upgrades; emergent plane count per wave ≈ `(int)pow(N,1.12)`. [VERIFY against original]
- Multiplayer gun slots and gamepad dig flags (`bwm.m()/c()`) are dormant on touch devices. [VERIFY]
