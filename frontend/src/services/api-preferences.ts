import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'
import type { components } from '../generated/openapi'

/**
 * No appearance field is writable: the #6639 System/Light/Dark mode is a
 * per-browser preference (see `appearance.ts`) and is deliberately never
 * synced to the server. The endpoint remains part of the API surface for
 * any future unrelated preference fields.
 */
export type UserPreferencesPatchRequest = components['schemas']['UserPreferencesPatchRequest']

/**
 * Build the user preferences service bound to an HTTP client. Request and
 * response shapes come from the handler-coupled contract (#6764).
 *
 * @param client - HTTP transport used for every preferences request.
 * @returns The preferences API bound to `client`.
 */
export function createPreferencesApi(client: HttpClient) {
  return {
    get: () => typedOperation(client, 'get', '/api/v2/users/me/preferences', {}),
    patch: (data: UserPreferencesPatchRequest) =>
      typedOperation(client, 'patch', '/api/v2/users/me/preferences', { body: data }),
  }
}

export const preferencesApi = createPreferencesApi(defaultHttpClient())
