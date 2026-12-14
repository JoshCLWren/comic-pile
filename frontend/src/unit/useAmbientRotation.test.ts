import { act, renderHook } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { useAmbientRotation } from '../hooks/useAmbientRotation'

const pool = Array.from({ length: 15 }, (_, id) => ({ id, coverUrl: String(id) }))
const advance = (ms = 12000) => act(() => vi.advanceTimersByTime(ms))
afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})

it('asks for one small batch only at the tick and freezes late pages during pause', () => {
  vi.useFakeTimers()
  const wall = renderHook(({ active, size }) => useAmbientRotation(pool.slice(0, size), 12, active, true),
    { initialProps: { active: true, size: 12 } })
  const old = wall.result.current.covers
  advance(11999)
  expect(wall.result.current.need).toBe(0)
  advance(1)
  expect(wall.result.current.need).toBe(15)
  wall.rerender({ active: false, size: 15 })
  advance(60000)
  expect(wall.result.current.covers).toEqual(old)
  expect(wall.result.current.need).toBe(0)
  wall.rerender({ active: true, size: 15 })
  advance(1)
  const next = wall.result.current.covers
  expect(next.filter((item, i) => item !== old[i])).toHaveLength(3)
  expect(new Set(next).size).toBe(12)
  wall.unmount()
  expect(vi.getTimerCount()).toBe(0)
})

it('keeps the failed slot’s previous cover available and never shifts adjacent art', () => {
  vi.useFakeTimers()
  const wall = renderHook(items => useAmbientRotation(items, 12, true, false), { initialProps: pool })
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
  const query = window.matchMedia('(prefers-reduced-motion: reduce)')
  vi.spyOn(window, 'matchMedia').mockReturnValue({ ...query, matches: true,
    addEventListener: vi.fn(), removeEventListener: vi.fn() })
  const wall = renderHook(() => useAmbientRotation(pool, 12, true, false))
  advance(60000)
  expect(wall.result.current.covers).toEqual(pool.slice(0, 12))
  expect(wall.result.current.rotating).toBe(false)
})
