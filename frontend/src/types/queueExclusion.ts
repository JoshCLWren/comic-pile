/* Queue exclusion request and response types (#7424). */

import type { components } from '../generated/openapi'

export interface BulkQueueExclusionRequest {
  thread_ids: number[]
  source?: {
    kind: 'reading_list' | 'reading_plan' | 'crossover'
    id: number
    name: string
  }
}

/** Bulk exclusion result, as published by the handler-registered contract (#6756). */
export type BulkQueueExclusionResponse = components['schemas']['BulkQueueExclusionResponse']

/** Bulk restore result, as published by the handler-registered contract (#6756). */
export type BulkQueueRestoreResponse = components['schemas']['BulkQueueRestoreResponse']
