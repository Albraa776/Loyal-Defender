# Loyal Defender enhancement profile (v1.1.0)

The original game rules live in [GAME_SPEC.md](GAME_SPEC.md) and remain the
reference for behavior. This page documents the deliberate *enhancement* deltas
shipped in the modern rebuild — everything not listed here follows the original
spec. For a single canonical description of what the v1.1.0 build contains, see
[SHIPPED_PROFILE.md](SHIPPED_PROFILE.md).

## Parity status (what is actually verified)

The parity harness in `parity/` records original behavior, but it is **not a
complete, enforced gate**:

- `parity/cases.jsonl` contains **882 recorded cases**.
- Around **612** of those currently carry recorded results.
- `core/tests/parity_cases.rs` replays a **core subset** of the recorded cases
  against the Rust port in `cargo test`.
- The optional rust-anything gate is **not active** in CI (it only runs when
  `core/.rust-anything-gate-enabled` exists, and that marker is not committed).

So the authoritative automated behavior check today is the workspace test suite,
which includes the replayed core subset — not a claim that all 882 cases are
executed and enforced.

## New in v1.1.0

### Aircraft survivability and damage feedback

- **Three-hit aircraft.** Planes now absorb several hits before they are
  destroyed instead of dropping on the first rocket, giving the flight patterns
  room to read.
- **Hit flash, sparks and smoke.** A damaged aircraft flashes and throws sparks
  on impact, then trails smoke while it is still flying, so its remaining
  health is visible before it comes down.

Implementation: aircraft health and hit handling in `core/src/entities.rs` and
`core/src/state.rs`; particles and screen feedback in `game/src/fx.rs`; sprite
tint/flash and smoke draw in `game/src/render.rs`.

### Animated aircraft

- **Banking and vertical bobbing.** Airframes roll slightly into their heading
  and bob while they cross the map.
- **Spinning rotors and props.** Choppers animate their rotors; propeller planes
  animate their props.
- **Exhaust trails.** Powered aircraft emit a short exhaust trail behind them.

Implementation: `game/src/render.rs` (sprite transforms and frame animation) and
`game/src/fx.rs` (exhaust particles).

### Crash wrecks with physical parts

A destroyed aircraft no longer just disappears into a fireball: the crash sheds
physical wreck pieces that fall, bounce and settle on the terrain, layered with
the smoke and dirt of the ground impact.

Implementation: wreck-part spawning in `core/src/state.rs`; debris/fireball
particles and impact FX in `game/src/fx.rs`.

### Snappier jump

- Higher jump impulse and stronger gravity.
- Faster swipe recognition.
- A short input buffer so a jump pressed just before landing still fires.

Implementation: impulse and decay in `core/src/physics.rs`, gravity constants in
`core/src/combat.rs`; swipe thresholds, jump window and buffer in
`game/src/input.rs`.

### Audio

- All 30 existing sound effects were replaced with remastered versions.
- Dedicated `plane_hit` and `plane_debris` cues were added so aircraft damage and
  wreck impacts are audible.
- New, longer menu and game themes (24 s and 32 s) replace the old loops.

Implementation: playback and lazy music slots in `game/src/audio.rs`; the eager
SFX and lazy music lists in `game/src/assets.rs`; source audio under
`game/assets/sfx/`.

### Save format v2

The save file is now versioned and written atomically (temporary file + rename,
with a `.bak` fallback). v2 records:

- per-difficulty high scores,
- the `tap_ms` setting,
- the particle-density setting,
- `last_difficulty`.

Implementation: `game/src/persist.rs`.

## P0 fixes in v1.1.0

- **Viewport drift no longer restarts a match.** Android inset/window changes
  re-adapt the world in place instead of tearing down the running game.
- **Atomic, versioned saves with a `.bak`.** A torn write cannot wipe progress;
  an older save is migrated rather than discarded.
- **Music survives pause and ducks correctly.** Pausing no longer permanently
  stops the theme, and ducking restores the previous level on resume.
- **Predictive Back disabled.** The activity keeps receiving legacy Back events,
  so the injected Back handling stays reliable on Android 13+.
- **CI fails closed.** Missing artifacts, version drift, or a failed blocking
  check stops the release instead of publishing a partial build.

## Retained modern profile

The following v1.0.x enhancements are still present in v1.1.0.

### Player movement

| Rule | Value |
| --- | --- |
| Walk speed | `WALK_SPEED = 3.0` (original 1.2 → ~2.5× faster) |
| Start/stop | eased by `WALK_ACCEL = 0.55` ticks toward the target speed |
| Air control | holding a direction steers a jump at `AIR_CONTROL = 0.55` |
| Range | unchanged: the full visible world, no artificial radius |

Implementation: `Gun.walk_speed`, `update_gun`, `update_gun_extras`, and the
pointer-held walk in `game/src/input.rs` (which re-aims continuously toward the
finger).

### Rockets

- **No firing lock.** Every press launches a rocket immediately; the previous
  rocket no longer has to explode or leave the screen.
- **Wave-scaled volleys** (`combat::volley_count`):

  | Waves | Rockets per press |
  | --- | --- |
  | 1–5 | 1 |
  | 6–10 | 2 |
  | 11–15 | 3 |
  | 16–25 | 4 |
  | 26–35 | 5 |
  | then | +1 every 10 waves |

  The first rocket leaves on the press; the rest follow 2 ticks apart
  (`VOLLEY_GAP_TICKS`), capped at 24 queued rockets.

### Player survival

- **Five lives** by default (`START_LIVES = 5`). The HUD shows one soldier icon
  per remaining gun, including the current one.
- **Three enemy hits** destroy the gun (`PLAYER_HIT_POINTS = 3`). Each hit has a
  20-tick grace window so a single burst cannot drain all three.
  `Event::PlayerHit` drives the red flash, shake and "HIT n" label.
- **Healing:** clearing a wave restores all three hit points (and the legacy
  `hp` pool). Hit points also reset on respawn.
- **Damage sources:** enemy bullets/rockets, plane collisions (flying or
  crashing), and toxic gas. **Explosions no longer hurt the player** — bombs,
  napalm, gas bursts, nukes and fire patches only affect enemy ground units.
- **Protection Aura** gift blocks all damage for 30 s.

### Auto-flak at paratroopers

The gun automatically fires a tracer every 10 ticks (~400 ms) at the nearest
enemy ground unit — **descending or already landed** — with a muzzle flash and
`gunfire.ogg`. Three hits kill a paratrooper (`AUTO_BULLET_DAMAGE = 34` against
the unit's 80 hp). Wounded pilots are friendly and are never targeted.

Implementation: `ProjectileKind::PlayerBullet`, `nearest_unit_target`,
`damage_unit`, drawn as a small gold tracer.

### Explosions and aircraft crashes

- All explosion smoke is capped at **≤ 1.8 s** and fades on an eased curve.
- Explosions include fire, a shockwave ring, sparks and scattered metal debris.
- **Crashes dive instead of flipping.** The nose tilts smoothly toward the
  flight direction while the fall accelerates.
- **Ground impact is its own event**: a heavy `ExplosionKind::CrashImpact`
  (fireball + dust wall + ballistic dirt chunks + larger crater), layered with
  `bombexplosion.ogg` and `crashland.ogg`. Midair destruction keeps the separate
  fireball path.
- The player can only be hurt by a plane collision, never by these blasts.

Implementation: `core/src/state.rs` (crash/impact events) and `game/src/fx.rs`
(particles).

### Gift plane and gifts

- Supply planes **no longer render the crate while flying**. The gift stays
  invisible until the plane is destroyed, then the box drops from the wreck.
- While falling, the box **smashes through any aircraft it touches**.
- When it lands, `Event::CrateLanded` announces the gift: a floating label plus a
  persistent name above the box.
- The gift set is:

  | Gift | Effect |
  | --- | --- |
  | **Protection Aura** | 30 s invulnerability bubble (blocks every damage source) |
  | **Helper Bot** | A friendly paratrooper bot lands, follows the gun and fires a rocket at the nearest aircraft every 90 ticks; it serves for 60 s |

## Android 9 startup crash (historical, fixed in v1.0.1)

Symptom: on a Samsung Galaxy S8 running Android 9 (SM-G950USQU8DUJ1), the app
installed but instantly showed "Loyal Defender keeps stopping". Logcat showed:

```
java.lang.UnsatisfiedLinkError: ... couldn't find "libloyaldefender.so"
    at io.github.albraa776.loyaldefender.MainActivity.<clinit>
```

Root cause: **v1.0.0 packaged the native library as `libloyal-defender.so`
while the Java glue calls `System.loadLibrary("loyaldefender")`.** The file was
never found, so the process died before miniquad could start. v1.0.1 renamed the
crate/bin to `loyaldefender`, so the APK ships `libloyaldefender.so` in all four
ABIs. CI now fails if any ABI lacks it, if a hyphenated `libloyal-defender.so`
reappears, or if `classes.dex` lacks the matching `loyaldefender` +
`loadLibrary` strings.

**Install v1.1.0 (version code 4) over any older install — Android treats it as
a normal in-place update.**

## Where the switches live

| Area | File |
| --- | --- |
| Constants (speed, hit points, volley, crash) | `core/src/combat.rs` |
| Aircraft health and hit handling | `core/src/entities.rs`, `core/src/state.rs` |
| Jump impulse, gravity and decay | `core/src/combat.rs`, `core/src/physics.rs` |
| Simulation wiring, save model | `core/src/state.rs`, `game/src/persist.rs` |
| Particles/debris/impact FX | `game/src/fx.rs` |
| Aircraft animation, flash, smoke draw | `game/src/render.rs` |
| Input thresholds and jump buffer | `game/src/input.rs` |
| Audio playback and lazy music slots | `game/src/audio.rs`, `game/src/assets.rs` |
| HUD (rockets ×N, hit pips, aura timer, lives) | `game/src/app.rs` |
| Gift labels/colours | `game/src/theme.rs` |

Regression tests live in `core/tests/` (`game_rules.rs` and the replayed parity
subset in `parity_cases.rs`).
