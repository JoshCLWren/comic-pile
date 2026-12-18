import { defaultHttpClient, type HttpClient } from './httpClient'
import type { paths } from '../generated/openapi'
import { typedOperation } from './typedOperation'

export type BugReportCreatePayload =
  paths['/api/v2/bugReports']['post']['requestBody']['content']['application/json']

/**
 * Build the bug reports service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every bug report request.
 * @returns The bug reports API bound to `client`.
 */
export function createBugReportsApi(client: HttpClient) {
  return {
    // Canonical AIP-133 Create (#5718): no trailing slash and no `:submit`
    // custom-method alias. The response carries the stable resource name/id.
    create: (body: BugReportCreatePayload) =>
      typedOperation(client, 'post', '/api/v2/bugReports', { body }),
  }
}

export const bugReportsApi = createBugReportsApi(defaultHttpClient())
