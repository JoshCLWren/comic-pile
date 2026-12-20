/* Queue exclusion request and response types (#7424). */

import type { components } from '../generated/openapi'

/** Bulk exclusion request, as published by the handler-registered contract (#6756). */
export type BulkQueueExclusionRequest = components['schemas']['BulkQueueExclusionRequest']

/** Bulk exclusion result, as published by the handler-registered contract (#6756). */
export type BulkQueueExclusionResponse = components['schemas']['BulkQueueExclusionResponse']

/** Bulk restore result, as published by the handler-registered contract (#6756). */
export type BulkQueueRestoreResponse = components['schemas']['BulkQueueRestoreResponse']
