import { describe, expect, it } from 'vitest'
import api from '../services/api'
import {
  API_REQUEST_TIMEOUT_MS,
  SERVER_ANSWER_MARGIN_MS,
  SERVER_REQUEST_DEADLINE_MS,
} from '../services/apiRequestTimeout'

// The browser must outlast the Rust request deadline, or a slow request ends
// as a bare client timeout instead of the server's structured 503 (#7944).
describe('API request timeout', () => {

  it('waits longer than the server deadline', () => {
    expect(SERVER_ANSWER_MARGIN_MS).toBeGreaterThanOrEqual(1_000)
    expect(API_REQUEST_TIMEOUT_MS).toBe(SERVER_REQUEST_DEADLINE_MS + SERVER_ANSWER_MARGIN_MS)
  })

  it('is the shared client default', () => {
    expect(api.defaults.timeout).toBe(API_REQUEST_TIMEOUT_MS)
  })
})
