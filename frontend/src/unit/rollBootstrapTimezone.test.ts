import { beforeEach, expect, it } from 'vitest'
import { createRollBootstrapApi } from '../services/rollBootstrapApi'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
// SAFETY: createRollBootstrapApi returns a service whose get reads the
// bootstrap projection only; the stub client satisfies HttpClient.
let rollBootstrapApi: ReturnType<typeof createRollBootstrapApi>

beforeEach(() => {
  client.post.mockReset()
  client.get.mockReset().mockResolvedValue({ rollable: [], pool_reason: 'no_series' })
  rollBootstrapApi = createRollBootstrapApi(client)
})

it('sends a valid browser IANA timezone as the bootstrap query parameter', async () => {
  await rollBootstrapApi.get('America/Chicago')

  expect(client.get).toHaveBeenCalledWith('/v2/roll/bootstrap', {
    params: { timezone: 'America/Chicago' },
  })
  expect(client.get).toHaveBeenCalledTimes(1)
  // #6497: the session-initialization write is retired; the bootstrap GET is
  // the only request this service makes.
  expect(client.post).not.toHaveBeenCalled()
})

it('keeps the canonical bootstrap path when no timezone is available', async () => {
  await rollBootstrapApi.get()

  expect(client.get).toHaveBeenCalledWith('/v2/roll/bootstrap')
  expect(client.get).toHaveBeenCalledTimes(1)
  expect(client.post).not.toHaveBeenCalled()
})

it('treats a blank timezone like a missing value instead of sending garbage', async () => {
  await rollBootstrapApi.get('')

  expect(client.get).toHaveBeenCalledWith('/v2/roll/bootstrap')
  expect(client.post).not.toHaveBeenCalled()
})

it('re-reads the projection on every refetch without any session write (#6497)', async () => {
  await rollBootstrapApi.get('America/Chicago')
  await rollBootstrapApi.get('America/Chicago')
  await rollBootstrapApi.get()

  expect(client.get).toHaveBeenCalledTimes(3)
  expect(client.post).not.toHaveBeenCalled()
})

it('propagates a no-active-session 404 without a session write or retry (#6497)', async () => {
  client.get.mockRejectedValueOnce({ response: { status: 404, data: { detail: 'No active session' } } })

  await expect(rollBootstrapApi.get('America/Chicago')).rejects.toEqual(
    expect.objectContaining({ response: expect.objectContaining({ status: 404 }) }),
  )
  expect(client.get).toHaveBeenCalledTimes(1)
  expect(client.post).not.toHaveBeenCalled()
})

it('never issues the session-initialization write for an authentication failure (#6497)', async () => {
  client.get.mockRejectedValueOnce({ response: { status: 401, data: { detail: 'Not authenticated' } } })

  await expect(rollBootstrapApi.get('America/Chicago')).rejects.toEqual(
    expect.objectContaining({ response: expect.objectContaining({ status: 401 }) }),
  )
  expect(client.post).not.toHaveBeenCalled()
})

it('propagates a backend-unavailable failure without a session write (#6497)', async () => {
  client.get.mockRejectedValueOnce({ response: { status: 503, data: { detail: 'Database temporarily unavailable' } } })

  await expect(rollBootstrapApi.get('America/Chicago')).rejects.toEqual(
    expect.objectContaining({ response: expect.objectContaining({ status: 503 }) }),
  )
  expect(client.post).not.toHaveBeenCalled()
})
