import { defaultHttpClient, type HttpClient } from './httpClient'
import type { RollV2BootstrapResponse } from '../types/rollV2'
import { adaptRollV2Bootstrap } from './adaptRollV2Bootstrap'
import type {
  RollBootstrapResponse,
  RollPrerequisiteSwitchRequest,
  RollPrerequisiteSwitchResponse,
} from '../types/rollBootstrap'

/**
 * Build the roll-bootstrap service bound to an HTTP client.
 *
 * Session initialization is owned elsewhere (no POST /v2/readingSessions here);
 * this service reads the roll projection only.
 *
 * @param client - HTTP transport used for every request.
 * @returns The roll-bootstrap service bound to `client`.
 */
export function createRollBootstrapApi(client: HttpClient) {
  return {
    get: async (timezone?: string): Promise<RollBootstrapResponse> => {
      const payload = timezone
        ? await client.get<RollV2BootstrapResponse>('/v2/roll/bootstrap', {
            params: { timezone },
          })
        : await client.get<RollV2BootstrapResponse>('/v2/roll/bootstrap')
      return adaptRollV2Bootstrap(payload)
    },
    switchPrerequisite: (request: RollPrerequisiteSwitchRequest) =>
      client.post<RollPrerequisiteSwitchResponse>('/v2/roll/switch-prerequisite', request),
    /** Test hook retained for API compatibility (session dedupe removed). */
    resetSessionState: (): void => {},
  }
}

export const rollBootstrapApi = createRollBootstrapApi(defaultHttpClient())

/** Test hook retained for API compatibility (session dedupe removed). */
export function resetRollBootstrapSessionState(): void {
  rollBootstrapApi.resetSessionState()
}
