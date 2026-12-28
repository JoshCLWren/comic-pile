import { describe, expect, it } from 'vitest'
import { slowBaselineMs, waitForStateAndWarnSlow, warnWhenSlow, type SlowAnnotation } from '../test/warnWhenSlow'

describe('warnWhenSlow', () => {
  it('records timing and warns only when over the slow threshold', () => {
    const annotations: SlowAnnotation[] = []
    const annotate = (annotation: SlowAnnotation) => annotations.push(annotation)
    warnWhenSlow('die acknowledges the tap', 900, { slowMs: 1000, annotate })
    expect(annotations).toEqual([{
      type: 'audit-timing',
      description: 'die acknowledges the tap took 900 ms (slow threshold: 1000 ms)',
    }])
    warnWhenSlow('die acknowledges the tap', 1400.4, { slowMs: 1000, annotate })
    expect(annotations).toEqual([
      {
        type: 'audit-timing',
        description: 'die acknowledges the tap took 900 ms (slow threshold: 1000 ms)',
      },
      {
        type: 'audit-timing',
        description: 'die acknowledges the tap took 1400 ms (slow threshold: 1000 ms)',
      },
      {
        type: 'slow',
        description: 'die acknowledges the tap took 1400 ms (slow threshold: 1000 ms)',
      },
    ])
  })
})

describe('slowBaselineMs', () => {
  it('reads stored baselines from recent runs', () => {
    expect(slowBaselineMs('die acknowledges the tap')).toBe(1000)
    expect(slowBaselineMs('missing-key')).toBeUndefined()
  })
})

describe('waitForStateAndWarnSlow', () => {
  it('waits for the state, measures it, and warns when slow', async () => {
    const annotations: SlowAnnotation[] = []
    let checked = false
    const elapsedMs = await waitForStateAndWarnSlow('test wait', async () => {
      checked = true
    }, { slowMs: -1, annotate: (annotation) => annotations.push(annotation) })

    expect(checked).toBe(true)
    expect(elapsedMs).toBeGreaterThanOrEqual(0)
    expect(annotations.map((a) => a.type)).toEqual(['audit-timing', 'slow'])
    expect(annotations[0].description).toContain('test wait took ')
  })

  it('fails when the waited state is wrong and records no timing', async () => {
    const annotations: SlowAnnotation[] = []
    await expect(waitForStateAndWarnSlow('broken state', async () => {
      throw new Error('wrong result')
    }, { slowMs: 1000, annotate: (annotation) => annotations.push(annotation) })).rejects.toThrow('wrong result')

    expect(annotations).toEqual([])
  })
})
