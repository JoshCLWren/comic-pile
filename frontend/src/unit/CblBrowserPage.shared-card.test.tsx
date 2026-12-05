import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  entry,
  expandVolume,
  openChecklist,
  preview,
  renderPage,
  searchFor,
  selectSource,
} from './CblBrowserPage.fixture'

vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

describe('CblBrowserPage shared issue card coverage (#5905)', () => {
  it('mounts the shared card only for a canonical owned issue id', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(
      user,
      preview({
        entries: [
          entry({}),
          // A resolved id that is not a canonical owned issue id must not
          // fabricate a card for a row that has no owned issue behind it.
          entry({
            cbl_position: 2,
            cbl_entry_id: 102,
            issue_number: '2',
            resolved_issue_id: 0,
            canonical_issue_id: 0,
          }),
          entry({
            cbl_position: 3,
            cbl_entry_id: 103,
            issue_number: '3',
            adoption_class: 'missing_importable',
            adoption_decision: 'would_create_missing',
            adopted: true,
            resolved_issue_id: null,
            canonical_issue_id: null,
            resolution_status: 'no_owned_issue_for_comicvine_id',
          }),
        ],
      }),
    )

    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')

    expect(await screen.findByTestId('issue-card-trigger-11')).toBeInTheDocument()
    expect(screen.queryByTestId('issue-card-trigger-0')).not.toBeInTheDocument()
    expect(screen.getAllByTestId(/issue-card-trigger-/)).toHaveLength(1)
    // The source-only row keeps its own text identity instead of a card.
    expect(screen.getAllByText('Ultimate Spider-Man #3').length).toBeGreaterThan(0)
  })
})
