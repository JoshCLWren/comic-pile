import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'
import type {
  Dependency,
  DependencyCreatePayload,
  ThreadDependenciesResponse,
  ThreadIssueDependenciesResponse,
  ConnectedDependenciesResponse,
  BlockingInfoResponse,
  BatchBlockingInfoResponse,
} from '../types'

export type { ThreadIssueDependenciesResponse }

/**
 * Build the issue-dependency service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every dependency request.
 * @returns The issue dependencies API bound to `client`.
 */
export function createIssueDependenciesApi(client: HttpClient) {
  return {
    listForThread: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/issueDependencies', {
        path: { thread_id: threadId },
      }),
  }
}

/**
 * Build the thread-dependency service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every dependency request.
 * @returns The thread dependencies API bound to `client`.
 */
export function createDependenciesApi(client: HttpClient) {
  return {
    listBlockedThreadIds: () => client.get<number[]>('/v2/dependencies/blocked'),
    listThreadDependencies: (threadId: number) =>
      client.get<ThreadDependenciesResponse>(`/v2/threads/${threadId}/dependencies`),
    getIssueDependencies: (issueId: number) =>
      typedOperation(client, 'get', '/api/v2/issues/{issue_id}/dependencies', {
        path: { issue_id: issueId },
      }),
    getBlockingInfo: (threadId: number) =>
      client.get<BlockingInfoResponse>(`/v2/threads/${threadId}/eligibility`),
    getBatchBlockingInfo: (threadIds: number[]) =>
      client.post<BatchBlockingInfoResponse>('/v2/threads:explainEligibility', { thread_ids: threadIds }),
    getConnectedThreads: (threadId: number) =>
      client.get<ConnectedDependenciesResponse>(`/v2/threads/${threadId}/connections`),
    createDependency: ({ sourceType = 'thread', sourceId, targetType = 'thread', targetId }: DependencyCreatePayload) =>
      client.post<Dependency, { source_type: 'thread' | 'issue'; source_id: number; target_type: 'thread' | 'issue'; target_id: number }>('/v2/dependencies/', {
        source_type: sourceType,
        source_id: sourceId,
        target_type: targetType,
        target_id: targetId,
      }),
    deleteDependency: (dependencyId: number) => client.delete<void>(`/v2/dependencies/${dependencyId}`),
    updateDependency: (dependencyId: number, note: string | null) =>
      client.patch<Dependency, { note: string | null }>(`/v2/dependencies/${dependencyId}`, { note }),
  }
}

export const issueDependenciesApi = createIssueDependenciesApi(defaultHttpClient())
export const dependenciesApi = createDependenciesApi(defaultHttpClient())
