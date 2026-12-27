import { describe, expect, it } from 'vitest'
import { waitForQuietState, waitForState, warnWhenSlow, type SlowAnnotation } from '../test/waitForState'

describe('waitForState', () => {
  it('returns once the state arrives, without a slow warning under the threshold', async () => {
    let checks = 0
    const annotations: SlowAnnotation[] = []
    const elapsed = await waitForState(
      'result painted',
      () => {
        checks += 1
        return checks >= 3
      },
      { slowMs: 60_000, pollMs: 1, annotate: (a) => annotations.push(a) },
    )
    expect(checks).toBe(3)
    expect(elapsed).toBeGreaterThanOrEqual(0)
    expect(annotations).toEqual([])
  })

  it('warns instead of failing when the state arrives past the slow threshold', async () => {
    const annotations: SlowAnnotation[] = []
    // A negative threshold is always exceeded, so the warning path is
    // exercised without depending on how fast this runner is.
    await waitForState('result painted', () => true, {
      slowMs: -1,
      annotate: (a) => annotations.push(a),
    })
    expect(annotations).toHaveLength(1)
    expect(annotations[0].type).toBe('slow')
    expect(annotations[0].description).toContain('result painted')
  })

  it('fails when the state never arrives', async () => {
    await expect(
      waitForState('never painted', () => false, { timeoutMs: 20, pollMs: 1 }),
    ).rejects.toThrow('Timed out after 20 ms waiting for state: never painted')
  })
})

describe('waitForQuietState', () => {
  it('passes when the value stays put for the quiet window', async () => {
    const elapsed = await waitForQuietState('one list read', () => 1, 10, { pollMs: 1 })
    expect(elapsed).toBeGreaterThanOrEqual(10)
  })

  it('fails the moment the value changes, naming both values', async () => {
    let reads = 0
    await expect(
      waitForQuietState(
        'one list read',
        () => {
          reads += 1
          return reads >= 3 ? 2 : 1
        },
        60_000,
        { pollMs: 1 },
      ),
    ).rejects.toThrow('one list read changed from 1 to 2')
  })

  it('warns, and never throws, when a page-measured time is over the slow threshold', () => {
    const annotations: SlowAnnotation[] = []
    const annotate = (annotation: SlowAnnotation) => annotations.push(annotation)
    warnWhenSlow('die acknowledges the tap', 900, { slowMs: 1000, annotate })
    expect(annotations).toEqual([])
    warnWhenSlow('die acknowledges the tap', 1400.4, { slowMs: 1000, annotate })
    expect(annotations).toEqual([{
      type: 'slow',
      description: 'die acknowledges the tap took 1400 ms (slow threshold: 1000 ms)',
    }])
  })
})
