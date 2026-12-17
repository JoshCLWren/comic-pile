import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'
import type { DependencyCreatePayload, ThreadIssueDependenciesResponse } from '../types'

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
    listBlockedThreadIds: () => typedOperation(client, 'get', '/api/v2/dependencies/blocked', {}),
    listThreadDependencies: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/dependencies', { path: { thread_id: threadId } }),
    getIssueDependencies: (issueId: number) =>
      typedOperation(client, 'get', '/api/v2/issues/{issue_id}/dependencies', {
        path: { issue_id: issueId },
      }),
    getBlockingInfo: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/eligibility', {
        path: { thread_id: threadId },
      }),
    getBatchBlockingInfo: (threadIds: number[]) =>
      typedOperation(client, 'post', '/api/v2/threads:explainEligibility', {
        body: { thread_ids: threadIds },
      }),
    getConnectedThreads: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/connections', { path: { thread_id: threadId } }),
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
