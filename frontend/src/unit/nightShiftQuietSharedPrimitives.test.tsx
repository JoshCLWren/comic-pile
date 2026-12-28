/**
 * Night Shift A2 shared primitive contracts (#6043).
 *
 * Shared dialogs, the modal close control, History's secondary action and the
 * router links use the canonical quiet/focus roles instead of local filled or
 * outline-free dialects. Destructive confirmations keep danger semantics.
 */
import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { HistorySecondaryButton } from '../pages/HistoryFilters'


// SAFETY: the dialog fixtures only read these five ThreadListItem fields, so the literal satisfies the full type.


describe('quiet secondary controls outside dialogs (#6043)', () => {
  it('builds History recovery/reset actions on the shared quiet role', () => {
    render(
      <HistorySecondaryButton onClick={vi.fn()} disabled>
        Clear filters
      </HistorySecondaryButton>,
    )

    const button = screen.getByRole('button', { name: 'Clear filters' })
    expect(button.className).toContain('action-quiet')
    expect(button).toBeDisabled()
  })

})
