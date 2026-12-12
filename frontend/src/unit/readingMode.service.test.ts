import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import {
  QUIZ_QUESTIONS,
  dismissReadingModeSuggestion,
  getQuizQuestions,
  getReadingMode,
  setReadingModeFromQuiz,
  setReadingModeManual,
  suggestReadingMode,
} from '../services/readingMode'
import type { ReadingModeState } from '../types'

const READING_MODE = '/api/v2/reading-mode'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let state: ReadingModeState
let bodies: string[]

/** A full reading-mode state with nothing chosen, overridden where a test cares. */
const mode = (overrides: Partial<ReadingModeState>): ReadingModeState => ({
  bandwidth: null,
  intent: null,
  source: null,
  suggested: false,
  ...overrides,
})

/** JSON bodies the service sent, in order. */
const sentBodies = () => bodies.map(body => JSON.parse(body))

/** Requests the service sent, as `METHOD path`, ignoring the client's CSRF prefetch. */
const sent = () =>
  ledger.requests().map(request => `${request.method} ${request.path}`).filter(key => key !== 'GET /api/v2/auth/csrf')

beforeEach(() => {
  state = mode({})
  bodies = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [`GET ${READING_MODE}`]: () => ({ data: state }),
      [`PUT ${READING_MODE}`]: () => ({ data: state }),
      [`POST ${READING_MODE}/suggestion-dismissals`]: () => ({ data: state }),
      [`POST ${READING_MODE}/suggestions`]: () => ({ data: state }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.data) bodies.push(String(config.data))
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('readingMode service', () => {
  it('returns the static quiz questions', () => {
    expect(getQuizQuestions()).toEqual(QUIZ_QUESTIONS)
    expect(getQuizQuestions()).toHaveLength(2)
  })

  it('gets reading mode state from the v2 endpoint', async () => {
    state = mode({ suggested: false, source: null })

    await expect(getReadingMode()).resolves.toEqual(state)
    expect(sent()).toEqual([`GET ${READING_MODE}`])
  })

  it('sets reading mode from quiz answers on the v2 endpoint', async () => {
    state = mode({ suggested: false, source: 'quiz' })
    const answers = { brainpower: 'easy', pick: 'momentum' }

    await expect(setReadingModeFromQuiz(answers)).resolves.toEqual(state)
    expect(sent()).toEqual([`PUT ${READING_MODE}`])
    expect(sentBodies()).toEqual([{ answers, source: 'quiz' }])
  })

  it('sets reading mode manually on the v2 endpoint', async () => {
    state = mode({ suggested: false, source: 'manual' })

    await expect(setReadingModeManual('light', 'explore')).resolves.toEqual(state)
    expect(sent()).toEqual([`PUT ${READING_MODE}`])
    expect(sentBodies()).toEqual([{ bandwidth: 'light', intent: 'explore', source: 'manual' }])
  })

  it('dismisses a reading mode suggestion on the v2 endpoint', async () => {
    state = mode({ suggested: false, source: null })

    await expect(dismissReadingModeSuggestion()).resolves.toEqual(state)
    expect(sent()).toEqual([`POST ${READING_MODE}/suggestion-dismissals`])
  })

  it('requests a reading mode suggestion on the v2 endpoint', async () => {
    state = mode({ suggested: true, source: null })

    await expect(suggestReadingMode()).resolves.toEqual(state)
    expect(sent()).toEqual([`POST ${READING_MODE}/suggestions`])
  })
})
