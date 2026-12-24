import { describe, expectTypeOf, it } from 'vitest'

import type { components, operations } from '../generated/openapi'
import type { QueueBrowseKey } from '../query/queueKeys'
import type {
  CheckPotentialDuplicatesRequest,
  Dependency,
  QueueBrowseFilter,
  ReactivateThreadPayload,
  ThreadCreatePayload,
  ThreadDependenciesResponse,
  ThreadPatchPayload,
  ThreadQueryParams,
} from '../types'

describe('generated core API contracts', () => {
  it('exports the handler-documented thread mutation request types', () => {
    expectTypeOf<ThreadCreatePayload>().toEqualTypeOf<
      components['schemas']['ThreadCreateRequest']
    >()
    expectTypeOf<ThreadPatchPayload>().toEqualTypeOf<
      components['schemas']['ThreadPatchRequest']
    >()
    expectTypeOf<CheckPotentialDuplicatesRequest>().toEqualTypeOf<
      components['schemas']['CheckDuplicatesRequest']
    >()
    expectTypeOf<ReactivateThreadPayload>().toEqualTypeOf<
      components['schemas']['ReactivateThreadRequest'] & { thread_id: number }
    >()
  })

  it('uses the generated threads query contract without shadowing its enums', () => {
    expectTypeOf<ThreadQueryParams>().toEqualTypeOf<
      NonNullable<operations['list_threads']['parameters']['query']>
    >()
    expectTypeOf<NonNullable<ThreadQueryParams['sort']>>().toEqualTypeOf<
      'position' | 'title' | 'created'
    >()
    expectTypeOf<NonNullable<ThreadQueryParams['order_by']>>().toEqualTypeOf<
      components['schemas']['ThreadSortParam']
    >()
    expectTypeOf<NonNullable<ThreadQueryParams['collection']>>().toEqualTypeOf<
      'active' | 'completed' | 'excluded' | 'stale'
    >()
    expectTypeOf<QueueBrowseFilter>().toEqualTypeOf<
      components['schemas']['ThreadBrowseParam']
    >()
    expectTypeOf<NonNullable<ThreadQueryParams['browse']>>().toEqualTypeOf<QueueBrowseFilter>()
    expectTypeOf<QueueBrowseKey>().toEqualTypeOf<QueueBrowseFilter>()
    expectTypeOf<'unknown'>().not.toMatchTypeOf<NonNullable<ThreadQueryParams['sort']>>()
    expectTypeOf<'unknown'>().not.toMatchTypeOf<NonNullable<ThreadQueryParams['collection']>>()
    expectTypeOf<'unknown'>().not.toMatchTypeOf<QueueBrowseFilter>()
  })

  it('exports shape-compatible dependency response types from OpenAPI', () => {
    expectTypeOf<Dependency>().toEqualTypeOf<components['schemas']['DependencyResponse']>()
    expectTypeOf<ThreadDependenciesResponse>().toEqualTypeOf<
      components['schemas']['ThreadDependenciesResponse']
    >()
  })
})
