import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, expect, it, vi } from 'vitest'
import { useAmbientRotation } from '../hooks/useAmbientRotation'

const pool = Array.from({ length: 15 }, (_, id) => ({ id, coverUrl: String(id) }))
const advance = (ms = 12000) => act(() => vi.advanceTimersByTime(ms))
afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('rotates from the loaded pool on a tick and freezes during pause', () => {
  vi.useFakeTimers()
  const wall = renderHook(({ active, size }) => useAmbientRotation(pool.slice(0, size), 12, active),
    { initialProps: { active: true, size: 15 } })
  const old = wall.result.current.covers
  act(() => vi.advanceTimersByTime(11999))
  expect(wall.result.current.covers).toEqual(old)
  advance()
  const next = wall.result.current.covers
  expect(next.filter((item, i) => item !== old[i])).toHaveLength(3)
  expect(new Set(next).size).toBe(12)
  expect(next.every(item => pool.some(entry => entry.coverUrl === item.coverUrl))).toBe(true)
  wall.rerender({ active: false, size: 15 })
  advance(60000)
  expect(wall.result.current.covers).toEqual(next)
  wall.rerender({ active: true, size: 15 })
  advance()
  const resumed = wall.result.current.covers
  expect(resumed.filter((item, i) => item !== next[i])).toHaveLength(3)
  expect(resumed.every(item => pool.some(entry => entry.coverUrl === item.coverUrl))).toBe(true)
  wall.unmount()
  expect(vi.getTimerCount()).toBe(0)
})

it('keeps the failed slot’s previous cover available and never shifts adjacent art', () => {
  vi.useFakeTimers()
  const wall = renderHook(items => useAmbientRotation(items, 12, true), { initialProps: pool })
  advance()
  const changed = wall.result.current.covers
  expect(changed[0]).toBe(pool[12])
  wall.rerender(pool.filter(item => item !== pool[12]))
  expect(wall.result.current.covers).toEqual([pool[0], ...changed.slice(1)])
  advance()
  expect(new Set(wall.result.current.covers).size).toBe(12)
})

it('does not schedule motion in reduced mode', () => {
  vi.useFakeTimers()
  // jsdom has no window.matchMedia; stub a complete MediaQueryList instead of
  // querying the real one (which throws before the hook ever renders).
  vi.stubGlobal('matchMedia', vi.fn((query: string) => ({
    matches: true, media: query, onchange: null,
    addEventListener: vi.fn(), removeEventListener: vi.fn(),
    addListener: vi.fn(), removeListener: vi.fn(), dispatchEvent: vi.fn(() => true),
  })))
  const wall = renderHook(() => useAmbientRotation(pool, 12, true))
  advance(60000)
  expect(wall.result.current.covers).toEqual(pool.slice(0, 12))
  expect(wall.result.current.rotating).toBe(false)
})
