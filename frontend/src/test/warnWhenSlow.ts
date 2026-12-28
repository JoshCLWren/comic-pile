/**
 * Slow warnings for screen tests (#7759): wrong fails, slow warns.
 *
 * Wait for a state with Playwright's own `expect` / `expect.poll`. A time the
 * page measured itself can be reported here: above the threshold it adds a
 * `slow` annotation and never fails the test.
 */

export interface SlowAnnotation {
  type: 'slow'
  description: string
}

export interface SlowWarningOptions {
  /** Elapsed time above this emits a slow warning. Never fails. */
  slowMs: number
  /** Sink for the slow warning, e.g. `(a) => test.info().annotations.push(a)`. */
  annotate: (annotation: SlowAnnotation) => void
}

/**
 * Report a time the page measured itself. Above `slowMs` it emits the slow
 * warning. It never fails, so a busy runner cannot turn a correct screen red.
 */
export function warnWhenSlow(label: string, elapsedMs: number, options: SlowWarningOptions): void {
  if (elapsedMs <= options.slowMs) return
  options.annotate({
    type: 'slow',
    description: `${label} took ${Math.round(elapsedMs)} ms (slow threshold: ${options.slowMs} ms)`,
  })
}
