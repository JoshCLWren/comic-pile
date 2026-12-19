import type { APIRequestContext } from '@playwright/test';

type CsrfRequestOptions = {
  timeout?: number;
};

/**
 * Fetch a CSRF token for an access token.
 *
 * The Playwright fixtures and the spec helpers share this one copy. Callers
 * keep their own request timeout through `options`.
 */
export async function fetchCsrfToken(
  request: APIRequestContext,
  accessToken: string | null,
  options: CsrfRequestOptions = {},
): Promise<string> {
  const headers: Record<string, string> = {};
  if (accessToken) {
    headers['Authorization'] = `Bearer ${accessToken}`;
  }
  const response = await request.get('/api/v2/auth/csrf', {
    headers,
    ...options,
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
