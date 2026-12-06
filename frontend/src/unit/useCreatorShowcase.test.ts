import { describe, expect, it, vi } from 'vitest'
import { renderHook, waitFor } from '@testing-library/react'
import { useCreatorShowcase } from '../hooks/useCreatorShowcase'
import { queryKeys } from '../query/queryKeys'
import type { CreatorShowcaseApi, ShowcaseResponse } from '../services/api-creator-showcase'

function api(result: ShowcaseResponse): CreatorShowcaseApi {
  return { get: vi.fn().mockResolvedValue(result) }
}

const empty: ShowcaseResponse = { scenes: [], coverage_note: null }

describe('useCreatorShowcase', () => {
  it('uses the canonical creators-prefixed key so credit changes refresh it', () => {
    expect(queryKeys.creators.ambientShowcase()).toEqual(['creators', 'ambient-showcase'])
  })

  it('reads once, shares the cached scenes, and skips a hidden surface', async () => {
    const service = api(empty)
    const { result, unmount } = renderHook(() => useCreatorShowcase(true, service))
    await waitFor(() => expect(result.current.data).toEqual(empty))
    expect(service.get).toHaveBeenCalledTimes(1)

    unmount()
    const second = renderHook(() => useCreatorShowcase(true, service))
    await waitFor(() => expect(second.result.current.data).toEqual(empty))
    expect(service.get, 'bounded cached sample is reused across surfaces').toHaveBeenCalledTimes(1)

    const hidden = api(empty)
    renderHook(() => useCreatorShowcase(false, hidden))
    expect(hidden.get).not.toHaveBeenCalled()
  })

  it('forwards an abort signal for navigation-safe reads', async () => {
    const service: CreatorShowcaseApi = {
      get: vi.fn().mockImplementation((signal?: AbortSignal) => {
        expect(signal).toBeInstanceOf(AbortSignal)
        return Promise.resolve(empty)
      }),
    }
    renderHook(() => useCreatorShowcase(true, service))
    await waitFor(() => expect(service.get).toHaveBeenCalled())
  })
})
