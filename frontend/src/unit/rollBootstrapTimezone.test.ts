import { beforeEach, expect, it } from 'vitest'
import { createRollBootstrapApi } from '../services/rollBootstrapApi'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
let rollBootstrapApi: ReturnType<typeof createRollBootstrapApi>

beforeEach(() => {
  client.post.mockReset().mockResolvedValue({ session_id: 1, created: false })
  client.get.mockReset().mockResolvedValue({ rollable: [], pool_reason: 'no_series' })
  rollBootstrapApi = createRollBootstrapApi(client)
})

it('sends a valid browser IANA timezone as the bootstrap query parameter', async () => {
  await rollBootstrapApi.get('America/Chicago')

  expect(client.get).toHaveBeenCalledWith('/v2/roll/bootstrap', {
    params: { timezone: 'America/Chicago' },
  })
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

it('reads the projection directly with no session-initialization write', async () => {
  client.get.mockRejectedValueOnce(new Error('bootstrap unavailable'))

  await expect(rollBootstrapApi.get()).rejects.toThrow('bootstrap unavailable')
  expect(client.post).not.toHaveBeenCalled()
})

it('reads the projection on every refetch with no session write (#4276 retired)', async () => {
  await rollBootstrapApi.get('America/Chicago')
  await rollBootstrapApi.get('America/Chicago')
  await rollBootstrapApi.get('America/Chicago')

  expect(client.get).toHaveBeenCalledTimes(3)
  expect(client.post).not.toHaveBeenCalled()
})

it('shares no session POST across concurrent first fetches (#4276 retired)', async () => {
  const [first, second] = await Promise.all([
    rollBootstrapApi.get('America/Chicago'),
    rollBootstrapApi.get('America/Chicago'),
  ])

  expect(first).toMatchObject({ rollable: [], pool_reason: 'no_series' })
  expect(second).toEqual(first)
  expect(client.get).toHaveBeenCalledTimes(2)
  expect(client.post).not.toHaveBeenCalled()
})

it('surfaces a 404 projection directly without re-resolving a session', async () => {
  client.get.mockRejectedValueOnce({ response: { status: 404, data: { detail: 'No active session' } } })

  await expect(rollBootstrapApi.get('America/Chicago')).rejects.toEqual(
    expect.objectContaining({ response: expect.objectContaining({ status: 404 }) }),
  )
  expect(client.get).toHaveBeenCalledTimes(1)
  expect(client.post).not.toHaveBeenCalled()
})

it('never posts a session for an authentication failure', async () => {
  client.get.mockRejectedValueOnce({ response: { status: 401, data: { detail: 'Not authenticated' } } })

  await expect(rollBootstrapApi.get('America/Chicago')).rejects.toEqual(
    expect.objectContaining({ response: expect.objectContaining({ status: 401 }) }),
  )
  expect(client.post).not.toHaveBeenCalled()
})

it('propagates a backend-unavailable failure without a session retry', async () => {
  client.get.mockRejectedValueOnce({ response: { status: 503, data: { detail: 'Database temporarily unavailable' } } })

  await expect(rollBootstrapApi.get('America/Chicago')).rejects.toEqual(
    expect.objectContaining({ response: expect.objectContaining({ status: 503 }) }),
  )
  expect(client.post).not.toHaveBeenCalled()
})

it('uses the current browser timezone on every fetch without a session write', async () => {
  await rollBootstrapApi.get('America/Chicago')
  await rollBootstrapApi.get('Europe/London')

  expect(client.get).toHaveBeenLastCalledWith('/v2/roll/bootstrap', {
    params: { timezone: 'Europe/London' },
  })
  expect(client.post).not.toHaveBeenCalled()
})

it('keeps the reset hook API-compatible without session state', () => {
  expect(() => rollBootstrapApi.resetSessionState()).not.toThrow()
})
