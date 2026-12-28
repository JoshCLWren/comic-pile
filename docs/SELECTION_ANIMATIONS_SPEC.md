# Selection animations spec (v1)

Status: **proposed, pending owner approval**. This document records the decisions required before any implementation child of #7498 starts. No implementation begins until the owner approves this spec.

Related: #7498 (parent), #7495 (roll/offer latency; pre-draw direction), #7497 (roll offer carries the result view model so one roll is one request).

## Goals

- Make picking the next comic feel like a game-show reveal while keeping the roll understandable to someone who does not know the dice system.
- Keep every animation honest: it reveals a result that was already decided by the server, never a result the animation is still waiting for.
- Ship a small, complete v1 set with deterministic selection, unlock, and preference rules so implementation children have no unresolved product TBDs.

## Non-goals (v1)

- No new server-side randomness or animation-specific draw logic. The existing roll/draw decides the winner; animations only present it.
- No sound design, haptics, or custom art packs.
- No marketplace, paid unlocks, or per-animation tuning settings beyond the preference/rotation rule below.
- No changes to roll eligibility, rating, snooze, or queue semantics.

## v1 animation set

Exactly five animations ship in v1:

| ID | Name | Used when | One-line feel |
| --- | --- | --- | --- |
| `die` | Die roll | Pool size matches a supported die size | The signature physical die tumble; the landed face is the chosen comic. |
| `wheel` | Prize wheel | Non-die pool | A segmented wheel spins and decelerates until the pointer lands on the chosen segment. |
| `longbox` | Longbox flip | Non-die pool | Covers riffle like hands flipping a longbox; the chosen issue is pulled forward. |
| `deck` | Shuffled deck | Non-die pool | Issues as cards shuffle, then the chosen card is drawn face up. |
| `grid` | Grid highlight | Non-die pool | A cover grid highlight jumps, slows, and settles on the chosen cover. |

`die` is the signature animation and remains the only animation used for die-matching pools. The other four are equal peers for non-die pools (no "rare" animation in v1).

## Pool-size-to-animation selection rule

Supported die sizes are the fixed set **{2, 4, 6, 8, 10, 12, 20}** (the sizes the existing die system supports).

1. **Pool size is 0:** no roll animation. The UI shows the existing empty-pool state; no animation is selected or recorded.
2. **Pool size matches a supported die size (2, 4, 6, 8, 10, 12, 20):** use `die`. This rule wins over user preference and rotation so the signature die is always used when the pool is a real die.
3. **Pool size is 1, 3, or any value > 20, or any other non-die value >= 1:** use one non-die animation (`wheel`, `longbox`, `deck`, `grid`) chosen by the preference/rotation rule below.

"Matches a supported die size" means the eligible pool count is exactly that number (not "closest" and not "at most"). A pool of 7 uses a non-die animation; a pool of 6 uses the die.

## Unlock and progression rules

Unlocks are computed from durable, owner-scoped reading history (the same completed-read/roll history the product already records). No new schema is required by this spec; implementation reads existing history counts.

| Animation | Unlock rule |
| --- | --- |
| `die` | Always unlocked. |
| `wheel` | Always unlocked (default non-die animation). |
| `longbox` | Unlocks after **10** completed reads total. |
| `deck` | Unlocks after **25** completed reads total and **3** distinct series read. |
| `grid` | Unlocks after **50** completed reads total and **7** distinct series read. |

Rules:

- Unlocks are monotonic: once unlocked, never relocked.
- Progress is evaluated at roll time from current history; no manual claim step.
- A newly unlocked animation becomes eligible immediately for the next non-die roll.
- If history is unavailable, fall back to the always-unlocked set (`die`, `wheel`) rather than blocking the roll.
- The roll UI may show a small "new animation unlocked" notice after the reveal, but the notice is optional polish and not required for v1 correctness.

## User preference and rotation behavior

There is one user preference, stored per user: `selectionAnimationPreference`.

Allowed values:

- `auto` (default) — rotate among unlocked non-die animations.
- `die` — prefer the die feel; still only applies when the pool matches a supported die size (rule 2 above). On non-die pools this behaves like `auto` because the die cannot represent a non-die pool.
- `wheel` | `longbox` | `deck` | `grid` — always use that animation for non-die pools when it is unlocked.

Resolution for a non-die pool:

1. Build the eligible non-die set = unlocked animations in {`wheel`, `longbox`, `deck`, `grid`}.
2. If preference is a specific non-die animation and it is unlocked, use it.
3. Otherwise (`auto`, `die`, or preferred animation locked): pick deterministically by rotating through the eligible non-die set in stable order (`wheel`, `longbox`, `deck`, `grid`) using `completedRollCount % eligibleNonDieCount`. This gives variety without randomness and makes behavior testable.
4. If the eligible non-die set is empty (should not happen because `wheel` is always unlocked), fall back to `wheel`.

The preference is editable from Settings (or the roll screen's secondary controls) as a single select; no per-animation toggles in v1. Changing preference affects the next roll only; it never changes an already committed result.

## Pre-decided-result contract (all animations)

This contract applies to every animation, including `die`.

1. **Result first, animation second.** The winner (issue/thread) is decided by the server before playback begins. The client never asks an animation to "pick" a winner.
2. **Server is authoritative.** The animation receives a committed/ready result payload (the same result model the roll offer returns) and only reveals it. No client-side random selection.
3. **Animation length is a design choice.** Because the result is already known, playback duration is never gated on server latency. If the result is not yet available, the UI shows a loading state and does **not** start a fake winner animation.
4. **No mid-playback swap.** Once an animation starts for result R, it completes revealing R. New server data cannot replace R mid-animation.
5. **Slow network / pre-draw compatibility.** When pre-drawn results exist (#7495 direction), the animation plays the pre-drawn result on commit. When the live path is used, the same contract holds: decide, then animate.
6. **Idempotent reveal.** Replaying the same committed result (e.g. render replay) shows the same winner; rotation advances only when a roll is committed, not on replay.

## Accessibility and motion contract (all animations)

- **Reduced motion:** when `prefers-reduced-motion: reduce` is active, or the user enables the app's reduced-motion setting, every animation collapses to a static reveal: show the chosen cover/title immediately with a subtle opacity/scale settle of at most 150ms and no travel, spin, shuffle, or strobing. The revealed result is identical.
- **Non-color meaning:** the chosen state is indicated by position, label, outline, and/or size—not color alone.
- **Focus and controls:** interactive controls (Roll, Snooze, preference) remain keyboard reachable and keep visible focus during and after animation. Animation never traps focus.
- **Screen readers:** the roll action announces a loading/rolling status, then announces the final result ("Selected: <series> #<issue>") via a polite live region when reveal completes. Intermediate frames are `aria-hidden`/decorative.
- **Timing safety:** no animation flashes more than 3 times per second. No essential information exists only during motion.
- **Pointer/keyboard parity:** starting a roll and confirming a result works by pointer and keyboard.

## Viewport and verification contract

Every animation is verified at **390px** width (phone) and **1440px** width (desktop) with realistic injected latency on the roll path (2s delay on `POST /api/v2/roll/offer`, per the roll UX review convention) so loading, animation, and reveal states are all observable.

For each animation, a browser acceptance test (its own `frontend/src/test/roll-<animation>.audit.ts` when implemented) must prove on the real screen:

- the correct animation is selected for the pool-size/preference case under test;
- the revealed winner matches the pre-decided result payload (same issue/thread id);
- no mid-playback swap occurs when the delayed response arrives;
- reduced-motion mode yields the static reveal (no spin/shuffle/travel);
- at 390px there is no horizontal overflow and the result card/controls remain fully visible and tappable;
- at 1440px the layout remains within the content width and the reveal is visible without scrolling to find it.

Timing/feel targets below are design targets for implementation review; acceptance tests assert behavioral contracts (correct winner, no swap, reduced motion, viewport layout), not exact frame timings.

## Per-animation spec

### `die` (signature)

- **Selection:** pool size is exactly 4, 6, 8, 10, 12, or 20.
- **Pre-decided mapping:** the server/result payload provides the winning issue and the die face/value to display. The animation maps that face to the winner; it does not generate the face.
- **Timing/feel (target):** 700–1000ms tumble with deceleration; 150ms settle; total ~850–1150ms. Feels physical, weighty, readable.
- **Motion-reduced:** static reveal of the winning face + result card, <=150ms settle.
- **390px/1440px acceptance:** die and result card fully visible; no overflow; winner matches payload; controls remain tappable during/after reveal.

### `wheel` (prize wheel)

- **Selection:** non-die pool; chosen by preference/rotation when `wheel` is the resolved non-die animation.
- **Pre-decided mapping:** build segments from the eligible pool in stable display order; highlight/land on the segment whose id matches the pre-decided winner. The pointer lands once, on the winner.
- **Timing/feel (target):** 1200–1800ms spin with ease-out; 1–2 full rotations max; 150ms settle on the winning segment. Feels anticipatory but not sluggish.
- **Motion-reduced:** static wheel/frame showing the winning segment selected, no rotation; <=150ms settle.
- **390px/1440px acceptance:** wheel fits viewport (no clipped pointer/segment label at 390px); winning segment matches payload; no overflow; result readable at 1440px without hunting.

### `longbox` (longbox flip)

- **Selection:** non-die pool; chosen by preference/rotation when `longbox` is resolved.
- **Pre-decided mapping:** riffle through cover cards in stable order, then pull forward the card whose id matches the pre-decided winner. Non-winner cards are decorative frames only.
- **Timing/feel (target):** 900–1400ms riffle/pull sequence; 150ms settle with the chosen cover forward. Feels tactile, like flipping a bin.
- **Motion-reduced:** static chosen cover pulled forward, no riffle; <=150ms settle.
- **390px/1440px acceptance:** cover remains within bounds at 390px (no horizontal scroll); pulled card and result metadata visible; winner matches payload.

### `deck` (shuffled deck)

- **Selection:** non-die pool; chosen by preference/rotation when `deck` is resolved.
- **Pre-decided mapping:** shuffle animation is decorative; the drawn face-up card is the pre-decided winner. The deck may show backs/generic fronts during shuffle but must reveal only the winner.
- **Timing/feel (target):** 800–1200ms shuffle/draw; 150ms settle on the face-up winner. Feels quick and playful.
- **Motion-reduced:** static face-up winner card, no shuffle; <=150ms settle.
- **390px/1440px acceptance:** card fully visible at 390px; no overflow; winner matches payload; face-up reveal readable at both sizes.

### `grid` (grid highlight)

- **Selection:** non-die pool; chosen by preference/rotation when `grid` is resolved.
- **Pre-decided mapping:** render a cover grid from the eligible pool in stable order; move highlight over cells deterministically but land on the pre-decided winner. Highlight path is cosmetic; final cell is authoritative.
- **Timing/feel (target):** 1000–1600ms highlight travel that slows into the final cell; 150ms settle. Feels like a game-show board.
- **Motion-reduced:** static grid with the winning cell highlighted, no travel; <=150ms settle.
- **390px/1440px acceptance:** grid columns adapt (no horizontal overflow at 390px; larger grid allowed at 1440px); winning cell matches payload; selected cell visible without scrolling at reveal.

## Implementation handoff notes (for child issues)

- #8120 should implement the framework/selector using this spec's selection, preference, unlock, and pre-decided-result contracts.
- #8121–#8124 each implement one non-die animation against its per-animation contract above.
- #8125 implements unlock progression and the user preference surface using the rules above.
- Every child keeps the "result decided ahead of time" invariant and adds its own audit test file per viewport/latency convention.

## Open questions for owner approval

None blocking implementation. The decisions above are complete for v1; owner approval may revise any value (thresholds, timing targets, default preference) before implementation starts.
