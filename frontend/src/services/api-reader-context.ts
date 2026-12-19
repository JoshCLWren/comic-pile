import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

type Schemas = components['schemas']

/** Reader-context response types come from the handler-coupled OpenAPI contract. */
export type ReaderContextPreviousIssue = Schemas['ReaderContextPreviousIssue']
/** The contract marks `rated_at` required; older UI fixtures may omit it. */
export type ReaderContextRecentRating = Omit<Schemas['ReaderContextRecentRating'], 'rated_at'> & {
  rated_at?: string | null
}
export type ReaderContextSeries = Omit<
  Schemas['ReaderContextSeries'],
  'previous_issue' | 'recent_ratings'
> & {
  previous_issue?: ReaderContextPreviousIssue | null
  recent_ratings: ReaderContextRecentRating[]
}
export type ReaderContextCrossoverNextMember = Schemas['ReaderContextCrossoverNextMember']
/** Compatibility name retained for existing imports. */
export type ReaderContextNextMember = ReaderContextCrossoverNextMember
export type ReaderContextCrossoverMembership = Schemas['ReaderContextCrossoverMembership']
export type ReaderContextCrossover = Schemas['ReaderContextCrossover']
export type ReaderContextLocalIssue = Schemas['ReaderContextLocalIssue']
export type ReaderContextEdge = Schemas['ReaderContextEdge']
export type ReaderContextLocalChain = Omit<
  Schemas['ReaderContextLocalChain'],
  'issues' | 'edges'
> & {
  issues: ReaderContextLocalIssue[]
  edges: ReaderContextEdge[]
}
export type ReaderContextResponse = Omit<
  Schemas['ReaderContextResponse'],
  'series' | 'crossovers' | 'local_chain'
> & {
  series: ReaderContextSeries
  crossovers: ReaderContextCrossover[]
  local_chain: ReaderContextLocalChain
}

/**
 * Build the reader-context service bound to the HTTP client.
 *
 * @param client - HTTP transport used for every reader-context request.
 * @returns The reader-context service bound to `client`.
 */
export function createReaderContextApi(client: HttpClient) {
  return {
    get: (issueId: number) =>
      typedOperation(client, 'get', '/api/v2/issues/{issue_id}/reader-context', {
        path: { issue_id: issueId },
      }),
  }
}

export const readerContextApi = createReaderContextApi(defaultHttpClient())
