import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { NavigateFunction } from 'react-router-dom'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import { useRollActions } from '../pages/RollPage/useRollActions'

interface Entry { state: unknown }

function fakeHistory() {
  const entries: Entry[] = [{ state: null }]
  let index = 0
  const current = () => entries[index]
  const emit = () => {
    queueMicrotask(() => {
      window.dispatchEvent(new PopStateEvent('popstate', { state: current()?.state ?? null }))
    })
  }
  const pushState = vi.fn((state: unknown) => {
    entries.splice(index + 1)
    entries.push({ state })
    index++
  })
  const replaceState = vi.fn((state: unknown) => {
    entries[index] = { state }
  })
  const go = vi.fn((delta = 0) => {
    index = Math.max(0, Math.min(entries.length - 1, index + delta))
    emit()
  })
  const back = vi.fn(() => go(-1))
  return { entries, pushState, replaceState, go, back, current: () => current()?.state }
}

async function settle() {
  await Promise.resolve()
  await Promise.resolve()
}

/**
 * Browser history must stay the source of truth for Roll layers (#7713): a
 * programmatic close consumes its entry, Back/Forward restore the exact stack,
 * and opening the reader collapses the drawer and sheet entries.
 */
describe('useRollPageState layer history (#7713)', () => {
  afterEach(() => vi.restoreAllMocks())

  it('closes the full candidate inspection when a sheet action completes', async () => {
    const fake = fakeHistory()
    vi.spyOn(window.history, 'pushState').mockImplementation(fake.pushState)
    vi.spyOn(window.history, 'replaceState').mockImplementation(fake.replaceState)
    vi.spyOn(window.history, 'go').mockImplementation(fake.go)
    vi.spyOn(window.history, 'back').mockImplementation(fake.back)

    const { result } = renderHook(() => useRollPageState())

    act(() => result.current.openLayer('candidates'))
    act(() => result.current.openLayer('sheet'))

    await act(async () => {
      result.current.closeLayer('sheet', { closeCandidates: true })
      await settle()
      await settle()
    })

    expect(result.current.openLayers).toEqual([])
    expect(fake.current()).toBeNull()
  })

  it('defers Edit navigation until the closed sheet entry is consumed', async () => {
    const fake = fakeHistory()
    vi.spyOn(window.history, 'pushState').mockImplementation(fake.pushState)
    vi.spyOn(window.history, 'replaceState').mockImplementation(fake.replaceState)
    vi.spyOn(window.history, 'go').mockImplementation(fake.go)
    vi.spyOn(window.history, 'back').mockImplementation(fake.back)
    const navigate = vi.fn()
    const noop = vi.fn()

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const actions = useRollActions({
        state,
        pendingSelection: null,
        // SAFETY: the spy stands in for React Router's navigate function and is only asserted against.
        navigate: navigate as NavigateFunction,
        mutations: {
          setDieMutation: { mutate: noop, isPending: false },
          rollMutation: { mutate: noop, isPending: false },
          rerollMutation: { mutate: noop, isPending: false },
          snoozeMutation: { mutate: noop, isPending: false },
          moveToFrontMutation: { mutate: noop, isPending: false },
          moveToBackMutation: { mutate: noop, isPending: false },
          shuffleQueueMutation: { mutate: noop, isPending: false },
          unsnoozeMutation: { mutate: noop, isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView: vi.fn(() => Promise.resolve()),
      })
      return { state, actions }
    })

    act(() => result.current.state.openLayer('candidates'))
    act(() => result.current.state.openLayer('sheet'))
    act(() => result.current.state.setSelectedThread({ id: 1, title: 'Saga' }))

    let edit!: Promise<void>
    act(() => {
      edit = result.current.actions.handleAction('edit')
    })
    expect(navigate).not.toHaveBeenCalled()

    await act(async () => {
      await settle()
      await edit
    })

    expect(navigate).toHaveBeenCalledTimes(1)
    expect(navigate).toHaveBeenCalledWith('/thread/1', { state: { openEditModal: true } })
    expect(fake.current()).toBeNull()
  })

  it('closes the whole inspection after a completed sheet action', async () => {
    const fake = fakeHistory()
    vi.spyOn(window.history, 'pushState').mockImplementation(fake.pushState)
    vi.spyOn(window.history, 'replaceState').mockImplementation(fake.replaceState)
    vi.spyOn(window.history, 'go').mockImplementation(fake.go)
    vi.spyOn(window.history, 'back').mockImplementation(fake.back)
    const noop = vi.fn()
    const moveToFront = vi.fn(() => Promise.resolve())

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const actions = useRollActions({
        state,
        pendingSelection: null,
        // SAFETY: the spy stands in for React Router's navigate function and is only asserted against.
        navigate: noop as NavigateFunction,
        mutations: {
          setDieMutation: { mutate: noop, isPending: false },
          rollMutation: { mutate: noop, isPending: false },
          rerollMutation: { mutate: noop, isPending: false },
          snoozeMutation: { mutate: noop, isPending: false },
          moveToFrontMutation: { mutate: moveToFront, isPending: false },
          moveToBackMutation: { mutate: noop, isPending: false },
          shuffleQueueMutation: { mutate: noop, isPending: false },
          unsnoozeMutation: { mutate: noop, isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView: vi.fn(() => Promise.resolve()),
      })
      return { state, actions }
    })

    act(() => result.current.state.openLayer('candidates'))
    act(() => result.current.state.openLayer('sheet'))
    act(() => result.current.state.setSelectedThread({ id: 1, title: 'Saga' }))

    await act(async () => {
      const action = result.current.actions.handleAction('move-front')
      await settle()
      await settle()
      await action
    })

    expect(moveToFront).toHaveBeenCalledWith(1)
    expect(result.current.state.openLayers).toEqual([])
    expect(fake.current()).toBeNull()
  })

  it('keeps the drawer open when the sheet is dismissed', async () => {
    const fake = fakeHistory()
    vi.spyOn(window.history, 'pushState').mockImplementation(fake.pushState)
    vi.spyOn(window.history, 'replaceState').mockImplementation(fake.replaceState)
    vi.spyOn(window.history, 'go').mockImplementation(fake.go)
    vi.spyOn(window.history, 'back').mockImplementation(fake.back)

    const { result } = renderHook(() => useRollPageState())

    act(() => result.current.openLayer('candidates'))
    act(() => result.current.openLayer('sheet'))

    await act(async () => {
      result.current.setIsActionSheetOpen(false)
      await settle()
    })

    expect(result.current.openLayers).toEqual(['candidates'])
    expect(fake.current()).toEqual({ rollLayers: ['candidates'] })
  })

  it('opens the reader after collapsing the drawer and sheet', async () => {
    const fake = fakeHistory()
    vi.spyOn(window.history, 'pushState').mockImplementation(fake.pushState)
    vi.spyOn(window.history, 'replaceState').mockImplementation(fake.replaceState)
    vi.spyOn(window.history, 'go').mockImplementation(fake.go)
    vi.spyOn(window.history, 'back').mockImplementation(fake.back)
    const noop = vi.fn()

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const actions = useRollActions({
        state,
        pendingSelection: null,
        // SAFETY: the spy stands in for React Router's navigate function and is only asserted against.
        navigate: noop as NavigateFunction,
        mutations: {
          setDieMutation: { mutate: noop, isPending: false },
          rollMutation: { mutate: noop, isPending: false },
          rerollMutation: { mutate: noop, isPending: false },
          snoozeMutation: { mutate: noop, isPending: false },
          moveToFrontMutation: { mutate: noop, isPending: false },
          moveToBackMutation: { mutate: noop, isPending: false },
          shuffleQueueMutation: { mutate: noop, isPending: false },
          unsnoozeMutation: { mutate: noop, isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView: vi.fn(() => Promise.resolve()),
      })
      return { state, actions }
    })

    act(() => result.current.state.openLayer('candidates'))
    act(() => result.current.state.openLayer('sheet'))
    act(() => result.current.state.setSelectedThread({ id: 1, title: 'Saga' }))

    await act(async () => {
      const action = result.current.actions.handleAction('read')
      await settle()
      await settle()
      await settle()
      await action
    })

    expect(result.current.state.openLayers).toEqual(['reader'])
    expect(fake.current()).toEqual({ rollLayers: ['reader'] })
  })

  it('syncs history through open, back, forward, escape-close and reader reset', async () => {
    const fake = fakeHistory()
    vi.spyOn(window.history, 'pushState').mockImplementation(fake.pushState)
    vi.spyOn(window.history, 'replaceState').mockImplementation(fake.replaceState)
    vi.spyOn(window.history, 'go').mockImplementation(fake.go)
    vi.spyOn(window.history, 'back').mockImplementation(fake.back)

    const { result } = renderHook(() => useRollPageState())

    act(() => result.current.openLayer('candidates'))
    act(() => result.current.openLayer('sheet'))
    expect(result.current.openLayers).toEqual(['candidates', 'sheet'])
    expect(fake.current()).toEqual({ rollLayers: ['candidates', 'sheet'] })

    await act(async () => {
      fake.go(-1)
      await settle()
    })
    expect(result.current.openLayers).toEqual(['candidates'])

    await act(async () => {
      fake.go(1)
      await settle()
    })
    expect(result.current.openLayers).toEqual(['candidates', 'sheet'])

    await act(async () => {
      result.current.closeLayer('sheet')
      await settle()
    })
    expect(result.current.openLayers).toEqual(['candidates'])
    expect(fake.current()).toEqual({ rollLayers: ['candidates'] })

    await act(async () => {
      result.current.closeLayer('candidates')
      await settle()
    })
    expect(result.current.openLayers).toEqual([])
    expect(fake.current()).toBeNull()

    // Rapid close then reader open from candidate + sheet.
    act(() => result.current.openLayer('candidates'))
    act(() => result.current.openLayer('sheet'))
    await act(async () => {
      result.current.closeLayer('sheet')
      result.current.openLayer('reader')
      await settle()
      await settle()
    })
    expect(result.current.openLayers).toEqual(['reader'])
    expect(fake.current()).toEqual({ rollLayers: ['reader'] })

    await act(async () => {
      fake.go(-1)
      await settle()
    })
    expect(result.current.openLayers).toEqual([])
    expect(fake.current()).toBeNull()
  })
})
