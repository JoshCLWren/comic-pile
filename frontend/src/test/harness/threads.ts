import { type Page, type Locator, expect } from '@playwright/test';
import type { Thread, ThreadCreatePayload } from '../../types';
import { isObject } from '../../utils/runtimeChecks';
import { authHeaders, getAuthToken, getCsrfToken } from './auth';

export async function waitForEditThreadModal(page: Page): Promise<void> {
  await expect(page.getByRole('heading', { name: 'Edit Series' })).toBeVisible()
}

/**
 * Opens a thread's action menu and returns its portaled overlay.
 *
 * The menu renders under document.body so it can escape virtualized-card clipping.
 * Callers must use the returned locator for menu actions rather than searching inside
 * the thread card.
 */
export async function openThreadActions(threadItem: Locator): Promise<Locator> {
  await threadItem.locator('button[aria-label="Series actions"]').click()
  const menu = threadItem.page().getByRole('menu')
  await expect(menu).toBeVisible()
  return menu
}

/** Opens a thread's action menu and invokes a named menu item. */
export async function clickThreadAction(threadItem: Locator, actionName: string): Promise<void> {
  const menu = await openThreadActions(threadItem)
  await menu.getByRole('menuitem', { name: actionName }).click()
}

export async function createThread(
  page: Page,
  threadData: {
    title: string;
    issues_remaining: number;
    total_issues?: number;
    issue_range?: string;
    notes?: string;
  }
): Promise<{ id: number }> {
  const token = await getAuthToken(page);
  const csrfToken = await getCsrfToken(page, token);

  const dataWithoutTotal: ThreadCreatePayload = {
    title: threadData.title,
    issues_remaining: threadData.issues_remaining,
  };
  if (threadData.notes !== undefined) {
    dataWithoutTotal.notes = threadData.notes;
  }

  const jsonHeaders: Record<string, string> = {};
  jsonHeaders['Content-Type'] = 'application/json';
  jsonHeaders['X-CSRF-Token'] = csrfToken;
  if (token) {
    jsonHeaders['Authorization'] = `Bearer ${token}`;
  }

  const authHeaders: Record<string, string> = {};
  if (token) {
    authHeaders['Authorization'] = `Bearer ${token}`;
  }

  const response = await page.request.post('/api/v2/threads', {
    data: dataWithoutTotal,
    headers: jsonHeaders,
  });
  if (!response.ok()) {
    throw new Error(`Failed to create thread: ${response.status()} ${await response.text()}`);
  }
  const threadId: number | undefined = (await response.json()).id;
  if (!threadId) {
    throw new Error('Thread creation succeeded without returning an id');
  }

  if (threadData.total_issues || threadData.issue_range) {
    const issueRange = threadData.issue_range || `1-${threadData.total_issues}`;
    const issuesResponse = await page.request.post(`/api/v2/threads/${threadId}/issues`, {
      data: { issue_range: issueRange },
      headers: jsonHeaders,
    });
    if (!issuesResponse.ok()) {
      throw new Error(`Failed to create issues: ${issuesResponse.status()} ${await issuesResponse.text()}`);
    }

    // If issues_remaining is 0, mark all issues as read
    if (threadData.issues_remaining === 0) {
      const issuesListResponse = await page.request.get(`/api/v2/threads/${threadId}/issues`, {
        headers: authHeaders,
      });
      if (issuesListResponse.ok()) {
        const issuesData = await issuesListResponse.json();
        for (const issue of issuesData.issues) {
          await page.request.post(`/api/v2/issues/${issue.id}/read-markers`, {
            headers: { ...authHeaders, 'X-CSRF-Token': csrfToken },
          });
        }
      }
    }
  }

  return { id: threadId };
}

export function extractThreadsFromResponse(response: unknown): Thread[] {
  if (Array.isArray(response)) {
    // SAFETY: the /threads endpoint returns a bare array for this test route
    return response as Thread[];
  }
  if (isObject(response) && 'threads' in response) {
    // SAFETY: the guard above already proved the response carries a threads field
    const threadsResponse = response as { threads?: unknown };
    // SAFETY: the stubbed payload provides a threads array and no next page token
    return threadsResponse.threads as Thread[];
  }
  return [];
}

export async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, {
    headers,
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const data = (await response.json()) as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}
