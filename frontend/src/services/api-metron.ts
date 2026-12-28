import type { components } from '../generated/openapi'
import api from './api'
import { typedOperation } from './typedOperation'

export type MetronIssueFacts = components['schemas']['MetronIssueFactsResponse']

export const metronApi = {
  /** One owner-scoped comic-details read; `null` means no Metron facts are known. */
  getIssueFacts: (issueId: number) =>
    typedOperation(api, 'get', '/api/v2/issues/{issue_id}/metron', {
      path: { issue_id: issueId },
    }),
}
