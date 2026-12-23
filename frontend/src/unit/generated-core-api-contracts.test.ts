import { describe, expectTypeOf, it } from 'vitest'

import type { components } from '../generated/openapi'
import type {
  CheckPotentialDuplicatesRequest,
  Dependency,
  ReactivateThreadPayload,
  ThreadCreatePayload,
  ThreadDependenciesResponse,
  ThreadPatchPayload,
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

  it('exports shape-compatible dependency response types from OpenAPI', () => {
    expectTypeOf<Dependency>().toEqualTypeOf<components['schemas']['DependencyResponse']>()
    expectTypeOf<ThreadDependenciesResponse>().toEqualTypeOf<
      components['schemas']['ThreadDependenciesResponse']
    >()
  })
})
