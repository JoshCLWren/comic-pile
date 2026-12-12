import { defaultHttpClient, type HttpClient } from './httpClient'
import type { RollV2BootstrapResponse } from '../types/rollV2'
import { adaptRollV2Bootstrap } from './adaptRollV2Bootstrap'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import type { RollPrerequisiteSwitchRequest, RollPrerequisiteSwitchResponse } from '../types/roll'

/**
 * Build the roll-bootstrap service bound to an HTTP client.
 *
 * `GET /v2/roll/bootstrap` is a read-only projection and the only read this
 * service performs. Per #4350 and the owner directive of 2026-11-27 the client
 * never initializes a reading session, so the retired
 * `POST /v2/readingSessions` write (#6497) has no caller here; durable History
 * keeps the canonical GET `readingSessions` list/get in `api-sessions.ts`.
 *
 * @param client - HTTP transport used for every request.
 * @returns The roll-bootstrap service bound to `client`.
 */
export function createRollBootstrapApi(client: HttpClient) {
  return {
    get: async (timezone?: string): Promise<RollBootstrapResponse> => {
      const response = timezone
        ? await client.get<RollV2BootstrapResponse>('/v2/roll/bootstrap', {
            params: { timezone },
          })
        : await client.get<RollV2BootstrapResponse>('/v2/roll/bootstrap')
      return adaptRollV2Bootstrap(response)
    },
    switchPrerequisite: (request: RollPrerequisiteSwitchRequest) =>
      client.post<RollPrerequisiteSwitchResponse>('/v2/roll/switch-prerequisite', request),
  }
}

export const rollBootstrapApi = createRollBootstrapApi(defaultHttpClient())
