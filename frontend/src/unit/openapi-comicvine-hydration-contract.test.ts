import { describe, expectTypeOf, it } from 'vitest'

import type { RefreshMetadataResponse } from '../generated/nativeV2Client'
import type {
  ComicVineHydrationOutcome,
  MetadataRefreshResponse,
} from '../services/api-comicvine'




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
})
