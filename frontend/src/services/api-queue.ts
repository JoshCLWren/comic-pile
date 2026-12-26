import type { components } from '../generated/openapi'
import { readRollSnoozes } from './api-roll'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

type QueueEntryResponse = components['schemas']['QueueEntryResponse']
type QueueOrderResponse = components['schemas']['QueueOrderResponse']

/**
 * The browser's Roll snoozes, so the write returns the same pool the Roll
 * page reads (#7514).
 */
function snoozeQuery(): { snoozed: string } | undefined {
  const snoozes = readRollSnoozes()
  return snoozes.length > 0 ? { snoozed: snoozes.join(',') } : undefined
}

/**
 * Rank beyond any real queue used to express "back".
 *
 * The v2 queue-entry resource is patched with a target rank, so appending does
 * not need a custom action endpoint. A rank past the end places the entry last.
 */
const LAST_QUEUE_POSITION = 2_147_483_647

let queueOrderSequence = 0

/**
 * Build a retry key so a duplicated shuffle request replays one revision.
 *
 * @returns A client-generated idempotency key.
 */
function newQueueOrderKey(): string {
  const uuid = globalThis.crypto?.randomUUID?.()
  if (uuid) return uuid
  queueOrderSequence += 1
  return `queue-order-${Date.now()}-${queueOrderSequence}`
}

/**
 * Build the queue service bound to an HTTP client.
 *
 * The handler-registered OpenAPI contract owns the URL, method and body
 * shapes (#6756); this adapter keeps the reader-facing queue actions. Each
 * write returns the Roll pool and first Queue page it changed (#7514).
 *
 * @param client - HTTP transport used for every queue request.
 * @returns The queue API bound to `client`.
 */
export function createQueueApi(client: HttpClient) {
  const setPosition = (id: number, position: number): Promise<QueueEntryResponse> =>
    typedOperation(client, 'patch', '/api/v2/queue-entries/{thread_id}', {
      path: { thread_id: id },
      query: snoozeQuery(),
      body: { position },
    })

  return {
    moveToPosition: (id: number, position: number) => setPosition(id, position),
    moveToFront: (id: number) => setPosition(id, 1),
    moveToBack: (id: number) => setPosition(id, LAST_QUEUE_POSITION),
    shuffle: (idempotencyKey: string = newQueueOrderKey()): Promise<QueueOrderResponse> =>
      typedOperation(client, 'post', '/api/v2/queue-orders', {
        query: snoozeQuery(),
        body: { idempotency_key: idempotencyKey },
      }),
  }
}

export const queueApi = createQueueApi(defaultHttpClient())
