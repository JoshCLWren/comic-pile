import { test as base, type Page } from '@playwright/test';
import { installAuthenticatedInitScript } from './authInitScript';
import {
  assertBrowserHealth,
  type BrowserFailure,
  type ExpectedBrowserFailure,
} from './harness/browserHealth';
import { registerWithRetry } from './harness/fixtureAccounts';
import { createThreadsForUser } from './harness/fixtureThreads';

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

let fixtureUserCounter = 0;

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

     await installAuthenticatedInitScript(page, accessToken);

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