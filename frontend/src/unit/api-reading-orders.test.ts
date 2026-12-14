import { beforeEach, expect, it } from 'vitest'

import type { InsertReadingOrderItemResponse } from '../services/api-reading-orders'
import { createReadingOrdersApi } from '../services/api-reading-orders'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const readingOrdersApi = createReadingOrdersApi(client)

beforeEach(() => {
  client.get.mockReset()
  client.post.mockReset()
})

it('uses the shared API client so expired tokens can be refreshed and retried', async () => {
  client.get.mockResolvedValue({ reading_orders: [] })

  await expect(readingOrdersApi.getForThread(42)).resolves.toEqual({ reading_orders: [] })

  expect(client.get).toHaveBeenCalledWith('/v2/threads/42/readingOrders', {})
})

it('propagates errors from the shared API client', async () => {
  client.get.mockRejectedValue(new Error('Unauthorized'))

  await expect(readingOrdersApi.getForThread(42)).rejects.toThrow('Unauthorized')
})

it('lists reading orders through the shared API client', async () => {
  client.get.mockResolvedValue({ reading_orders: [{ id: 1, name: 'Alpha', description: null, total_items: 0 }] })

  await expect(readingOrdersApi.list()).resolves.toEqual({
    reading_orders: [{ id: 1, name: 'Alpha', description: null, total_items: 0 }],
  })

  expect(client.get).toHaveBeenCalledWith('/v2/reading-orders/')
})
