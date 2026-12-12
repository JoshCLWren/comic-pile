import { describe, expect, it } from 'vitest'
import { shouldReadRollGraphDiagnostics } from '../pages/RollPage/rollGraphDiagnostics'

describe('shouldReadRollGraphDiagnostics', () => {
  it('withholds the detailed read while status is pending', () => {
    expect(shouldReadRollGraphDiagnostics({ status: undefined, isError: false })).toBe(false)
  })

  it('withholds the detailed read for a healthy graph', () => {
    expect(shouldReadRollGraphDiagnostics({ status: 'ok', isError: false })).toBe(false)
  })

  it('reads when a cycle or invalid reference is reported', () => {
    expect(shouldReadRollGraphDiagnostics({ status: 'cycle', isError: false })).toBe(true)
    expect(shouldReadRollGraphDiagnostics({ status: 'invalid', isError: false })).toBe(true)
  })

  it('reads when a settled response omitted the status', () => {
    expect(
      shouldReadRollGraphDiagnostics({ status: undefined, isError: false, hasData: true }),
    ).toBe(true)
  })

  it('never treats a failed or unknown status as healthy', () => {
    expect(shouldReadRollGraphDiagnostics({ status: undefined, isError: true })).toBe(true)
    expect(shouldReadRollGraphDiagnostics({ status: 'ok', isError: true })).toBe(true)
    // A newer server status this client does not know yet fails closed.
    expect(
      shouldReadRollGraphDiagnostics({
        status: 'future_status' as never,
        isError: false,
      }),
    ).toBe(true)
  })
})
