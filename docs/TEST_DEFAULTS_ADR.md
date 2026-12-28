# ADR: Test defaults - no sleeps, no guessed waits, no exceptions

**Status:** Accepted
**Date:** 2026-12-26
**Decision owner:** JoshCLWren
**Applies to:** every test and test helper in this repository

## Decision

1. **A test never sleeps.** No `waitForTimeout`, no `setTimeout` pause, no
   `sleep`, no "stays quiet for 500 ms", in tests or in the helpers they use.
2. **A test that sleeps is deleted, not repaired.** If the behavior matters, a
   new deterministic test is written later as its own work.
3. **There is no allowlist.** The check covers every test file and helper.
4. **Issues and briefs never ask for a timed delay.** Say "hold the response
   until the test releases it", not "delay it 2 seconds".

## Do this instead

| Need | Use |
| --- | --- |
| Wait for something on screen | Playwright `expect(...)` or `expect.poll` |
| Show a pending state | Hold the mocked response with a gate, check, release |
| Move time forward | `page.clock.runFor`, or Vitest fake timers |
| Prove no extra request was sent | Assert the exact request list after the final state is on screen |
| Wait for a server to be ready | Its own ready signal. A failed setup call fails the test |

## Why

A sleep is a guess about machine speed. It fails when the machine is slow, it
wastes time when the machine is fast, and retries then hide the failure.
Sleeps came back after the first check (December 15) because that check skipped
browser specs and helpers, and the rule was written nowhere else.

## Enforcement

`python3 scripts/check_test_determinism.py`, run by the Test Determinism Guard
in CI. A deleted test that was the only cover for a behavior is marked
`uncovered` in `docs/e2e-behavior-inventory/`.
