import { describe, expect, it } from 'vitest'
import { encodeKeyValue, recordAreaKeys } from './recordAreaKeys'
import type { QueryKey } from '@tanstack/react-query'
import type { KeySamples } from '../query/defineKeySamples'

function goldenOf(key: readonly unknown[]): string {
  return recordAreaKeys({ member: key }, undefined).golden
}

describe('recordAreaKeys golden encoding (#7423)', () => {
  it('gives different golden text for an undefined slot and the literal string "<undefined>"', () => {
    expect(goldenOf(['affinity', 'detail', undefined])).not.toBe(goldenOf(['affinity', 'detail', '<undefined>']))
  })

  it('gives different golden text for an undefined slot and a real object that looks like its tag', () => {
    expect(goldenOf(['thread', undefined])).not.toBe(goldenOf(['thread', { $undefined: true }]))
  })

  it('gives different golden text for an undefined slot, null and an omitted slot', () => {
    const goldens = new Set([goldenOf(['queue', undefined]), goldenOf(['queue', null]), goldenOf(['queue'])])
    expect(goldens.size).toBe(3)
  })

  it('keeps non-finite numbers apart from null', () => {
    expect(goldenOf(['roll', Number.NaN])).not.toBe(goldenOf(['roll', null]))
    expect(goldenOf(['roll', Number.POSITIVE_INFINITY])).not.toBe(goldenOf(['roll', Number.NEGATIVE_INFINITY]))
  })

  it('leaves strings and numbers unchanged and escapes a real key that starts with $', () => {
    expect(encodeKeyValue(['search', 'Batman', 20, { page: 1, $sort: 'title' }])).toEqual([
      'search',
      'Batman',
      20,
      { page: 1, $$sort: 'title' },
    ])
  })

  it('rejects a key value that has no JSON form instead of losing it', () => {
    expect(() => encodeKeyValue(new Date(0))).toThrow('no JSON form')
    expect(() => encodeKeyValue(Symbol('key'))).toThrow('no JSON form')
  })
})

describe('KeySamples (#7423)', () => {
  it('rejects an empty sample list at compile time', () => {
    // @ts-expect-error a parameterized member needs one or more sample calls
    const empty: KeySamples<{ detail: (id: number) => QueryKey }> = { detail: [] }
    expect(empty.detail).toHaveLength(0)
  })

  it('accepts one or more sample calls', () => {
    const samples: KeySamples<{ detail: (id: number) => QueryKey }> = { detail: [(keys) => keys.detail(7)] }
    expect(samples.detail).toHaveLength(1)
  })
})
