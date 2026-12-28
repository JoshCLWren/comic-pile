import { readFileSync } from 'fs'
import { join } from 'path'
import { describe, expect, expectTypeOf, it } from 'vitest'

import type { components } from '../generated/openapi'
import type {
  ComicVineHydrationOutcome,
  MetadataRefreshResponse,
} from '../services/api-comicvine'

type RefreshMetadataResponse = components['schemas']['MetadataRefreshResponse']

interface HydrationSchema {
  enum?: string[]
  required?: string[]
}

interface GeneratedSchema {
  components: { schemas: Record<string, HydrationSchema> }
}

const EXPECTED_OUTCOMES = [
  'complete',
  'no_credits',
  'not_confirmed',
  'provider_not_configured',
  'provider_unavailable',
  'rate_limited',
  'timeout',
  'invalid_response',
  'persist_failed',
] as const

describe('ComicVine hydration OpenAPI contract (#5923)', () => {
  it('derives the hand-written service types from the generated native v2 contract', () => {
    expectTypeOf<MetadataRefreshResponse>().toEqualTypeOf<RefreshMetadataResponse>()
    expectTypeOf<MetadataRefreshResponse['outcome']>().toEqualTypeOf<ComicVineHydrationOutcome>()
    // An optional outcome could not satisfy this shape; the terminal result is
    // now always present instead of being tolerated indefinitely.
    expectTypeOf<MetadataRefreshResponse>().toMatchTypeOf<{
      outcome: ComicVineHydrationOutcome
    }>()
  })

  it('exposes the full terminal vocabulary with a required outcome', () => {
    const source = readFileSync(join(import.meta.dirname, '../generated/openapi.json'), 'utf-8')
    // SAFETY: openapi.json is a checked-in generated artifact and this test only
    // reads the two schema fields it asserts below, so the narrow shape is sound.
    const schema = JSON.parse(source) as GeneratedSchema
    const vocabulary = schema.components.schemas.MetadataHydrationOutcome?.enum ?? []
    expect([...vocabulary]).toEqual([...EXPECTED_OUTCOMES])
    expect(schema.components.schemas.MetadataRefreshResponse?.required).toContain('outcome')
  })

  it('keeps the service exports as generated aliases, not tolerated handwritten DTOs', () => {
    const source = readFileSync(join(import.meta.dirname, '../services/api-comicvine.ts'), 'utf-8')
    expect(source).toContain("from '../generated/openapi'")
    expect(source).toContain('export type MetadataRefreshResponse =')
    expect(source).not.toMatch(/\binterface\s+MetadataRefreshResponse\b/)
    expect(source).not.toContain('outcome?:')
  })
})
