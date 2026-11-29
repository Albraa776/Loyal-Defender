# Loyal Defender enhancement profile (v1.0.2)

The original game rules live in [GAME_SPEC.md](GAME_SPEC.md) and are still
enforced by the rust-anything parity suite (`parity/cases.jsonl`, 882 cases).
This page documents the deliberate *enhancement* deltas requested for the
modern rebuild — everything not listed here still follows the original.

## Android 9 startup crash (fixed)

Symptom: on a Samsung Galaxy S8 running Android 9 (SM-G950USQU8DUJ1), the app
installed but instantly showed "Loyal Defender keeps stopping". Logcat showed:

```
java.lang.UnsatisfiedLinkError: ... couldn't find "libloyaldefender.so"
    at io.github.albraa776.loyaldefender.MainActivity.<clinit>
```

Root cause: **v1.0.0 packaged the native library as `libloyal-defender.so`
while the Java glue calls `System.loadLibrary("loyaldefender")`.** The file
was never found, so the process died before miniquad could start. v1.0.1
renamed the crate/bin to `loyaldefender`, so the APK ships
`libloyaldefender.so` in all four ABIs and the same device works.

v1.0.2 keeps that fix. CI now fails if:

- any ABI lacks `lib/libloyaldefender.so`,
- a hyphenated `libloyal-defender.so` reappears,
- `classes.dex` does not contain the matching `loyaldefender` +
  `loadLibrary` strings.

**Install v1.0.2 (or v1.0.1) over the old install — Android treats it as a
normal in-place update because versionCode increased (3).** If a build from
before v1.0.1 is still on the device it will always crash on launch.

## Player movement

| Rule | v1.0.2 |
| --- | --- |
| Walk speed | `WALK_SPEED = 3.0` (original 1.2 → ~2.5× faster) |
| Start/stop | eased by `WALK_ACCEL = 0.55` ticks toward the target speed |
| Air control | holding a direction steers a jump at `AIR_CONTROL = 0.55` |
| Range | unchanged: the full visible world, no artificial radius |

Implementation: `Gun.walk_speed`, `update_gun`, `update_gun_extras`, and the
pointer-held walk in `game/src/input.rs` (which already re-aims continuously
toward the finger).

## Rockets

- **No firing lock.** Every press launches a rocket immediately; the previous
  rocket no longer has to explode or leave the screen. The old
  `rocket_cooldown` / `rockets_in_air >= ammo` gate is gone.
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

## Player survival

- **Five lives** by default (`START_LIVES = 5`). The HUD shows one soldier icon
  per remaining gun, including the current one.
- **Three enemy hits** destroy the gun (`PLAYER_HIT_POINTS = 3`). Each hit has a
  20-tick grace window so a single burst cannot drain all three. `Event::
  PlayerHit` drives the red flash, shake and "HIT n" label.
- **Healing:** clearing a wave restores all three hit points (and the legacy
  `hp` pool). Hit points also reset on respawn.
- **Damage sources:** enemy bullets/rockets, plane collisions (flying or
  crashing), and toxic gas. **Explosions no longer hurt the player** — bombs,
  napalm, gas bursts, nukes and fire patches only affect enemy ground units.
- **Protection Aura** gift blocks all damage for 30 s.

## Auto-flak at paratroopers

The gun automatically fires a tracer every 10 ticks (~400 ms) at the nearest
enemy ground unit — **descending or already landed** — with a muzzle flash and
`gunfire.ogg`. Three hits kill a paratrooper (`AUTO_BULLET_DAMAGE = 34` against
the unit's 80 hp). Wounded pilots are friendly and are never targeted.

Implementation: `ProjectileKind::PlayerBullet`, `nearest_unit_target`,
`damage_unit`, drawn as a small gold tracer.

## Explosions and aircraft crashes

- All explosion smoke is capped at **≤ 1.8 s** and fades on an eased curve;
  nothing lingers for 3 s.
- Explosions now include fire, a shockwave ring, sparks and scattered metal
  debris.
- **Crashes dive instead of flipping.** The nose tilts smoothly to
  `CRASH_TILT_MAX ≈ 32°` toward the flight direction while the fall accelerates
  from `CRASH_FALL_START` to `CRASH_FALL_MAX`.
- **Ground impact is its own event**: a heavy `ExplosionKind::CrashImpact`
  (fireball + dust wall + ballistic dirt chunks + larger crater), layered with
  `bombexplosion.ogg` and `crashland.ogg`. Midair destruction keeps the
  separate fireball path.
- The player can only be hurt by a plane collision, never by these blasts.

## Gift plane and gifts

- Supply planes **no longer render the crate while flying**. The gift stays
  invisible until the plane is destroyed, then the box drops from the wreck.
- While falling, the box **smashes through any aircraft it touches**.
- When it lands, `Event::CrateLanded` announces the gift: a floating label plus
  a persistent name above the box.
- The gift set replaces the original four crates:

  | Gift | Effect |
  | --- | --- |
  | **Protection Aura** | 30 s invulnerability bubble (blocks every damage source) |
  | **Helper Bot** | A friendly paratrooper bot lands, follows the gun and fires a rocket at the nearest aircraft every 90 ticks; it serves for 60 s |

## Where the switches live

| Area | File |
| --- | --- |
| Constants (speed, hit points, volley, crash) | `core/src/combat.rs` |
| Simulation wiring | `core/src/state.rs` |
| Particles/debris/impact FX | `game/src/fx.rs` |
| Crash tilt, crate label, aura, helper drawing | `game/src/render.rs` |
| HUD (rockets ×N, 3 hit pips, aura timer, 5 lives) | `game/src/app.rs` |
| Gift labels/colours | `game/src/theme.rs` |

Regression tests: `core/tests/game_rules.rs` (`enhancements_*` and the
rewritten `section6_*` / `section8_gift_*` / `helper_bot_gift_*` tests) plus the
existing 882-case parity suite for everything that must stay original.
