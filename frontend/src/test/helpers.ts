import { type Page, type Locator, expect } from '@playwright/test';
import type { Thread, ThreadCreatePayload } from '../types';
import { isObject, isString } from '../utils/runtimeChecks';

export { queueCardMentionsTitle } from './queueCardTitle';

type Violation = {
  id: string;
  description: string;
  impact?: string | null;
  nodes: Array<{ target: unknown[] }>;
};

type WindowWithAccessToken = Window & { __COMIC_PILE_ACCESS_TOKEN?: string };

type TestUser = {
  email: string;
  password: string;
  username: string;
  accessToken?: string;
};

export async function waitForQueueReady(page: Page): Promise<void> {
  await expect(page.getByRole('heading', { name: 'Queue', exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Add Series' }).first()).toBeVisible()
}

export interface RequestLedger {
  /**
   * Number of observed HTTP requests whose method equals `method` and whose
   * URL pathname equals `pathPrefix` or lives under it with one more segment.
   *
   * This is a real-network ledger from browser request events — no request
   * interception or mocking — so it counts exactly what the authenticated page
   * sends against the real (or lane-provisioned) backend.
   */
  count(method: string, pathPrefix: string): number
}

/**
 * Observe the page's real HTTP requests at the browser boundary and expose
 * total counts by `METHOD /path` (or `METHOD /path/{id}` for per-row routes).
 *
 * Differential use (`countBefore` vs `countAfter` around one user action)
 * keeps setup traffic out of a mutation's budget (#4276).
 */
export function startRequestLedger(page: Page): RequestLedger {
  const counts = new Map<string, number>()

  page.on('request', (request) => {
    try {
      // SAFETY: Chromium request URLs are absolute http(s) URLs; opaque
      // schemes cannot raise here and are excluded by the guard below.
      const url = new URL(request.url())
      if (url.protocol !== 'http:' && url.protocol !== 'https:') return
      const key = `${request.method()} ${url.pathname}`
      counts.set(key, (counts.get(key) ?? 0) + 1)
    } catch {
      // Malformed/opaque URLs are not budget candidates.
    }
  })

  return {
    count(method: string, pathPrefix: string): number {
      const exact = `${method} ${pathPrefix}`
      const child = `${exact}/`
      let total = 0
      for (const [key, value] of counts) {
        if (key === exact || key.startsWith(child)) {
          total += value
        }
      }
      return total
    },
  }
}

/**
 * The queue shows a "Ready to roll?" nudge modal after the first series is
 * created (localStorage-persisted). Its backdrop blocks later interactions,
 * so UI-create flows must dismiss it before touching the queue again.
 */
export async function dismissRollNudgeIfPresent(page: Page): Promise<void> {
  const nudge = page.getByTestId('roll-nudge-modal')
  try {
    await nudge.waitFor({ state: 'visible', timeout: 3000 })
  } catch {
    return
  }
  await nudge.getByRole('button', { name: /maybe later/i }).click()
  await expect(nudge).toBeHidden()
}

/** Exact Queue title locator. Substring `getByText('Test Thread 1')` also hits 10–19. */
export function queueThreadTitle(page: Page, title: string): Locator {
  return page.getByText(title, { exact: true })
}

/**
 * Roll pool thread locator by title.
 *
 * Scoped to the roll pool's thread buttons to avoid duplicate-advisory title
 * collisions when the same title appears elsewhere on the page.
 */
export function rollPoolThreadByTitle(page: Page, title: string): Locator {
  const escaped = title.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return page.getByRole('button', {
    name: new RegExp(`^Die face \\d+: ${escaped}(,|:|$)`, 'i'),
  })
}

/** Live geometry of the production page scroller (`#root`, not the window). */
export type AppScrollState = {
  windowScrollY: number
  rootScrollTop: number
  rootScrollHeight: number
  rootClientHeight: number
  rootOverflowY: string | null
}

/** Painted Queue cards currently intersecting the viewport. */
export type QueueViewportSnapshot = {
  mounted: number
  visibleCount: number
  visibleIndexes: number[]
  visibleTitles: string[]
}

/**
 * Read the real page scroller. Queue scrolling lives on `#root`
 * (`overflow-y: auto`); `window.scrollY` stays 0 (issue #2725).
 */
export async function readAppScrollState(page: Page): Promise<AppScrollState> {
  return page.evaluate(() => {
    const root = document.getElementById('root')
    return {
      windowScrollY: window.scrollY,
      rootScrollTop: root?.scrollTop ?? 0,
      rootScrollHeight: root?.scrollHeight ?? 0,
      rootClientHeight: root?.clientHeight ?? 0,
      rootOverflowY: root ? window.getComputedStyle(root).overflowY : null,
    }
  })
}

/** Scroll the production page scroller. `window.scrollTo` is a no-op here. */
export async function scrollAppTo(page: Page, top: number): Promise<void> {
  await page.evaluate(async (y) => {
    const root = document.getElementById('root')
    if (root) {
      root.scrollTop = y
      root.dispatchEvent(new Event('scroll'))
    }
    await new Promise<void>((resolve) => {
      requestAnimationFrame(() => {
        requestAnimationFrame(() => resolve())
      })
    })
  }, top)
}

export async function readQueueViewport(page: Page): Promise<QueueViewportSnapshot> {
  return page.evaluate(() => {
    const cards = Array.from(document.querySelectorAll('[data-testid="queue-thread-item"]'))
    const visible = cards.filter((el) => {
      const rect = el.getBoundingClientRect()
      return rect.bottom > 0 && rect.top < window.innerHeight && rect.height > 0
    })
    return {
      mounted: cards.length,
      visibleCount: visible.length,
      visibleIndexes: visible.map((el) => {
        const raw = el.closest('[data-index]')?.getAttribute('data-index')
        return raw == null ? -1 : Number(raw)
      }),
      visibleTitles: visible.map((el) => el.getAttribute('aria-label') ?? el.textContent ?? ''),
    }
  })
}

/**
 * Scroll `#root` until `predicate` is true or the scroller cannot move further.
 * Uses the real sentinel/virtualizer path — never a fake load-more click.
 */
export async function scrollAppUntil(
  page: Page,
  predicate: () => Promise<boolean>,
  label: string,
  maxSteps = 200,
): Promise<void> {
  for (let step = 0; step < maxSteps; step += 1) {
    if (await predicate()) {
      return
    }
    const state = await readAppScrollState(page)
    const stride = Math.max(360, Math.floor(state.rootClientHeight * 0.7))
    const maxTop = Math.max(0, state.rootScrollHeight - state.rootClientHeight)
    const next = Math.min(state.rootScrollTop + stride, maxTop)
    if (next <= state.rootScrollTop + 1) {
      const sentinelCount = await page.getByTestId('queue-infinite-scroll-sentinel').count()
      if (sentinelCount === 0) {
        break
      }
      const previousHeight = state.rootScrollHeight
              await page.waitForFunction((prev) => {
                const root = document.getElementById('root')
                return (root?.scrollHeight ?? 0) > prev
              }, previousHeight, { timeout: 25000 })
      continue
    }
    await scrollAppTo(page, next)
  }
  if (!(await predicate())) {
    throw new Error(`Timed out while scrolling the Queue page scroller: ${label}`)
  }
}

export async function gotoQueue(page: Page): Promise<void> {
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
}

export async function waitForRollPageReady(page: Page): Promise<void> {
  const mainDie = page.locator(SELECTORS.roll.mainDie)
  const rollPool = page.locator('[data-roll-pool]')

  await expect(mainDie.or(rollPool).first()).toBeVisible()
}

export async function gotoRollPage(page: Page): Promise<void> {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await waitForRollPageReady(page)
}

export async function waitForThreadInQueue(page: Page, title: string): Promise<void> {
  await expect(
    page.locator(SELECTORS.threadList.threadItem).filter({ hasText: title }),
  ).toBeVisible()
}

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

export function isAuthResponse(data: unknown): data is { access_token: string } {
  return isObject(data) && isString(data.access_token)
}

export function expectDefined<T>(value: T | null | undefined, message?: string): T {
  if (value === null || value === undefined) {
    throw new Error(message ?? 'Expected value to be defined')
  }
  return value
}

export function findByTitle<T extends { title: string }>(items: readonly T[], title: string): T {
  return expectDefined(items.find((item) => item.title === title), `Expected item with title ${title}`)
}

export function findByIssueNumber<T extends { issue_number: string; id: number }>(
  items: readonly T[],
  issueNumber: string,
): T {
  return expectDefined(
    items.find((item) => item.issue_number === issueNumber),
    `Expected item with issue_number ${issueNumber}`,
  )
}

let userIdCounter = 0;

export function generateTestUser(): TestUser {
  const timestamp = Date.now();
  const counter = ++userIdCounter;
  const workerId = process.pid || 0;
  return {
    username: `testuser_${timestamp}_${counter}_${workerId}`,
    email: `testuser_${timestamp}_${counter}_${workerId}@example.com`,
    password: 'TestPass123!',
  };
}

export async function registerUser(page: Page, user: TestUser): Promise<void> {
  await page.goto('/register', { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('input[name="username"]', { state: 'visible', timeout: 10000 });
  await page.fill('input[name="username"]', user.username);
  await page.fill('input[name="email"]', user.email);
  await page.fill('input[name="password"]', user.password);
  await page.click('button[type="submit"]');

  try {
    await page.waitForURL('**/', { timeout: 5000 });
  } catch {
    const url = page.url();
    const bodyText = await page.locator('body').textContent();
    throw new Error(
      `Registration failed for user ${user.username}. URL: ${url}. Page content: ${bodyText?.slice(0, 200)}...`
    );
  }
}

export async function loginUser(page: Page, user: TestUser): Promise<string> {
  const response = await page.request.post('/api/v2/auth/login', {
    data: {
      username: user.username,
      password: user.password,
    },
  });

  expect(response.ok()).toBeTruthy();
  const data: unknown = await response.json()
  if (!isAuthResponse(data)) {
    throw new Error(`Unexpected login response shape: ${JSON.stringify(data)}`)
  }
  user.accessToken = data.access_token
  if (!user.accessToken) {
    throw new Error('Login succeeded but no access_token was returned')
  }

  await page.evaluate((token: string) => {
    localStorage.setItem('auth_token', token);
    // SAFETY: the api client reads this global token slot, which the test sets and clears directly
    (window as WindowWithAccessToken).__COMIC_PILE_ACCESS_TOKEN = token;
  }, user.accessToken);

  await page.addInitScript((token: string) => {
    localStorage.setItem('auth_token', token);
    // SAFETY: the api client reads this global token slot, which the test sets and clears directly
    (window as WindowWithAccessToken).__COMIC_PILE_ACCESS_TOKEN = token;
  }, user.accessToken);

  return user.accessToken;
}

export async function getAuthToken(page: Page): Promise<string | null> {
  return await page.evaluate(() => {
    // SAFETY: the api client reads this global token slot, which the test sets and clears directly
    const win = window as WindowWithAccessToken;
    return localStorage.getItem('auth_token') ?? win.__COMIC_PILE_ACCESS_TOKEN ?? null;
  });
}

export async function authHeaders(page: Page) {
  const token = await getAuthToken(page)
  expect(token).toBeTruthy()
  const csrf = await getCsrfToken(page, token)
  return {
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
    Authorization: `Bearer ${token}`,
  }
}

async function getCsrfToken(page: Page, token: string | null): Promise<string> {
  const headers: Record<string, string> = {};
  if (token) {
    headers['Authorization'] = `Bearer ${token}`;
  }
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers,
  });

  if (!response.ok()) {
    throw new Error(`Failed to fetch CSRF token: ${response.status()} ${response.statusText()}`);
  }

  // SAFETY: the test reads only csrf_token from the response body
  const data = await response.json() as { csrf_token?: string };
  if (!data.csrf_token) {
    throw new Error('CSRF bootstrap response did not include csrf_token');
  }

  return data.csrf_token;
}

export async function submitRatingAndWaitForRateResponse(
  page: Page,
  submitAction: () => Promise<void>,
): Promise<void> {
  const rateResponse = page.waitForResponse(
    (response) => response.url().includes('/api/v2/issues/') && response.request().method() === 'PATCH',
  )

  await submitAction()

  await rateResponse
}

export async function createThread(
  page: Page,
  threadData: {
    title: string;
    format: string;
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
    format: threadData.format,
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

  let success = false;
  let attempts = 0;
  const maxAttempts = 7;
  let threadId: number | null = null;

  while (!success && attempts < maxAttempts) {
    const response = await page.request.post('/api/v2/threads', {
      data: dataWithoutTotal,
        headers: jsonHeaders,
      });

    if (response.ok()) {
      success = true;
      const thread = await response.json();
      threadId = thread.id;

      // If total_issues or issue_range is specified, create the issues
      if ((threadData.total_issues || threadData.issue_range) && threadId) {
        const issueRange = threadData.issue_range || `1-${threadData.total_issues}`;
        
        let issueSuccess = false;
        let issueAttempts = 0;
        while (!issueSuccess && issueAttempts < 3) {
          const issuesResponse = await page.request.post(`/api/v2/threads/${threadId}/issues`, {
            data: { issue_range: issueRange },
            headers: jsonHeaders,
          });

          if (issuesResponse.ok()) {
            issueSuccess = true;
            
            // If issues_remaining is 0, mark all issues as read
            if (threadData.issues_remaining === 0 && threadId) {
              const issuesListResponse = await page.request.get(`/api/v2/threads/${threadId}/issues`, {
                headers: authHeaders,
              });
              
              if (issuesListResponse.ok()) {
                const issuesData = await issuesListResponse.json();
                for (const issue of issuesData.issues) {
                  await page.request.post(`/api/v2/issues/${issue.id}/read-markers`, {
                    headers: {
                      ...authHeaders,
                      'X-CSRF-Token': csrfToken,
                    },
                  });
                }
              }
            }
          } else if (issuesResponse.status() === 429) {
            issueAttempts++;
            await new Promise(resolve => setTimeout(resolve, 1000));
          } else {
            const errorText = await issuesResponse.text();
            throw new Error(`Failed to create issues: ${issuesResponse.status()} ${errorText}`);
          }
        }
      }
    } else if (response.status() === 429) {
      attempts++;
      const jitter = Math.random() * 1000;
      const backoffMs = Math.min(3000 * Math.pow(1.5, attempts - 1) + jitter, 20000);
      await new Promise(resolve => setTimeout(resolve, backoffMs));
    } else {
      throw new Error(`Failed to create thread: ${response.status()} ${response.statusText}`);
    }
  }

  if (!success) {
    throw new Error(`Failed to create thread after ${maxAttempts} attempts`);
  }

  if (!threadId) {
    throw new Error('Thread creation succeeded without returning an id');
  }

  return { id: threadId };
}

export async function setupAuthenticatedPage(
  page: Page,
  user?: TestUser
): Promise<TestUser> {
  const testUser = user || generateTestUser();

  await registerUser(page, testUser);
  await loginUser(page, testUser);

  // Use 'domcontentloaded' instead of 'load' to avoid timeout in SPAs
  await page.goto('/', { waitUntil: 'domcontentloaded' });
  await page.locator('#root').waitFor({ state: 'visible' });

  return testUser;
}

export async function cleanupTestUser(page: Page, _user: TestUser): Promise<void> {
  await page.evaluate(() => {
    localStorage.clear();
    // SAFETY: the api client reads this global token slot, which the test sets and clears directly
    delete (window as WindowWithAccessToken).__COMIC_PILE_ACCESS_TOKEN;
  });
}

export async function setRangeInput(page: Page, selector: string, value: string): Promise<void> {
  await page.evaluate(
    ({ selector, value }) => {
      // SAFETY: the selector matches only the control the component rendered
      const input = document.querySelector(selector) as HTMLInputElement;
      if (input) {
        input.value = value;
        input.dispatchEvent(new Event('input', { bubbles: true }));
        input.dispatchEvent(new Event('change', { bubbles: true }));
      }
    },
    { selector, value }
  );
}

export function formatA11yViolations(violations: Violation[]): string {
  if (violations.length === 0) return '';
  return violations
    .map((v) => `  - ${v.id}: ${v.description} (impact: ${v.impact})\n    Targets: ${v.nodes.map((n) => n.target.map(String).join(', ')).join('; ')}`)
    .join('\n');
}

export const SELECTORS = {
	auth: {
		usernameInput: 'input[name="username"]',
		emailInput: 'input[name="email"]',
		passwordInput: 'input[name="password"]',
		submitButton: 'button[type="submit"]',
	},
	threadList: {
		container: '#queue-container',
		threadItem: '[data-testid="queue-thread-item"]',
		newThreadButton: 'button:has-text("Add Series")',
		titleInput: 'label:has-text("Title") + input',
		formatSelect: 'label:has-text("Format") + select',
		issuesRemainingInput: 'label:has-text("Issues Remaining") + input, label:has-text("Issues") + input',
	},
	roll: {
		dieSelector: '#die-selector',
		mainDie: '#main-die-3d',
		rollButton: 'button[aria-label="roll"]',
		headerDieLabel: '#header-die-label',
	},
	rate: {
		ratingInput: '#rating-input',
		submitButton: 'button[data-testid="save-and-continue"]',
		snoozeButton: 'button:has-text("Snooze")',
	},
	thread: {
		title: '[data-testid="comic-header-title"]',
	},
	navigation: {
		homeLink: 'a[href="/"]',
		queueLink: 'a[href="/queue"]',
		analyticsLink: 'a[href="/analytics"]',
		historyLink: 'a[href="/history"]',
	},
	dashboard: {
		threadsContainer: '.your-threads',
	},
	analytics: {
		chartContainer: '.chart-container',
	},
	history: {
		sessionsList: '#sessions-list',
	},
	issues: {
		issueList: '.issue-list',
		issueItem: '.issue-item',
		issueNumber: '.issue-number',
		nextBadge: '.next-badge',
		progressBar: '.progress-bar',
		progressFill: '.progress-fill',
		progressText: '.progress-text',
		filter: 'select[aria-label="Filter issues"]',
		issueIcon: '.issue-icon',
		readDate: '.read-date',
	},
	threadCreate: {
		issuesInput: 'input[placeholder*="0-25"]',
		issuePreview: 'p:has-text("Will create")',
	},
	rollResult: {
		issueNumber: '.reading-progress',
		readingProgress: '.reading-progress',
		issueOf: 'span:has-text("of")',
		completedLabel: 'span:has-text("Completed")',
		inProgressLabel: 'span:has-text("In Progress")',
	},
} as const;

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

/**
 * Seed a deterministic pending Roll through the supported v2 flow. Resolve the
 * reading session first, then offer with every other active thread supplied as
 * a temporary browser snooze so the target is the only eligible candidate. No
 * retired thread selection route is involved.
 */
export async function seedPendingRoll(page: Page, threadId: number): Promise<void> {
  const headers = await authHeaders(page)
  const session = await page.request.post('/api/v2/readingSessions', {
    headers,
    data: { timezone: 'UTC' },
  })
  expect(session.ok(), await session.text()).toBeTruthy()
  // Bound the candidate exclusions to one maximum-size page so another
  // eligible thread cannot be silently left unexcluded and make this fixture
  // nondeterministic.
  const listResponse = await page.request.get('/api/v2/threads?page_size=200', { headers })
  expect(listResponse.ok(), await listResponse.text()).toBeTruthy()
  // SAFETY: the test only reads the thread ids used to narrow the offer pool
  const data = (await listResponse.json()) as {
    threads?: Array<{ id: number }>
    next_page_token?: string | null
  }
  expect(
    data.next_page_token ?? null,
    'seedPendingRoll requires all active threads to fit one 200-row page',
  ).toBeNull()
  const snoozedThreadIds = (data.threads ?? [])
    .map((thread) => thread.id)
    .filter((id) => id !== threadId)
  const offer = await page.request.post('/api/v2/roll/offer', {
    headers,
    data: {
      timezone: 'UTC',
      snoozed_thread_ids: snoozedThreadIds,
      idempotency_key: `seed-offer-${threadId}-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
    },
  })
  expect(offer.ok(), await offer.text()).toBeTruthy()
  // SAFETY: the test only reads the offered thread id it asserts against
  const offered = (await offer.json()) as { thread_id: number }
  expect(offered.thread_id).toBe(threadId)
}

export async function navigateToRatePage(page: Page): Promise<void> {
  // SAFETY: the api client reads this global token slot, which the test sets and clears directly
  const token = await page.evaluate(() => localStorage.getItem('auth_token') ?? (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN)
  const threadsResponse = await page.request.get('/api/v2/threads', {
    headers: { Authorization: `Bearer ${token}` },
  })
  const threadsData = await threadsResponse.json()
  const threads = threadsData.threads ?? threadsData
  expect(threads.length).toBeGreaterThan(0)

  await seedPendingRoll(page, threads[0].id)

  await page.goto('/')
  await expect(page.locator(SELECTORS.rate.ratingInput)).toBeVisible()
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
