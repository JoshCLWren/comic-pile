import { test as base } from '@playwright/test'

type QueuedResponse = {
  status: number
  body: unknown
  networkError: string | null
  persistent: boolean
}

type MockObject = {
  name?: string
  as: (name: string) => MockObject
  reply: (status: number, body?: unknown) => MockObject
  replyOnce: (status: number, body?: unknown) => MockObject
  replyAlways: (status: number, body?: unknown) => MockObject
  networkErrorMethod: (message: string) => MockObject
  networkErrorAlways: (message: string) => MockObject
}

type AuthFixtures = {
  mockApi: {
    setupAuthUser: () => Promise<void>
    get: (path: string) => MockObject
    post: (path: string) => MockObject
  }
}

function normalizePath(path: string): string {
  return path.replace(/^\/api/, '')
}

export const test = base.extend<AuthFixtures>({
  mockApi: async ({ page }, use) => {
    const apiQueues = new Map<string, QueuedResponse[]>()

    function queueKey(method: string, path: string): string {
      return `${method}:${normalizePath(path)}`
    }

    function findQueueForRequest(method: string, url: string): QueuedResponse[] | undefined {
      for (const [key, queue] of apiQueues.entries()) {
        const [queueMethod, queuePath] = key.split(':', 2)
        if (queueMethod !== method) continue
        if (url.includes(queuePath)) return queue
      }
      return undefined
    }

    await page.route('**/api/**', async (route) => {
      const request = route.request()
      const url = request.url()
      const method = request.method()

      const queue = findQueueForRequest(method, url)

      if (queue && queue.length > 0) {
        // Persistent entries answer every matching request (bounded-retry auth
        // flows re-hit the same endpoint) until a later reply replaces them.
        const next = queue[0]
        if (!next.persistent) {
          queue.shift()
        }
        if (next.networkError) {
          await route.abort('failed')
        } else {
          await route.fulfill({
            status: next.status,
            contentType: 'application/json',
            body: JSON.stringify(next.body ?? {}),
          })
        }
        return
      }

      await route.continue()
    })

    function createMock(method: string, path: string): MockObject {
      const key = queueKey(method, path)
      if (!apiQueues.has(key)) apiQueues.set(key, [])
      const queue = apiQueues.get(key)!

      const mock: MockObject = {
        as: (name: string) => {
          mock.name = name
          return mock
        },
        reply: (status: number, body?: unknown) => {
          queue.length = 0
          queue.push({ status, body: body ?? null, networkError: null, persistent: false })
          return mock
        },
        replyOnce: (status: number, body?: unknown) => {
          queue.push({ status, body: body ?? null, networkError: null, persistent: false })
          return mock
        },
        replyAlways: (status: number, body?: unknown) => {
          queue.length = 0
          queue.push({ status, body: body ?? null, networkError: null, persistent: true })
          return mock
        },
        networkErrorMethod: (message: string) => {
          queue.push({ status: 0, body: null, networkError: message || 'failed', persistent: false })
          return mock
        },
        networkErrorAlways: (message: string) => {
          queue.length = 0
          queue.push({ status: 0, body: null, networkError: message || 'failed', persistent: true })
          return mock
        },
      }
      return mock
    }

    const mockApi = {
      setupAuthUser: async () => {
        // Authenticated boot fixtures model a browser that already holds the
        // access token returned by the login they stand in for.
        await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
        mockApi.post('/api/v2/auth/login').as('login').reply(200, {
          access_token: 'test-access-token',
          refresh_token: 'test-refresh-token',
        })

        mockApi.get('/api/v2/auth/me').as('authMe').reply(200, {
          id: 1,
          username: 'testuser',
          email: 'test@example.com',
          created_at: '2023-01-01T00:00:00Z',
          last_login: '2023-01-01T00:00:00Z',
          preferences: { theme: 'classic' },
        })

        // Session renewal must stay inside the mock: a real refresh against
        // the backend would 401 and end the mocked session mid-test.
        mockApi.post('/api/v2/auth/refresh').as('refresh').replyAlways(200, {
          access_token: 'test-access-token',
          refresh_token: 'test-refresh-token',
        })
      },

      get: (path: string) => createMock('GET', path),
      post: (path: string) => createMock('POST', path),
    }

    await use(mockApi)
  },
})

export { expect } from '@playwright/test'
