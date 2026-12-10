import { test as base, type APIRequestContext, type Page, type TestInfo } from '@playwright/test';

type TestFixtures = {
  page: Page;
  allowExpectedBrowserFailures: {
    allow: (...expectedFailures: ExpectedBrowserFailure[]) => void;
    isAllowed: (failure: BrowserFailure) => boolean;
  };
  freshUserPage: Page;
  authenticatedPage: Page;
  authenticatedWithThreadsPage: Page;
  authenticatedWithLargeQueuePage: Page;
  authenticatedWithProductionQueuePage: Page;
  testUser: {
    email: string;
    password: string;
    username: string;
    accessToken?: string;
  };
};

type BrowserFailureCategory = 'console' | 'pageerror' | 'requestfailed';

type BrowserFailure = {
  category: BrowserFailureCategory;
  message: string;
};

type ExpectedBrowserFailure = {
  category: BrowserFailureCategory;
  message: string;
};

type TestUser = {
  username: string;
  email: string;
  password: string;
};

let fixtureUserCounter = 0;

async function getCsrfToken(request: APIRequestContext, accessToken: string): Promise<string> {
  const response = await request.get('/api/v2/auth/csrf', {
    headers: {
      'Authorization': `Bearer ${accessToken}`,
    },
    timeout: 10000,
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

async function registerWithRetry(
  request: APIRequestContext,
  testUser: TestUser,
  maxRetries = 3,
): Promise<{ accessToken: string }> {
  for (let attempt = 0; attempt < maxRetries; attempt++) {
    try {
      const registerResponse = await request.post('/api/v2/auth/register', {
        data: testUser,
        timeout: 10000,
      });

      if (!registerResponse.ok()) {
        const bodyText = await registerResponse.text();

        if (registerResponse.status() === 400 && bodyText.includes('Username already registered')) {
          const loginResponse = await request.post('/api/v2/auth/login', {
            data: {
              username: testUser.username,
              password: testUser.password,
            },
            timeout: 10000,
          });

          if (loginResponse.ok()) {
            const loginData = await loginResponse.json();
            return { accessToken: loginData.access_token };
          }
        }

        const error = new Error(
          `Fixture registration failed for ${testUser.username}: ${registerResponse.status()} ${registerResponse.statusText()}. Response: ${bodyText}`
        );
        console.error(error.message);
        throw error;
      }

      const loginResponse = await request.post('/api/v2/auth/login', {
        data: {
          username: testUser.username,
          password: testUser.password,
        },
        timeout: 10000,
      });

      if (!loginResponse.ok()) {
        const bodyText = await loginResponse.text();
        const error = new Error(
          `Fixture login failed for ${testUser.username}: ${loginResponse.status()} ${loginResponse.statusText()}. Response: ${bodyText}`
        );
        console.error(error.message);
        throw error;
      }

      const loginData = await loginResponse.json();
      return { accessToken: loginData.access_token };
    } catch (e) {
      if (attempt === maxRetries - 1) {
        throw e;
      }
      await new Promise(resolve => setTimeout(resolve, 500 * (attempt + 1)));
    }
  }
  throw new Error('Registration retry failed');
}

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

async function createThreadsForUser(
  request: APIRequestContext,
  accessToken: string,
  threadCount: number,
): Promise<void> {
  const csrfToken = await getCsrfToken(request, accessToken);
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

function isExpectedAnonymousAuthProbe(message: string): boolean {
  // Console logs print the request pathname (e.g. `/v2/auth/me`) while
  // requestfailed entries print the full URL (`.../api/v2/auth/me`), so strip
  // the optional `/api` mount prefix from the message and probe paths before matching.
  const anonymousProbePaths = [
    '/v2/auth/me',
    '/v2/auth/refresh',
    '/threads/',
    '/v2/dependencies/blocked',
  ];
  const normalizedMessage = message.replace(/\/api(?=\/)/g, '');
  const normalizedProbePaths = anonymousProbePaths.map((path) => path.replace(/\/api(?=\/)/g, ''));
  return normalizedProbePaths.some(
    (path) => normalizedMessage.includes(path) || normalizedMessage.includes(path.replace(/^\//, '')),
  ) && (message.includes('401') || message.includes('due to access control checks'));
}

function isExpectedBrowserNoise(message: string): boolean {
  const isExternalFontFailure = (
    message.includes('fonts.googleapis.com')
    || message.includes('fonts.gstatic.com')
  ) && (
    message.includes('404')
    || message.includes('Failed to load resource')
    || message.includes('downloadable font: download failed')
  );

  // The latest-replacement-snapshot read is a documented nullable probe: 404
  // means "no reversible snapshot for this list", which the client maps to null.
  const isExpectedReplacementSnapshotProbe = (
    message.includes('/replacement-snapshots/latest')
    && message.includes('404')
  );

  return (
    isExpectedReplacementSnapshotProbe
    || (message.includes('GPU stall due to ReadPixels') && message.includes('GL Driver Message'))
    || message.includes("Couldn't load preload assets")
    || (message.includes('Network Error') && message.includes('/assets/'))
    || message.includes('Failed to fetch user: Error @')
    || message.includes('Failed to rate thread: Network error. Please check your connection and try again.')
    || message.includes('Failed to snooze thread: Network error. Please check your connection and try again.')
    || isExternalFontFailure
    || message.includes('downloadable font: download failed')
    || message.includes('This site appears to use a scroll-linked positioning effect.')
    || (message.includes('XMLHttpRequest cannot load') && message.includes('due to access control checks.'))
    || message.includes('TypeError: Importing a module script failed.')
    || message.includes('Unable to preload CSS for /assets/')
    || message.includes('WARNING: Too many active WebGL contexts. Oldest context will be lost.')
    || message.includes('There are too many active WebGL contexts on this page, the oldest context will be lost.')
    || message.includes('THREE.WebGLRenderer: A WebGL context could not be created.')
    || message.includes('THREE.WebGLRenderer: Error creating WebGL context.')
    || message.includes('WebGL initialization failed: Error')
    || message.includes('Failed to create WebGL context: WebGL creation failed:')
  );
}

async function assertBrowserHealth(
  testInfo: TestInfo,
  consoleMessages: string[],
  pageErrors: string[],
  failedRequests: string[],
  allowExpectedBrowserFailures: { isAllowed: (failure: BrowserFailure) => boolean },
): Promise<void> {
  const unexpectedConsoleMessages = consoleMessages.filter(
    (message) => !isExpectedAnonymousAuthProbe(message) && !isExpectedBrowserNoise(message),
  );
  const unexpectedPageErrors = pageErrors.filter(
    (message) => !isExpectedAnonymousAuthProbe(message) && !isExpectedBrowserNoise(message),
  );
  const browserFailures: BrowserFailure[] = [
    ...unexpectedConsoleMessages.map((message) => ({ category: 'console' as const, message })),
    ...unexpectedPageErrors.map((message) => ({ category: 'pageerror' as const, message })),
    ...failedRequests.map((message) => ({ category: 'requestfailed' as const, message })),
  ];
  const failures = browserFailures.flatMap((failure) =>
    !allowExpectedBrowserFailures.isAllowed(failure)
      ? [`${failure.category}: ${failure.message}`]
      : [],
  );

  if (failures.length === 0) {
    return;
  }

  await testInfo.attach('browser-health-failures', {
    body: failures.join('\n'),
    contentType: 'text/plain',
  });
  throw new Error(`Browser health checks failed:\n${failures.join('\n')}`);
}

export const test = base.extend<TestFixtures>({
  allowExpectedBrowserFailures: async ({}, use) => {
    const expectedBrowserFailures: ExpectedBrowserFailure[] = [];
    await use({
      allow: (...failures: ExpectedBrowserFailure[]) => {
        expectedBrowserFailures.push(...failures);
      },
      isAllowed: (failure: BrowserFailure) => expectedBrowserFailures.some(
        (expected) => expected.category === failure.category && failure.message.includes(expected.message),
      ),
    });
  },

  page: async ({ page, allowExpectedBrowserFailures }, use, testInfo) => {
    const consoleMessages: string[] = [];
    const pageErrors: string[] = [];
    const failedRequests: string[] = [];

    page.on('console', (message) => {
      if (message.type() === 'error' || message.type() === 'warning') {
        consoleMessages.push(`${message.type()}: ${message.text()} @ ${message.location().url}`);
      }
    });
    page.on('pageerror', (error) => {
      pageErrors.push(error.stack ?? error.message);
    });
    page.on('requestfailed', (request) => {
      const errorText = request.failure()?.errorText ?? '';
      if (
        errorText === 'net::ERR_ABORTED'
        || errorText === 'NS_BINDING_ABORTED'
        || errorText === 'Load request cancelled'
        || request.url().includes('fonts.googleapis.com')
        || request.url().includes('fonts.gstatic.com')
      ) {
        return;
      }
      failedRequests.push(`${request.method()} ${request.url()} — ${errorText || 'unknown error'}`);
    });

    await use(page);
    await assertBrowserHealth(
      testInfo,
      consoleMessages,
      pageErrors,
      failedRequests,
      allowExpectedBrowserFailures,
    );
  },

  freshUserPage: async ({ page, request }, use) => {
    const counter = ++fixtureUserCounter;
    const timestamp = Date.now();
    const workerId = process.pid ?? 0;
    const testUser = {
      username: `auth_fresh_${timestamp}_${counter}_${workerId}`,
      email: `auth_fresh_${timestamp}_${counter}_${workerId}@example.com`,
      password: 'TestPass123!',
    };

    const { accessToken } = await registerWithRetry(request, testUser);

    await page.addInitScript((token: string) => {
      localStorage.setItem('auth_token', token);
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN = token;
    }, accessToken);

    await page.goto('/', { waitUntil: 'domcontentloaded' });

    await use(page);

    await page.evaluate(() => {
      localStorage.clear();
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      delete (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN;
    });

    try {
      await request.post('/api/v2/auth/logout', {
        headers: {
          'Authorization': `Bearer ${accessToken}`,
        },
      });
    } catch (e) {
      console.warn('Failed to logout fresh user:', e);
    }
  },

   authenticatedPage: async ({ page, request }, use) => {
     const counter = ++fixtureUserCounter;
     const timestamp = Date.now();
     const workerId = process.pid ?? 0;
     const testUser = {
       username: `auth_${timestamp}_${counter}_${workerId}`,
       email: `auth_${timestamp}_${counter}_${workerId}@example.com`,
       password: 'TestPass123!',
     };

     const { accessToken } = await registerWithRetry(request, testUser);

     // Keep clearing and installing the token in one script: Playwright does
     // not guarantee the execution order of separately registered init scripts.
     await page.addInitScript((token: string) => {
       if (window.location.protocol !== 'http:' && window.location.protocol !== 'https:') return;
       localStorage.clear();
       localStorage.setItem('auth_token', token);
       // SAFETY: the api client reads this global token slot, which the test sets and clears directly
       (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN = token;
     }, accessToken);

     // Navigate to home page
     // Use 'domcontentloaded' instead of 'load' to avoid timeout in SPAs
     await page.goto('/', { waitUntil: 'domcontentloaded' });

     await page.locator('#root').waitFor({ state: 'visible' });

     await use(page);

    // Stop the app before revoking authentication. Otherwise background query
    // requests race logout and report teardown-only 401s as browser failures.
    // The per-test browser context owns and discards its localStorage.
    await page.goto('about:blank');
    try {
      await request.post('/api/v2/auth/logout', {
        headers: {
          'Authorization': `Bearer ${accessToken}`,
        },
      });
    } catch {
      // Ignore logout errors during cleanup
    }
  },

  authenticatedWithThreadsPage: async ({ page, request }, use) => {
    const counter = ++fixtureUserCounter;
    const timestamp = Date.now();
    const workerId = process.pid ?? 0;
    const testUser = {
      username: `auth_threads_${timestamp}_${counter}_${workerId}`,
      email: `auth_threads_${timestamp}_${counter}_${workerId}@example.com`,
      password: 'TestPass123!',
    };

    const { accessToken } = await registerWithRetry(request, testUser);
    await createThreadsForUser(request, accessToken, 3);

    await page.addInitScript((token: string) => {
      localStorage.setItem('auth_token', token);
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN = token;
    }, accessToken);

    // Use 'domcontentloaded' instead of 'load' to avoid timeout in SPAs
    await page.goto('/', { waitUntil: 'domcontentloaded' });

    await use(page);

    await page.evaluate(() => {
      localStorage.clear();
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      delete (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN;
    });
  },

  authenticatedWithLargeQueuePage: async ({ page, request }, use) => {
    const counter = ++fixtureUserCounter;
    const timestamp = Date.now();
    const workerId = process.pid ?? 0;
    const testUser = {
      username: `auth_large_${timestamp}_${counter}_${workerId}`,
      email: `auth_large_${timestamp}_${counter}_${workerId}@example.com`,
      password: 'TestPass123!',
    };

    const { accessToken } = await registerWithRetry(request, testUser);
    await createThreadsForUser(request, accessToken, 60);

    await page.addInitScript((token: string) => {
      localStorage.setItem('auth_token', token);
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN = token;
    }, accessToken);

    // Use 'domcontentloaded' instead of 'load' to avoid timeout in SPAs
    await page.goto('/', { waitUntil: 'domcontentloaded' });

    await use(page);

    await page.evaluate(() => {
      localStorage.clear();
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      delete (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN;
    });
  },

  authenticatedWithProductionQueuePage: async ({ page, request }, use) => {
    const counter = ++fixtureUserCounter;
    const timestamp = Date.now();
    const workerId = process.pid ?? 0;
    const testUser = {
      username: `auth_prod_${timestamp}_${counter}_${workerId}`,
      email: `auth_prod_${timestamp}_${counter}_${workerId}@example.com`,
      password: 'TestPass123!',
    };

    const { accessToken } = await registerWithRetry(request, testUser);
    
    // Create 250 threads to ensure 5+ pages (page size 50)
    await createThreadsForUser(request, accessToken, 250);

    await page.addInitScript((token: string) => {
      localStorage.setItem('auth_token', token);
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN = token;
    }, accessToken);

    await page.goto('/', { waitUntil: 'domcontentloaded' });

    await use(page);

    await page.evaluate(() => {
      localStorage.clear();
      // SAFETY: the api client reads this global token slot, which the test sets and clears directly
      delete (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN;
    });
  },


  testUser: async ({}, use) => {
    const counter = ++fixtureUserCounter;
    const timestamp = Date.now();
    const workerId = process.pid ?? 0;
    const testUser = {
      username: `test_${timestamp}_${counter}_${workerId}`,
      email: `test_${timestamp}_${counter}_${workerId}@example.com`,
      password: 'TestPass123!',
    };
    await use(testUser);
  },
});

export { expect } from '@playwright/test';