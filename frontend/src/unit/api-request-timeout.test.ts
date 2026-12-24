import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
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
  it('matches the Rust default request deadline', () => {
    const config = readFileSync(
      resolve(__dirname, '../../../native/roll-service/src/config.rs'),
      'utf8',
    )
    const match = /DEFAULT_REQUEST_TIMEOUT_MS: u64 = ([\d_]+);/.exec(config)
    expect(match).not.toBeNull()
    expect(Number(match?.[1].replaceAll('_', ''))).toBe(SERVER_REQUEST_DEADLINE_MS)
  })

  it('waits longer than the server deadline', () => {
    expect(SERVER_ANSWER_MARGIN_MS).toBeGreaterThanOrEqual(1_000)
    expect(API_REQUEST_TIMEOUT_MS).toBe(SERVER_REQUEST_DEADLINE_MS + SERVER_ANSWER_MARGIN_MS)
  })

  it('is the shared client default', () => {
    expect(api.defaults.timeout).toBe(API_REQUEST_TIMEOUT_MS)
  })
})
