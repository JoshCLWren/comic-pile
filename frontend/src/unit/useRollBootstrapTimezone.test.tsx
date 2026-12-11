import { renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { type ReactNode } from 'react'
import { beforeEach, expect, it, vi } from 'vitest'
import { resolveBrowserTimezone, useRollBootstrap } from '../hooks/useRollBootstrap'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { ToastProvider } from '../contexts/ToastProvider'
import { cast } from '../utils/cast'

function makeBootstrapApi() {
  return { get: vi.fn(), switchPrerequisite: vi.fn() }
}

const bootstrapApi = makeBootstrapApi()
const mockedBootstrap = bootstrapApi.get

const bootstrapResponse: RollBootstrapResponse = {
  user_id: 1,
  pending_thread_id: null,
  last_rolled_result: null,
  active_thread: null,
  roll_pool: [],
  snoozed_threads: [],
  snoozed_count: 0,
}

function createTestWrapper() {
  const client = new QueryClient()
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <ToastProvider>{children}</ToastProvider>
    </QueryClientProvider>
  )
  return { client, wrapper }
}

function renderBootstrap() {
  const { wrapper } = createTestWrapper()
  return renderHook(() => useRollBootstrap(bootstrapApi), { wrapper })
}

beforeEach(() => {
  bootstrapApi.get.mockReset()
})

it('captures the browser-resolved timezone on the initial bootstrap fetch', async () => {
  mockedBootstrap.mockResolvedValue(bootstrapResponse)

  const { result } = renderBootstrap()

  await waitFor(() => expect(result.current.isPending).toBe(false))
  expect(result.current.data).toBe(bootstrapResponse)

  const expectedTimezone = Intl.DateTimeFormat().resolvedOptions().timeZone
  expect(mockedBootstrap).toHaveBeenCalledWith(expectedTimezone)
})

it('resolves to undefined when the browser cannot resolve a timezone', () => {
  const originalDateTimeFormat = Intl.DateTimeFormat
  // SAFETY: Test replaces DateTimeFormat with a throwing stub to simulate missing Intl; the cast preserves the constructor signature for the partial global override.
  const brokenIntl = {
    ...Intl,
    DateTimeFormat: cast<typeof Intl.DateTimeFormat>(() => {
      throw new Error('Intl unavailable')
    }),
  }
  Object.defineProperty(globalThis, 'Intl', {
    configurable: true,
    writable: true,
    value: brokenIntl,
  })

  try {
    expect(resolveBrowserTimezone()).toBeUndefined()
  } finally {
    Object.defineProperty(globalThis, 'Intl', {
      configurable: true,
      writable: true,
      value: { ...brokenIntl, DateTimeFormat: originalDateTimeFormat },
    })
  }
})
