import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

// Roll's UI projections may omit nullable display metadata even when the wire
// response includes it. Keep that compatibility without duplicating the DTOs.
type WireReadingOrderItem = components['schemas']['ReadingOrderItemResponse']
type WireReadingOrder = components['schemas']['ReadingOrderResponse']

export type ReadingOrderItem = Omit<WireReadingOrderItem, 'issue_number'> &
  Partial<Pick<WireReadingOrderItem, 'issue_number'>>

export type ReadingOrder = Omit<WireReadingOrder, 'description' | 'items'> &
  Partial<Pick<WireReadingOrder, 'description'>> & { items: ReadingOrderItem[] }

export type ReadingOrderSummary = components['schemas']['ReadingOrderSummary']

/**
 * Build the reading-order service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every request.
 * @returns The reading-order service bound to `client`.
 */
export function createReadingOrdersApi(client: HttpClient) {
  return {
    list: () => typedOperation(client, 'get', '/api/v2/reading-orders/', {}),
    insertItem: (
      readingOrderId: number,
      body: components['schemas']['InsertReadingOrderItemRequest'],
    ) =>
      typedOperation(client, 'post', '/api/v2/reading-orders/{reading_order_id}/items', {
        path: { reading_order_id: readingOrderId },
        body,
      }),
    /** Canonical AIP-122 collection spelling of the owner-scoped read (#5715). */
    getForThread: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/readingOrders', {
        path: { thread_id: threadId },
      }),
  }
}

export const readingOrdersApi = createReadingOrdersApi(defaultHttpClient())
