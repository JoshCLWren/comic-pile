import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'
import type {
  DependencyCreatePayload,
  IssueDependenciesResponse,
  ConnectedDependenciesResponse,
  BlockingInfoResponse,
  BatchBlockingInfoResponse,
} from '../types'

export interface ThreadIssueDependenciesResponse {
  thread_id: number
  issues: IssueDependenciesResponse[]
}

/**
 * Build the issue-dependency service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every dependency request.
 * @returns The issue dependencies API bound to `client`.
 */
export function createIssueDependenciesApi(client: HttpClient) {
  return {
    listForThread: (threadId: number): Promise<ThreadIssueDependenciesResponse> =>
      client.get<ThreadIssueDependenciesResponse>(`/v2/threads/${threadId}/issueDependencies`),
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
    listBlockedThreadIds: () => typedOperation(client, 'get', '/api/v2/dependencies/blocked', {}),
    listThreadDependencies: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/dependencies', { path: { thread_id: threadId } }),
    getIssueDependencies: (issueId: number) =>
      client.get<IssueDependenciesResponse>(`/v2/issues/${issueId}/dependencies`),
    getBlockingInfo: (threadId: number) =>
      client.get<BlockingInfoResponse>(`/v2/threads/${threadId}/eligibility`),
    getBatchBlockingInfo: (threadIds: number[]) =>
      client.post<BatchBlockingInfoResponse>('/v2/threads:explainEligibility', { thread_ids: threadIds }),
    getConnectedThreads: (threadId: number) =>
      client.get<ConnectedDependenciesResponse>(`/v2/threads/${threadId}/connections`),
    createDependency: ({ sourceType = 'thread', sourceId, targetType = 'thread', targetId }: DependencyCreatePayload) =>
      typedOperation(client, 'post', '/api/v2/dependencies/', {
        body: { source_type: sourceType, source_id: sourceId, target_type: targetType, target_id: targetId },
      }),
    deleteDependency: (dependencyId: number) =>
      typedOperation(client, 'delete', '/api/v2/dependencies/{dependency_id}', { path: { dependency_id: dependencyId } }),
    updateDependency: (dependencyId: number, note: string | null) =>
      typedOperation(client, 'patch', '/api/v2/dependencies/{dependency_id}', {
        path: { dependency_id: dependencyId },
        body: { note },
      }),
  }
}

export const issueDependenciesApi = createIssueDependenciesApi(defaultHttpClient())
export const dependenciesApi = createDependenciesApi(defaultHttpClient())
