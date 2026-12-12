import { describe, expect, it } from 'vitest'
import { shouldReadRollGraphDiagnostics } from '../pages/RollPage/rollGraphDiagnostics'

describe('shouldReadRollGraphDiagnostics', () => {
  it('does not read the detailed graph before the compact status arrives', () => {
    expect(
      shouldReadRollGraphDiagnostics({ status: undefined, isError: false }),
    ).toBe(false)
  })

  it('does not read the detailed graph for a healthy pool', () => {
    expect(shouldReadRollGraphDiagnostics({ status: 'ok', isError: false })).toBe(
      false,
    )
  })

  it('reads the detailed graph for a cycle even when the die has candidates', () => {
    expect(
      shouldReadRollGraphDiagnostics({ status: 'cycle', isError: false }),
    ).toBe(true)
  })

  it('reads the detailed graph for an invalid reference', () => {
    expect(
      shouldReadRollGraphDiagnostics({ status: 'invalid', isError: false }),
    ).toBe(true)
  })

  it('reads when a settled response omitted the status', () => {
    expect(
      shouldReadRollGraphDiagnostics({
        status: undefined,
        isError: false,
        hasData: true,
      }),
    ).toBe(true)
  })

  it('never treats a failed or unrecognized status as healthy', () => {
    expect(
      shouldReadRollGraphDiagnostics({ status: undefined, isError: true }),
    ).toBe(true)
    expect(
      shouldReadRollGraphDiagnostics({ status: 'ok', isError: true }),
    ).toBe(true)
    expect(
      shouldReadRollGraphDiagnostics({
        // SAFETY: server/client drift can deliver a value outside the generated
        // union; the gate must fail closed instead of reading it as healthy.
        status: 'unexpected' as never,
        isError: false,
      }),
    ).toBe(true)
  })
})
