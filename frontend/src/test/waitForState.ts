/**
 * Shared state waits for screen tests (#7759): wrong fails, slow warns.
 *
 * Tests wait for the state itself instead of sleeping a guessed duration.
 * If the state never arrives the wait throws, so a wrong result still
 * fails. If it arrives but took longer than the stored slow threshold,
 * the wait emits a `slow` annotation instead of failing the run, so a
 * busy runner cannot turn a correct screen into a red build. Thresholds
 * come from recent runs and can move down as well as up; they are never
 * a pass/fail budget.
 */

export interface SlowAnnotation {
  type: 'slow'
  description: string
}

export interface WaitForStateOptions {
  /** Elapsed time above this emits a slow warning. Never fails. */
  slowMs?: number
  /** Give up (and fail) after this long without the state. */
  timeoutMs?: number
  /** How often to re-check the state while waiting. */
  pollMs?: number
  /** Sink for the slow warning, e.g. `(a) => test.info().annotations.push(a)`. */
  annotate?: (annotation: SlowAnnotation) => void
}

const DEFAULT_TIMEOUT_MS = 15_000
const DEFAULT_POLL_MS = 25

function pause(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

function reportSlow(
  label: string,
  elapsedMs: number,
  options: WaitForStateOptions,
): void {
  if (options.slowMs === undefined || elapsedMs <= options.slowMs) return
  options.annotate?.({
    type: 'slow',
    description: `${label} took ${Math.round(elapsedMs)} ms (slow threshold: ${options.slowMs} ms)`,
  })
}

/**
 * Report a time the page measured itself. Above `slowMs` it emits the slow
 * warning. It never fails, so a busy runner cannot turn a correct screen red.
 */
export function warnWhenSlow(
  label: string,
  elapsedMs: number,
  options: Pick<WaitForStateOptions, 'slowMs' | 'annotate'>,
): void {
  reportSlow(label, elapsedMs, options)
}

/**
 * Wait until `check` reports the wanted state, measuring how long it took.
 * Returns the elapsed milliseconds. Throws when the state never arrives.
 */
export async function waitForState(
  label: string,
  check: () => boolean | Promise<boolean>,
  options: WaitForStateOptions = {},
): Promise<number> {
  const timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS
  const pollMs = options.pollMs ?? DEFAULT_POLL_MS
  const startedAt = performance.now()
  for (;;) {
    if (await check()) {
      const elapsedMs = performance.now() - startedAt
      reportSlow(label, elapsedMs, options)
      return elapsedMs
    }
    if (performance.now() - startedAt >= timeoutMs) {
      throw new Error(`Timed out after ${timeoutMs} ms waiting for state: ${label}`)
    }
    await pause(pollMs)
  }
}

/**
 * Prove a value stays put: poll `read` until it has been unchanged for
 * `quietMs`. A change fails immediately with both values, instead of a
 * fixed sleep that only notices at the end (or misses a change that
 * reverts). Returns the elapsed milliseconds.
 */
export async function waitForQuietState(
  label: string,
  read: () => number,
  quietMs: number,
  options: WaitForStateOptions = {},
): Promise<number> {
  const timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS
  const pollMs = options.pollMs ?? DEFAULT_POLL_MS
  const expected = read()
  const startedAt = performance.now()
  let quietSince = startedAt
  for (;;) {
    const current = read()
    if (current !== expected) {
      throw new Error(
        `${label} changed from ${expected} to ${current} while it should have stayed quiet`,
      )
    }
    const now = performance.now()
    if (now - quietSince >= quietMs) {
      const elapsedMs = now - startedAt
      reportSlow(label, elapsedMs, options)
      return elapsedMs
    }
    if (now - startedAt >= timeoutMs) {
      throw new Error(`Timed out after ${timeoutMs} ms waiting for quiet state: ${label}`)
    }
    await pause(pollMs)
  }
}
