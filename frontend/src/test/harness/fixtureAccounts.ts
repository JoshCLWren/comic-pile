import type { APIRequestContext } from '@playwright/test';

type TestUser = {
  username: string;
  email: string;
  password: string;
};

async function login(request: APIRequestContext, testUser: TestUser): Promise<{ accessToken: string }> {
  const response = await request.post('/api/v2/auth/login', {
    data: {
      username: testUser.username,
      password: testUser.password,
    },
    timeout: 10000,
  });
  if (!response.ok()) {
    throw new Error(
      `Fixture login failed for ${testUser.username}: ${response.status()} ${response.statusText()}. Response: ${await response.text()}`,
    );
  }
  const loginData = await response.json();
  return { accessToken: loginData.access_token };
}

/** Register a fixture account and sign in. One attempt: a failure is a real failure. */
export async function registerTestUser(
  request: APIRequestContext,
  testUser: TestUser,
): Promise<{ accessToken: string }> {
  const response = await request.post('/api/v2/auth/register', {
    data: testUser,
    timeout: 10000,
  });
  if (!response.ok()) {
    const bodyText = await response.text();
    if (!(response.status() === 400 && bodyText.includes('Username already registered'))) {
      throw new Error(
        `Fixture registration failed for ${testUser.username}: ${response.status()} ${response.statusText()}. Response: ${bodyText}`,
      );
    }
  }
  return login(request, testUser);
}
