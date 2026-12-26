import { describe, expect, it } from 'vitest'
import { warnWhenSlow, type SlowAnnotation } from '../test/warnWhenSlow'

describe('warnWhenSlow', () => {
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
