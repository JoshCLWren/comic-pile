import { describe, expectTypeOf, it } from 'vitest'

import type { components } from '../generated/openapi'
import type { Thread, ThreadListItem, ThreadListResponse, ThreadQueueExclusionGroup } from '../types'

type ThreadDetail = components['schemas']['ThreadResponse']
type CanonicalThreadListItem = components['schemas']['ThreadListItem']
type CanonicalThreadListResponse = components['schemas']['ThreadListResponse']

describe('OpenAPI Thread contract adoption (#2781, #6756)', () => {
  it('exports the thread detail response from OpenAPI without the retired format field', () => {
    // #6087 still owns the backend contract removal, so the generated schema
    // retains the inert column. The frontend boundary hides it meanwhile.
    expectTypeOf<Thread>().toEqualTypeOf<Omit<ThreadDetail, 'format'>>()
  })

  it('exports the canonical queue thread list item from generated OpenAPI (#6756)', () => {
    // The handler-documented ThreadListItem schema is the only wire authority;
    // native extensions (series_cover_image_url, queue_exclusion_group,
    // maintenance, upcoming) are part of that generated contract, not bolt-ons.
    expectTypeOf<ThreadListItem>().toEqualTypeOf<CanonicalThreadListItem>()
    expectTypeOf<ThreadQueueExclusionGroup>().toEqualTypeOf<
      components['schemas']['QueueExclusionGroupRef']
    >()
  })

  it('exports the canonical paginated queue thread list response from OpenAPI (#6756)', () => {
    expectTypeOf<ThreadListResponse>().toEqualTypeOf<CanonicalThreadListResponse>()
    expectTypeOf<ThreadListResponse['threads']>().toEqualTypeOf<ThreadListItem[]>()
  })

  it('keeps the list item and the detail response distinct', () => {
    // The queue list endpoint deliberately omits the detail-only fields, so the
    // two generated schemas must not be interchangeable.
    expectTypeOf<CanonicalThreadListItem>().not.toEqualTypeOf<ThreadDetail>()
    expectTypeOf<ThreadDetail['is_test']>().toEqualTypeOf<boolean>()
    expectTypeOf<ThreadDetail['last_rating']>().toEqualTypeOf<number | null>()
    expectTypeOf<CanonicalThreadListItem>().not.toHaveProperty('is_test')
    expectTypeOf<CanonicalThreadListItem>().not.toHaveProperty('last_rating')
  })

  it('keeps the authoritative active count on the list response (#2568)', () => {
    expectTypeOf<ThreadListResponse['active_count']>().toEqualTypeOf<number>()
  })
})
