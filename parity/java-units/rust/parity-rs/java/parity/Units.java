package parity;

/**
 * Loyal Defender parity units — clean re-implementations of the decompiled
 * Air Attack behavior, written from the resolved spec constants
 * (docs/GAME_SPEC.md sections cited per method). Every randomness-consuming
 * unit takes an explicit seed so cases are reproducible; the seed drives the
 * exact XorShiftRandom clone the original uses
 * (dk.logisoft.airattack.game.XorShiftRandom, GAME_SPEC §9/§14).
 *
 * Draw discipline: every draw consumes exactly one xorshift32 step (or one
 * xorshift64 step for nextLong/nextDouble). A helper "state int" is threaded
 * through calls: {@code s} holds the pre-draw state; after a draw the caller
 * advances it with {@code s = xorshift32(s)}.
 *
 * public static methods only (rust-anything unit shape).
 */
public final class Units {
    private Units() {
    }

    // ==================================================================
    // JavaRandom — exact XorShiftRandom clone (GAME_SPEC §9, buz/bvh RNG)
    // ==================================================================

    /** One xorshift32 step; every 32-bit production method shares it. */
    public static int xorshift32(int s) {
        s ^= s << 13;
        s ^= s >>> 7;
        s ^= s << 17;
        return s;
    }

    private static long xorshift64(long s) {
        s ^= s << 21;
        s ^= s >>> 35;
        s ^= s << 4;
        return s;
    }

    /** {@code nextInt()} — raw word. */
    public static int rngNextInt(long seed) {
        return xorshift32((int) seed);
    }

    /**
     * {@code nextInt(bound)} for bound > 0 — exact decompiled algorithm:
     * non power-of-two bounds take {@code (word & 0x7FFFFFFF) % bound};
     * power-of-two bounds XOR-fold 32-bit chunks of width = highest bit pos.
     */
    public static int rngNextIntBounded(long seed, int bound) {
        if (bound <= 0) {
            throw new RuntimeException("n must be positive");
        }
        int word = xorshift32((int) seed);
        if (((-bound) & bound) != bound) {
            return (word & 0x7FFFFFFF) % bound;
        }
        if (bound == 1) {
            return 0;
        }
        int step = 0;
        if ((bound & 0xFFFF0000) != 0) {
            step += 16;
        }
        if ((bound & 0xFF00FF00) != 0) {
            step += 8;
        }
        if ((bound & 0xF0F0F0F0) != 0) {
            step += 4;
        }
        if ((bound & 0xCCCCCCCC) != 0) {
            step += 2;
        }
        if ((bound & 0xAAAAAAAA) != 0) {
            step += 1;
        }
        int mask = bound - 1;
        int folded = 0;
        int shifted = word;
        int bitsLeft = 32;
        while (bitsLeft >= step) {
            folded ^= shifted & mask;
            shifted >>>= step;
            bitsLeft -= step;
        }
        return folded;
    }

    /** {@code nextFloat()} — (word & 0xFFFFFF) / 2^24. */
    public static float rngNextFloat(long seed) {
        int word = xorshift32((int) seed);
        return (word & 0xFFFFFF) / 1.6777216E7f;
    }

    /** {@code nextBoolean()} = next(1) != 0 (java.util.Random default). */
    public static boolean rngNextBoolean(long seed) {
        return (xorshift32((int) seed) & 1) != 0;
    }

    /** {@code nextLong()} — raw xorshift64 word. */
    public static long rngNextLong(long seed) {
        return xorshift64(seed);
    }

    /** {@code nextDouble()} — (long & (2^53-1)) / 2^53. */
    public static double rngNextDouble(long seed) {
        long word = xorshift64(seed);
        return (word & 9007199254740991L) / 9.007199254740992E15;
    }

    /** {@code bvh.b(n)} — centered roll: nextInt(n) - n/2. */
    public static int rngCentered(long seed, int bound) {
        return rngNextIntBounded(seed, bound) - bound / 2;
    }

    /** Advance the 32-bit state n steps (parity tooling). */
    public static int rngAdvance(int seed, int steps) {
        int s = seed;
        for (int i = 0; i < steps; i++) {
            s = xorshift32(s);
        }
        return s;
    }

    // ==================================================================
    // WaveBudget — buz wave system (GAME_SPEC §9)
    // ==================================================================

    /** {@code buz.d()}: budget = (int) pow(wave, 1.12). */
    public static int waveBudget(int wave) {
        return (int) Math.pow(wave, 1.12);
    }

    /**
     * Plane archetype roll 0..5 — {@code buz.a(int,int)}: rnd(7); roll 6
     * becomes 50% bomber (nextBoolean → 0) else a re-roll of rnd(6).
     * Returns [type, stateAfter].
     */
    public static int[] pickPlaneType(int state) {
        int roll = rngNextIntBounded(state & 0xFFFFFFFFL, 7);
        int s = xorshift32(state);
        if (roll != 6) {
            return new int[] { roll, s };
        }
        boolean coin = (xorshift32(s) & 1) != 0;
        s = xorshift32(s);
        if (coin) {
            return new int[] { 0, s };
        }
        int reroll = rngNextIntBounded(s & 0xFFFFFFFFL, 6);
        s = xorshift32(s);
        return new int[] { reroll, s };
    }

    /**
     * {@code buz.a(int,int)} — one full spawn group: plane-type roll first,
     * then the upgrade purchase loop, on one continuous xorshift stream.
     * Returns {@code [type, remaining, flak, firerate, fast(0/1), stateAfter]}.
     *
     * Upgrade loop per iteration: gate rnd(10) &lt; wave (drawn whenever
     * remaining &gt;= groupSize); the original's continuation check
     * {@code i4 >= 10 || rnd(10)+1 < rollCount} SHORT-CIRCUITS, so at 10 rolls
     * the continuation draw is skipped; then rnd(5): &lt;=1 &amp;&amp; flak&lt;2
     * → flak++, &lt;=3 &amp;&amp; firerate&lt;3 → firerate++, ==4 &amp;&amp;
     * !fast → fast; each purchase costs groupSize; 4 or 6 combined stars cost
     * one extra groupSize.
     */
    public static int[] buyUpgrades(int state, int remaining, int groupSize, int wave) {
        int[] typeRes = pickPlaneType(state);
        int type = typeRes[0];
        int s = typeRes[1];
        int flak = 0;
        int firerate = 0;
        int fast = 0;
        int rolls = 0;
        while (remaining >= groupSize) {
            int gate = rngNextIntBounded(s & 0xFFFFFFFFL, 10);
            s = xorshift32(s);
            if (gate >= wave) {
                break;
            }
            int rollCount = rolls + 1;
            if (rolls >= 10) {
                break;
            }
            int cont = rngNextIntBounded(s & 0xFFFFFFFFL, 10);
            s = xorshift32(s);
            if (cont + 1 < rollCount) {
                break;
            }
            int r = rngNextIntBounded(s & 0xFFFFFFFFL, 5);
            s = xorshift32(s);
            if (r <= 1 && flak < 2) {
                flak++;
                remaining -= groupSize;
            } else if (r <= 3 && firerate < 3) {
                firerate++;
                remaining -= groupSize;
            } else if (r == 4 && fast == 0) {
                remaining -= groupSize;
                fast = 1;
            }
            int total = flak + firerate + fast;
            if (total == 4 || total == 6) {
                remaining -= groupSize;
            }
            rolls++;
        }
        return new int[] { type, remaining, flak, firerate, fast, s };
    }

    /**
     * {@code buz.a(int)} group split: A = rnd(budget)+1, B = rnd(budget)+1,
     * retry while A*B &gt; budget (the 1e6 safeguard B = budget/A is
     * unreachable for sane budgets). Returns [A, B, budget - A*B, stateAfter].
     */
    public static int[] splitBudget(int state, int budget) {
        int s = state;
        int a;
        int b;
        int retries = 0;
        do {
            a = rngNextIntBounded(s & 0xFFFFFFFFL, budget) + 1;
            s = xorshift32(s);
            b = rngNextIntBounded(s & 0xFFFFFFFFL, budget) + 1;
            s = xorshift32(s);
            retries++;
            if (retries == 1000000) {
                b = budget / a;
            }
        } while (a * b > budget);
        return new int[] { a, b, budget - a * b, s };
    }

    // ==================================================================
    // FlakCooldown — bvk.m() (GAME_SPEC §8.1, resolved [VERIFY])
    // ==================================================================

    /** {@code (int)(215 - 2^flak * 35)} → 180/145/75 for flak 0/1/2. */
    public static int flakCooldownFrames(int flakLevel) {
        return (int) (215.0 - (Math.pow(2.0, flakLevel) * 35.0));
    }

    // ==================================================================
    // DifficultyRatios — Game.n()/o()/p()/f() (GAME_SPEC §1)
    // ==================================================================

    /** "Easy" → 0.13333334, "Hard" → 0.17777778, "Classic" → 0.15111111. */
    public static double speedRatio(String difficulty) {
        switch (difficulty) {
            case "Easy":
                return 0.13333334f;
            case "Hard":
                return 0.17777778f;
            case "Classic":
                return 0.15111111f;
            default:
                throw new RuntimeException(difficulty);
        }
    }

    /** Game.f() — constant hard ratio for gun walk + player rocket. */
    public static double hardRatio() {
        return 0.17777778f;
    }

    // ==================================================================
    // TerrainMidpoint — bve.e()/i()/j() (GAME_SPEC §5)
    // ==================================================================

    /**
     * Midpoint-displacement heightmap for a seeded run:
     * roughness from {1,2,4,6,8,25} (rnd(6)), endpoints rnd(range)+highest,
     * {@code h[mid] = (h[l]+h[r])/2 + (rnd(span) - span/2) / roughness},
     * then lift/lower until the ground area is {@code fraction*w*h}.
     * Returns [roughness, area, h0, hmid, hlast, minHeight, maxHeight].
     */
    public static int[] terrainSummary(int state, int width, int height) {
        int s = state;
        int highest = (height * 4) / 5;
        int lowest = ((height - highest) * 3) / 4 + highest;
        int roughness;
        int pick = rngNextIntBounded(s & 0xFFFFFFFFL, 6);
        s = xorshift32(s);
        switch (pick) {
            case 0:
                roughness = 1;
                break;
            case 1:
                roughness = 2;
                break;
            case 2:
                roughness = 4;
                break;
            case 3:
                roughness = 6;
                break;
            case 4:
                roughness = 8;
                break;
            default:
                roughness = 25;
                break;
        }
        // `bve.a()`: b = h() (house spacing) AND c = h() (tree spacing) — two
        // rnd(3) draws, then `bvgVar.c = 50` overrides c. The discarded second
        // draw still consumes RNG, so it must be drawn here too.
        int houseSpacing = switch (rngNextIntBounded(s & 0xFFFFFFFFL, 3)) {
            case 0 -> 50;
            case 1 -> 300;
            default -> 500;
        };
        s = xorshift32(s);
        int treeSpacingDraw = rngNextIntBounded(s & 0xFFFFFFFFL, 3);
        s = xorshift32(s);
        int treeSpacing = 50; // forced override (bvgVar.c = 50)
        if (roughness == 1) {
            houseSpacing += 100;
        }
        int[] hm = new int[width];
        hm[0] = rngNextIntBounded(s & 0xFFFFFFFFL, lowest - highest) + highest;
        s = xorshift32(s);
        hm[width - 1] = rngNextIntBounded(s & 0xFFFFFFFFL, lowest - highest) + highest;
        s = xorshift32(s);
        midpoint(hm, 0, width - 1, roughness, new int[] { s });
        liftLower(hm, height, 0.16);
        int area = 0;
        int min = Integer.MAX_VALUE;
        int max = Integer.MIN_VALUE;
        for (int h : hm) {
            area += h <= 0 ? height : (h > height ? 0 : height - h);
            min = Math.min(min, h);
            max = Math.max(max, h);
        }
        return new int[] { roughness, area, hm[0], hm[width / 2], hm[width - 1], min, max };
    }

    private static void midpoint(int[] hm, int l, int r, int roughness, int[] sRef) {
        if (l + 1 >= r) {
            return;
        }
        int mid = (l + r) / 2;
        int span = r - l;
        int displacement = (rngNextIntBounded(sRef[0] & 0xFFFFFFFFL, span) - span / 2) / roughness;
        sRef[0] = xorshift32(sRef[0]);
        hm[mid] = (hm[l] + hm[r]) / 2 + displacement;
        midpoint(hm, l, mid, roughness, sRef);
        midpoint(hm, mid, r, roughness, sRef);
    }

    private static void liftLower(int[] hm, int height, double fraction) {
        long target = (long) (fraction * hm.length * height);
        if (area(hm, height) < target) {
            while (area(hm, height) < target) {
                for (int i = 0; i < hm.length; i++) {
                    hm[i] -= 1;
                }
            }
            return;
        }
        while (area(hm, height) > target) {
            for (int i = 0; i < hm.length; i++) {
                hm[i] += 1;
            }
        }
    }

    private static long area(int[] hm, int height) {
        long total = 0;
        for (int h : hm) {
            if (h <= 0) {
                total += height;
            } else if (h > height) {
                total += 0;
            } else {
                total += height - h;
            }
        }
        return total;
    }

    // ==================================================================
    // ScoreRanks — ranks array (GAME_SPEC §4/§9, score = wave - 1)
    // ==================================================================

    public static int rankIndex(int score) {
        return Math.max(0, Math.min(score, 9));
    }

    public static String rankName(int score) {
        String[] ranks = {
                "Beggar", "Farmer", "Recruit", "Private", "Soldier",
                "Aspiring Rebel", "Rebel", "Rebel Leader", "Revolutionary",
                "Freedom Fighter"
        };
        return ranks[rankIndex(score)];
    }

    public static int wavesToNextRank(int score) {
        int idx = rankIndex(score);
        return idx + 1 >= 10 ? -1 : idx + 1 - score;
    }

    // ==================================================================
    // BombFall — bvm/buz.e() (GAME_SPEC §8.4/§9)
    // ==================================================================

    /** Per-frame fall displacement: ratio * 30 * bombScale * d(). */
    public static double bombFallSpeed(double ratio, double d, double bombScale) {
        return ratio * 30.0 * bombScale * d;
    }

    /** 1/80 dud roll (bvh.a(80) == 0). */
    public static boolean bombIsDud(long seed) {
        return rngNextIntBounded(seed, 80) == 0;
    }

    /** Bonus wave bomb kind: a(5) <= 1 → 40% nuke (bwf), 60% gas (bvw). */
    public static int bonusBombKind(long seed) {
        return rngNextIntBounded(seed, 5) <= 1 ? 0 : 1;
    }

    /** Fragment counts: napalm 4 (bwd), cluster 3 (bvr), gas 6 (bvw). */
    public static int fragmentCount(String kind) {
        switch (kind) {
            case "napalm":
                return 4;
            case "cluster":
                return 3;
            case "gas":
                return 6;
            default:
                throw new RuntimeException(kind);
        }
    }

    // ==================================================================
    // UpgradeLoss — bwm.P() (GAME_SPEC §6)
    // ==================================================================

    /**
     * 0 = none, 1 = boots, 2 = armor, 3 = one rocket. Exact loop:
     * per iteration: rnd(3)==0 &amp;&amp; hasBoots → boots (no roll 2);
     * else rnd(2)==0 &amp;&amp; armored → armor; else ammo &gt; 1 → lose one
     * rocket; loop up to 100 times (consuming RNG like the original).
     * Returns [outcome, stateAfter].
     */
    public static int[] upgradeLoss(int state, boolean hasBoots, boolean armored, int ammo) {
        int s = state;
        for (int i = 0; i < 100; i++) {
            int r3 = rngNextIntBounded(s & 0xFFFFFFFFL, 3);
            s = xorshift32(s);
            if (r3 == 0 && hasBoots) {
                return new int[] { 1, s };
            }
            int r2 = rngNextIntBounded(s & 0xFFFFFFFFL, 2);
            s = xorshift32(s);
            if (r2 == 0 && armored) {
                return new int[] { 2, s };
            }
            if (ammo > 1) {
                return new int[] { 3, s };
            }
        }
        return new int[] { 0, s };
    }

    // ==================================================================
    // SpawnX — buz.g() (GAME_SPEC §8.1)
    // ==================================================================

    /**
     * Off-screen spawn x — `buz.g()` (GAME_SPEC §8.1):
     * ±(wave*50+600) beyond the edge plus a 100*d() margin, random side;
     * computed in Java float math (int-float promotions) like the
     * original and truncated with the (int) cast. Returns [x, stateAfter].
     */
    public static int[] spawnX(int state, int wave, int width, double d) {
        int s = state;
        int span = wave * 50 + 600;
        boolean left = (xorshift32(s) & 1) != 0;
        s = xorshift32(s);
        float fD = (float) d;
        if (left) {
            int x = (int) ((rngNextIntBounded(s & 0xFFFFFFFFL, span) - (fD * 100.0f)) - span);
            s = xorshift32(s);
            return new int[] { x, s };
        }
        int x = (int) ((width - rngNextIntBounded(s & 0xFFFFFFFFL, span)) + (fD * 100.0f) + span);
        s = xorshift32(s);
        return new int[] { x, s };
    }
}
