import { afterEach, beforeEach, describe, expect, expectTypeOf, it } from 'vitest'

import type { components } from '../generated/openapi'
import api, { setAccessToken } from '../services/api'
import {
  QUIZ_QUESTIONS,
  dismissReadingModeSuggestion,
  getQuizQuestions,
  getReadingMode,
  setReadingModeFromQuiz,
  setReadingModeManual,
  suggestReadingMode,
} from '../services/readingMode'
import { typedOperation } from '../services/typedOperation'
import { installNetworkLedger, type HandlerMap, type NetworkLedger } from '../test/network-budget/requestLedger'

const mode = '/api/v2/reading-mode'
const original = api.defaults.adapter
let handlers: HandlerMap
let ledger: NetworkLedger

beforeEach(() => {
  setAccessToken('reader')
  document.cookie = 'csrf_token=proof; path=/'
  handlers = {}
  ledger = installNetworkLedger(api, { handlers })
})

afterEach(() => {
  api.defaults.adapter = original
  document.cookie = 'csrf_token=; Max-Age=0; path=/'
  setAccessToken(null)
  expect(ledger.unhandled()).toEqual([])
})

const state = (overrides: Partial<components['schemas']['ReadingModeResponse']> = {}) => ({
  bandwidth: null, intent: null, source: null, suggested: false, ...overrides,
})

describe('readingMode service', () => {
  it('returns the static quiz questions', () => {
    expect(getQuizQuestions()).toEqual(QUIZ_QUESTIONS)
    expect(getQuizQuestions()).toHaveLength(2)
  })

  it('types every call from the handler-coupled operations (#6764)', () => {
    // These calls are compiled by the test typecheck, never sent.
    const compileOnly = () => {
      type Mode = components['schemas']['ReadingModeResponse']
      expectTypeOf(getReadingMode()).toEqualTypeOf<Promise<Mode>>()
      expectTypeOf(suggestReadingMode()).toEqualTypeOf<Promise<Mode>>()
      // @ts-expect-error a set request must name its source
      typedOperation(api, 'put', mode, { body: { bandwidth: 'light', intent: 'explore' } })
      // @ts-expect-error quiz answers map question ids to answer ids
      typedOperation(api, 'put', mode, { body: { answers: { pick: 3 }, source: 'quiz' } })
      // @ts-expect-error suggestions are created with POST
      typedOperation(api, 'put', '/api/v2/reading-mode/suggestions', {})
    }
    expectTypeOf(compileOnly).returns.toBeVoid()
  })

  it('reads the reading mode with the authenticated client', async () => {
    handlers[`GET ${mode}`] = () => ({ data: state({ suggested: true }) })
    await expect(getReadingMode()).resolves.toEqual(state({ suggested: true }))
    expect(ledger.requests()).toMatchObject([{ method: 'GET', path: mode, authenticated: true }])
  })

  it('sets the mode from quiz answers and from a manual pair', async () => {
    handlers[`PUT ${mode}`] = () => ({ data: state({ bandwidth: 'light', intent: 'explore', source: 'manual' }) })
    const answers = { brainpower: 'easy', pick: 'momentum' }
    await setReadingModeFromQuiz(answers)
    await expect(setReadingModeManual('light', 'explore')).resolves.toEqual(
      state({ bandwidth: 'light', intent: 'explore', source: 'manual' }),
    )
    expect(ledger.requests()).toMatchObject([
      { method: 'PUT', path: mode, authenticated: true, body: JSON.stringify({ answers, source: 'quiz' }) },
      {
        method: 'PUT', path: mode, authenticated: true,
        body: JSON.stringify({ bandwidth: 'light', intent: 'explore', source: 'manual' }),
      },
    ])
  })

  it('dismisses and requests suggestions with bodiless POSTs', async () => {
    handlers[`POST ${mode}/suggestion-dismissals`] = () => ({ data: state() })
    handlers[`POST ${mode}/suggestions`] = () => ({ data: state({ suggested: true }) })
    await expect(dismissReadingModeSuggestion()).resolves.toEqual(state())
    await expect(suggestReadingMode()).resolves.toEqual(state({ suggested: true }))
    expect(ledger.summary()).toEqual({
      [`POST ${mode}/suggestion-dismissals`]: 1,
      [`POST ${mode}/suggestions`]: 1,
    })
  })
})
