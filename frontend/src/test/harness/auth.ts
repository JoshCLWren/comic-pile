import { type Page, expect } from '@playwright/test';
import { isObject, isString } from '../../utils/runtimeChecks';
import { fetchCsrfToken } from './csrf';

type WindowWithAccessToken = Window & { __COMIC_PILE_ACCESS_TOKEN?: string };

export type TestUser = {
  email: string;
  password: string;
  username: string;
  accessToken?: string;
};

export function isAuthResponse(data: unknown): data is { access_token: string } {
  return isObject(data) && isString(data.access_token)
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

export async function getCsrfToken(page: Page, token: string | null): Promise<string> {
  return fetchCsrfToken(page.request, token);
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
