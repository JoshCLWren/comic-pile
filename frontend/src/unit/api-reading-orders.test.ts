import { beforeEach, expect, it } from 'vitest'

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

  expect(client.get).toHaveBeenCalledTimes(1)
  expect(client.get).toHaveBeenCalledWith('/v2/reading-orders/', {})
})

it('posts the item to the selected reading order without dropping position zero', async () => {
  const body = { thread_id: 73, position: 0 }
  const inserted = { reading_order_id: 42, thread_id: 73, position: 0, total_items: 1 }
  client.post.mockResolvedValue(inserted)

  await expect(readingOrdersApi.insertItem(42, body)).resolves.toEqual(inserted)

  expect(client.post).toHaveBeenCalledTimes(1)
  expect(client.post).toHaveBeenCalledWith('/v2/reading-orders/42/items', body)
})

it('preserves the insert error returned by the shared API client', async () => {
  const notFound = new Error('Reading order 42 not found')
  client.post.mockRejectedValue(notFound)

  await expect(readingOrdersApi.insertItem(42, { thread_id: 73, position: 0 })).rejects.toBe(notFound)
})
