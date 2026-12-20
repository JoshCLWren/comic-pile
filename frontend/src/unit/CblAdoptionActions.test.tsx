import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import { CblAdoptionActions } from '../components/CblAdoptionActions'
import type { CBLSourceReadingListRelationship } from '../services/api-cbl-sources'

function relationship(
  overrides: Partial<CBLSourceReadingListRelationship> = {},
): CBLSourceReadingListRelationship {
  return {
    definition_id: 700,
    reading_list_id: 4815,
    reading_list_name: 'Saga Deluxe',
    relationship: 'exact',
    occurrence_status: 'exact',
    list_occurrence_count: 234,
    source_occurrence_count: 234,
    ordered_common_occurrence_count: 234,
    list_only_occurrence_count: 0,
    source_only_occurrence_count: 0,
    repeated_list_occurrence_count: 0,
    repeated_source_occurrence_count: 0,
    list_unresolved_occurrence_count: 0,
    source_unresolved_occurrence_count: 0,
    explicitly_linked: false,
    source_link_status: 'unlinked',
    ...overrides,
  }
}

function renderActions(
  overrides: Partial<Parameters<typeof CblAdoptionActions>[0]> = {},
) {
  return render(
    <MemoryRouter>
      <CblAdoptionActions
        exactRelationship={null}
        ownedListId={null}
        isCommitting={false}
        commitBlocked={false}
        commitBlockedReason={null}
        pendingOverlapCount={0}
        pendingOverlapNames=""
        commitError={null}
        onOpenConfirm={vi.fn()}
        customizing={false}
        onToggleCustomizing={vi.fn()}
        previewAvailable
        {...overrides}
      />
    </MemoryRouter>,
  )
}

describe('CblAdoptionActions copy and pending state (#7112)', () => {
  it('uses plain Add copy and exposes aria-busy while saving', async () => {
    const user = userEvent.setup()
    const onOpenConfirm = vi.fn()
    const { rerender } = renderActions({ onOpenConfirm })

    const add = screen.getByRole('button', { name: 'Add to my reading lists' })
    expect(add).toHaveAttribute('aria-busy', 'false')
    await user.click(add)
    expect(onOpenConfirm).toHaveBeenCalledTimes(1)

    rerender(
      <MemoryRouter>
        <CblAdoptionActions
          exactRelationship={null}
          ownedListId={null}
          isCommitting
          commitBlocked={false}
          commitBlockedReason={null}
          pendingOverlapCount={0}
          pendingOverlapNames=""
          commitError={null}
          onOpenConfirm={onOpenConfirm}
          customizing={false}
          onToggleCustomizing={vi.fn()}
          previewAvailable
        />
      </MemoryRouter>,
    )
    expect(screen.getByRole('button', { name: 'Saving Reading List…' })).toHaveAttribute(
      'aria-busy',
      'true',
    )
  })

  it('hides numeric Reading List IDs while preserving the exact-match href', () => {
    const { container } = renderActions({ exactRelationship: relationship() })

    const open = screen.getByRole('link', { name: 'Open existing Reading List' })
    expect(open).toHaveAttribute('href', '/reading-lists/4815')
    expect(screen.getByText(/Exact match for “Saga Deluxe”/)).toBeInTheDocument()
    expect(container).not.toHaveTextContent('#4815')
    expect(container).not.toHaveTextContent('Reading List #4815')
    expect(screen.queryByRole('button', { name: 'Add to my reading lists' })).not.toBeInTheDocument()
  })

  it('uses a plain exact-match fallback without exposing the numeric ID', () => {
    const { container } = renderActions({
      exactRelationship: relationship({ reading_list_name: '' }),
    })

    expect(screen.getByText(/Exact match for your existing Reading List/)).toBeInTheDocument()
    expect(container).not.toHaveTextContent('4815')
  })
})
