/**
 * #7413: the Roll tap needs no network to answer. The tap marks the roll busy
 * and starts the throw in the same act, sends one offer and picks no face of
 * its own. A late face lands when it arrives. A late failure leaves one offer
 * and a usable button, with no blind resubmission. Fake timers only.
 */
import { act } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ROLL_SETTLE_TIMEOUT_MS } from '../pages/RollPage/useRollActions'
import type { RollResponse } from '../types'
import type { DiceFaceArt } from '../components/diceTypes'
import { readRollPendingSelection } from '../state/rollPendingSelection'
import { faceArt, flushMicrotasks, renderActions, rollResponse } from './testUtils/rollActionsHarness'

function deferredRoll() {
  let resolve: (value: RollResponse) => void = () => {}
  let reject: (reason: Error) => void = () => {}
  const roll = vi.fn<() => Promise<RollResponse>>(() => new Promise<RollResponse>((ok, fail) => {
    resolve = ok
    reject = fail
  }))
  return { roll, resolve: (value: RollResponse) => resolve(value), reject: (reason: Error) => reject(reason) }
}

describe('Roll tap with a late face (#7413)', () => {
  beforeEach(() => { vi.useFakeTimers(); localStorage.clear() })
  afterEach(() => { vi.useRealTimers() })

  it.each([true, false])('opens the offered comic after a tap on a loading pool (pool resolves first: %s)', async (poolFirst) => {
    const offer = rollResponse(3, 4)
    const pending = deferredRoll()
    const roll = pending.roll
    const enter = vi.fn(() => Promise.resolve())
    const presentation = { faces: Array<DiceFaceArt>() }
    const { result } = renderActions(roll, enter, presentation)
    act(() => result.current.actions.handleRoll())
    if (poolFirst) presentation.faces = faceArt
    pending.resolve(offer)
    await flushMicrotasks()
    if (poolFirst) {
      expect(result.current.actions.spin).toMatchObject({ face: 4, threadId: 903, issueId: 103 })
      act(() => result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 4))
    } else {
      expect(result.current.actions.spin).toBeNull()
      presentation.faces = faceArt
    }
    expect(enter).toHaveBeenCalledExactlyOnceWith(903, 4, offer)
    expect(readRollPendingSelection(1)).toMatchObject({ threadId: 903, issueId: 103 })
    expect(result.current.state.errorMessage).toBeFalsy()
    expect(roll).toHaveBeenCalledTimes(1)
  })

  it('acknowledges the tap at once, sends one offer and picks no local face while the network waits', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const offer = deferredRoll()
    const { result } = renderActions(offer.roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    // Same act as the tap: busy, a launch for the throw, and no face yet.
    expect(result.current.state.isRolling).toBe(true)
    expect(result.current.actions.launch).not.toBeNull()
    expect(result.current.actions.spin).toBeNull()
    expect(offer.roll).toHaveBeenCalledTimes(1)

    // Five seconds of network delay and more taps: still one offer, no face.
    act(() => {
      vi.advanceTimersByTime(5000)
      result.current.actions.handleRoll()
    })
    await flushMicrotasks()
    expect(offer.roll).toHaveBeenCalledTimes(1)
    expect(result.current.actions.spin).toBeNull()
    expect(result.current.state.rolledResult).toBeNull()
    expect(enterRatingView).not.toHaveBeenCalled()

    offer.resolve(rollResponse(3, 2))
    await flushMicrotasks()
    expect(result.current.actions.spin).toMatchObject({ face: 4, issueId: 103, threadId: 903 })
    act(() => { result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 4) })
    expect(result.current.state.isRolling).toBe(false)
    expect(enterRatingView).toHaveBeenCalledExactlyOnceWith(903, 2, expect.objectContaining({ thread_id: 903 }))
    expect(offer.roll).toHaveBeenCalledTimes(1)
  })

  it('leaves one offer and a usable button when a late offer fails', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const offer = deferredRoll()
    const { result } = renderActions(offer.roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    act(() => { vi.advanceTimersByTime(ROLL_SETTLE_TIMEOUT_MS + 3000) })
    offer.reject(new Error('network down'))
    await flushMicrotasks()
    act(() => { vi.advanceTimersByTime(ROLL_SETTLE_TIMEOUT_MS * 2) })
    expect(result.current.state.isRolling).toBe(false)
    expect(result.current.actions.spin).toBeNull()
    expect(offer.roll).toHaveBeenCalledTimes(1)
    expect(result.current.state.errorMessage).toBe('That roll did not go through. Tap the die to try again.')
    expect(enterRatingView).not.toHaveBeenCalled()
  })

  it('retries a late roll once more and lands only the newest answer (#7522)', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const answers: Array<{ ok: (value: RollResponse) => void; fail: (reason: Error) => void }> = []
    const roll = vi.fn(() => new Promise<RollResponse>((ok, fail) => { answers.push({ ok, fail }) }))
    const { result } = renderActions(roll, enterRatingView)
    act(() => { result.current.actions.handleRoll() })
    const firstLaunch = result.current.actions.launch
    act(() => { result.current.actions.retryLateRoll() })
    expect(roll).toHaveBeenCalledTimes(2)
    expect(result.current.actions.launch).not.toBe(firstLaunch)

    // The replaced request may still fail or answer; neither touches the new throw.
    answers[0].fail(new Error('network down'))
    await flushMicrotasks()
    expect(result.current.state.isRolling).toBe(true)
    expect(result.current.state.errorMessage).toBeFalsy()
    answers[1].ok(rollResponse(3, 2))
    await flushMicrotasks()
    expect(result.current.actions.spin).toMatchObject({ face: 4, issueId: 103 })
    // Once the face is known there is nothing left to retry.
    act(() => { result.current.actions.retryLateRoll() })
    expect(roll).toHaveBeenCalledTimes(2)
  })
})
