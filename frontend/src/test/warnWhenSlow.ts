/**
 * Slow warnings for screen tests (#7759): wrong fails, slow warns.
 *
 * Wait for a state with Playwright's own `expect` / `expect.poll`. A time the
 * page measured itself can be reported here: above the threshold it adds a
 * `slow` annotation and never fails the test.
 *
 * Stored thresholds live in `audit-slow-baselines.json`. They come from recent
 * runs and can go down as well as up (update with
 * `node frontend/scripts/update-audit-slow-baselines.mjs <playwright-json-report>`).
 */
import { isNumber } from '../utils/runtimeChecks'
import baselinesData from './audit-slow-baselines.json' with { type: 'json' }

export interface SlowAnnotation {
  type: 'slow' | 'audit-timing'
  description: string
}

export interface SlowWarningOptions {
  /** Elapsed time above this emits a slow warning. Never fails. */
  slowMs: number
  /** Sink for the slow warning, e.g. `(a) => test.info().annotations.push(a)`. */
  annotate: (annotation: SlowAnnotation) => void
}

const BASELINES: Record<string, number> = baselinesData.baselines

/**
 * Stored slow threshold (ms) for a named measurement. Returns `undefined`
 * when no baseline is stored yet, so callers can fall back to a default.
 */
export function slowBaselineMs(key: string): number | undefined {
  const value = BASELINES[key]
  return isNumber(value) ? value : undefined
}

/**
 * Report a time the page measured itself. Always records an `audit-timing`
 * annotation (so recent runs can refresh baselines up or down). Above `slowMs`
 * it also emits a `slow` warning. It never fails.
 */
export function warnWhenSlow(label: string, elapsedMs: number, options: SlowWarningOptions): void {
  const rounded = Math.round(elapsedMs)
  options.annotate({
    type: 'audit-timing',
    description: `${label} took ${rounded} ms (slow threshold: ${options.slowMs} ms)`,
  })
  if (elapsedMs <= options.slowMs) return
  options.annotate({
    type: 'slow',
    description: `${label} took ${rounded} ms (slow threshold: ${options.slowMs} ms)`,
  })
}

export interface WaitForStateAndWarnSlowOptions {
  /**
   * Slow threshold (ms). When omitted, the stored baseline for `label` is
   * used. When neither is present the wait still runs and is measured, but no
   * timing annotation is emitted (there is no number to compare against yet).
   */
  slowMs?: number
  /** Sink for the slow warning, e.g. `(a) => test.info().annotations.push(a)`. */
  annotate: (annotation: SlowAnnotation) => void
}

/**
 * Wait for a state, measure how long it took, and emit a slow warning when it
 * exceeds the stored threshold. The wait itself is the correctness check: if
 * the state never arrives (or is wrong), the awaited `expect` fails the test.
 * The timing only warns.
 */
export async function waitForStateAndWarnSlow(
  label: string,
  wait: () => Promise<void>,
  options: WaitForStateAndWarnSlowOptions,
): Promise<number> {
  const slowMs = options.slowMs ?? slowBaselineMs(label)
  const started = Date.now()
  await wait()
  const elapsedMs = Date.now() - started
  if (slowMs !== undefined) {
    warnWhenSlow(label, elapsedMs, { slowMs, annotate: options.annotate })
  }
  return elapsedMs
}
