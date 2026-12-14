import { afterEach, beforeEach, expect, expectTypeOf, it } from 'vitest'
import type { components } from '../generated/openapi'
import api, { setAccessToken } from '../services/api'
import { createPreferencesApi } from '../services/api-preferences'
import { typedOperation } from '../services/typedOperation'
import { installNetworkLedger, type HandlerMap, type NetworkLedger } from '../test/network-budget/requestLedger'

const path = '/api/v2/users/me/preferences'
const original = api.defaults.adapter
const preferences = createPreferencesApi(api)
let handlers: HandlerMap
let ledger: NetworkLedger

beforeEach(() => {
  setAccessToken('reader')
  document.cookie = 'csrf_token=proof; path=/'
  handlers = {}
  ledger = installNetworkLedger(api, { handlers })
})

afterEach(() => {
  api.defaults.adapter = original
  document.cookie = 'csrf_token=; Max-Age=0; path=/'
  setAccessToken(null)
  expect(ledger.unhandled()).toEqual([])
})

it('types preferences from the handler-coupled operations (#6764)', () => {
  // These calls are compiled by the test typecheck, never sent.
  const compileOnly = () => {
    type Preferences = components['schemas']['UserPreferencesResponse']
    expectTypeOf(preferences.get()).toEqualTypeOf<Promise<Preferences>>()
    expectTypeOf(preferences.patch({})).toEqualTypeOf<Promise<Preferences>>()
    // @ts-expect-error the retired theme is not part of the patch contract
    preferences.patch({ theme: 'classic' })
    // @ts-expect-error preferences are replaced by PATCH, never PUT
    typedOperation(api, 'put', path, { body: {} })
    // @ts-expect-error the patch body is required
    typedOperation(api, 'patch', path, {})
  }
  expectTypeOf(compileOnly).returns.toBeVoid()
})

it('reads and patches preferences through the authenticated client with CSRF', async () => {
  handlers[`GET ${path}`] = () => ({ data: { user_id: 7 } })
  handlers[`PATCH ${path}`] = () => ({ data: { user_id: 7 } })
  await expect(preferences.get()).resolves.toEqual({ user_id: 7 })
  await expect(preferences.patch({})).resolves.toEqual({ user_id: 7 })
  expect(ledger.requests()).toMatchObject([
    { method: 'GET', path, authenticated: true },
    { method: 'PATCH', path, authenticated: true, body: '{}' },
  ])
  expect(ledger.summary()).toEqual({ [`GET ${path}`]: 1, [`PATCH ${path}`]: 1 })
})
