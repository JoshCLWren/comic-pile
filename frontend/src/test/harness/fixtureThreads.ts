import type { APIRequestContext } from '@playwright/test';
import { fetchCsrfToken } from './csrf';

type ThreadListPayload = {
  threads?: Array<{ id: number }>
  next_page_token?: string | null
  active_count?: number
}

/**
 * Walk cursor pages until the list is exhausted.
 *
 * The threads list API caps `page_size` at 200, so a 250-thread Queue fixture
 * can never appear in a single response. Visibility checks must follow
 * `next_page_token` (issue #2725).
 */
async function listAllActiveThreadIds(
  request: APIRequestContext,
  headers: Record<string, string>,
): Promise<number[]> {
  const ids: number[] = []
  let pageToken: string | undefined
  do {
    const threadsResponse = await request.get('/api/v2/threads', {
      headers,
      params: pageToken
        ? { page_size: 200, page_token: pageToken }
        : { page_size: 200 },
    })
    if (!threadsResponse.ok()) {
      return ids
    }
    // SAFETY: the stubbed /threads response matches the list payload contract
    const payload = (await threadsResponse.json()) as ThreadListPayload
    const threads = payload.threads ?? []
    ids.push(...threads.map((thread) => thread.id))
    pageToken = payload.next_page_token ?? undefined
  } while (pageToken)
  return ids
}

export async function createThreadsForUser(
  request: APIRequestContext,
  accessToken: string,
  threadCount: number,
): Promise<void> {
  const csrfToken = await fetchCsrfToken(request, accessToken, { timeout: 10000 });
  const headers = {
    'Authorization': `Bearer ${accessToken}`,
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrfToken,
  };

  for (let i = 0; i < threadCount; i++) {
    let success = false;
    let attempts = 0;
    const maxAttempts = 7;

    while (!success && attempts < maxAttempts) {
      const response = await request.post('/api/v2/threads', {
        headers,
        data: {
          title: `Test Thread ${i + 1}`,
          issues_remaining: 10,
          total_issues: 10,
        },
        timeout: 10000,
      });

      if (response.ok()) {
        success = true;
      } else if (response.status() === 429) {
        attempts++;
        const jitter = Math.random() * 1000;
        const backoffMs = Math.min(3000 * Math.pow(1.5, attempts - 1) + jitter, 20000);
        await new Promise(resolve => setTimeout(resolve, backoffMs));
      } else {
        throw new Error(`Failed to create thread ${i + 1}: ${response.status()} ${response.statusText()}`);
      }
    }

    if (!success) {
      throw new Error(`Failed to create thread ${i + 1} after ${maxAttempts} attempts`);
    }
  }

  let attempts = 0;
  let threadIds: number[] = [];
  while (attempts < 20) {
    threadIds = await listAllActiveThreadIds(request, headers);
    if (threadIds.length >= threadCount) {
      threadIds = threadIds.slice(0, threadCount);
      break;
    }
    await new Promise(resolve => setTimeout(resolve, 500));
    attempts++;
  }

  if (threadIds.length < threadCount) {
    throw new Error(
      `Threads not visible after creation: expected ${threadCount}, found ${threadIds.length}`,
    );
  }

  for (const threadId of threadIds) {
    let success = false;
    let issueAttempts = 0;
    const maxIssueAttempts = 7;

    while (!success && issueAttempts < maxIssueAttempts) {
      const issueResponse = await request.post(`/api/v2/threads/${threadId}/issues`, {
        headers,
        data: {
          issue_range: '1-10',
        },
        timeout: 10000,
      });

      if (issueResponse.ok()) {
        success = true;
      } else if (issueResponse.status() === 429) {
        issueAttempts++;
        const jitter = Math.random() * 1000;
        const backoffMs = Math.min(3000 * Math.pow(1.5, issueAttempts - 1) + jitter, 20000);
        await new Promise(resolve => setTimeout(resolve, backoffMs));
      } else {
        throw new Error(`Failed to create issues for thread ${threadId}: ${issueResponse.status()} ${issueResponse.statusText()}`);
      }
    }

    if (!success) {
      throw new Error(`Failed to create issues for thread ${threadId} after ${maxIssueAttempts} attempts`);
    }
  }
}
