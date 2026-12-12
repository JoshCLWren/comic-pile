import { defaultHttpClient, type HttpClient } from './httpClient'

export interface ReadingOrderItem {
  thread_id: number
  thread_title: string
  position: number
  issue_number: string | null
  is_read: boolean
}

export interface ReadingOrder {
  id: number
  name: string
  description: string | null
  total_items: number
  completed_items: number
  items: ReadingOrderItem[]
}

export interface ThreadReadingOrdersResponse {
  reading_orders: ReadingOrder[]
}

export interface ReadingOrderSummary {
  id: number
  name: string
  description: string | null
  total_items: number
}

export interface ReadingOrderListResponse {
  reading_orders: ReadingOrderSummary[]
}

export interface InsertReadingOrderItemResponse {
  reading_order_id: number
  thread_id: number
  position: number
  total_items: number
}

/**
 * Build the reading-order service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every request.
 * @returns The reading-order service bound to `client`.
 */
export function createReadingOrdersApi(client: HttpClient) {
  return {
    list: async (): Promise<ReadingOrderListResponse> => {
      return client.get<ReadingOrderListResponse>('/v2/reading-orders/')
    },
    insertItem: async (
      readingOrderId: number,
      data: { thread_id: number; position: number },
    ): Promise<InsertReadingOrderItemResponse> => {
      return client.post<InsertReadingOrderItemResponse>(
        `/v2/reading-orders/${readingOrderId}/items`,
        data,
      )
    },
    /** Canonical AIP-122 collection spelling of the owner-scoped read (#5715). */
    getForThread: async (threadId: number): Promise<ThreadReadingOrdersResponse> => {
      return client.get<ThreadReadingOrdersResponse>(`/v2/threads/${threadId}/readingOrders`)
    },
  }
}

export const readingOrdersApi = createReadingOrdersApi(defaultHttpClient())
