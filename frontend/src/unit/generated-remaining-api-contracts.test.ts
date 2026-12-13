import { describe, expectTypeOf, it } from 'vitest'

import type { components } from '../generated/openapi'
import type {
  BugReportV2Response,
  IssueDependenciesResponse,
  IssueDependencyEdge,
} from '../types'

describe('remaining generated API contracts', () => {
  it('keeps issue dependency contracts identical to OpenAPI', () => {
    expectTypeOf<IssueDependencyEdge>().toEqualTypeOf<
      components['schemas']['IssueDependencyEdge']
    >()
    expectTypeOf<IssueDependenciesResponse>().toEqualTypeOf<
      components['schemas']['IssueDependenciesResponse']
    >()
  })

  it('keeps the bug report response identical to OpenAPI', () => {
    expectTypeOf<BugReportV2Response>().toEqualTypeOf<
      components['schemas']['BugReportV2Response']
    >()
  })
})
