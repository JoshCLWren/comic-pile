import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { CBLSourceReadingListRelationship } from '../services/api-cbl-sources'
import { issueCardsApi } from '../services/issueCardsApi'
import { saveOwnedCblList } from '../utils/cblAdoptionOwnership'
import {
  mockCommitSource,
  mockGetOwnedList,
  mockReadingListRelationships,
  renderPage,
  searchFor,
  selectSource,
} from './CblBrowserPage.fixture'

vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

function relationship(
  overrides: Partial<CBLSourceReadingListRelationship>,
): CBLSourceReadingListRelationship {
  return {
    definition_id: 700,
    reading_list_id: 100,
    reading_list_name: 'Ultimate Universe',
    relationship: 'exact',
    occurrence_status: 'exact',
    list_occurrence_count: 130,
    source_occurrence_count: 130,
    ordered_common_occurrence_count: 130,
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

function respondWith(relationships: CBLSourceReadingListRelationship[]) {
  mockReadingListRelationships.mockResolvedValue({
    source_id: 7,
    source_revision_sha: 'abcdef1234567890',
    source_occurrence_count: 130,
    relationships,
  })
}

describe('CblBrowserPage existing Reading List relationships (#6947)', () => {
  it('opens an exact followed match by stable participation ID instead of adding a duplicate', async () => {
    const user = userEvent.setup()
    respondWith([relationship({})])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    const open = await screen.findByRole('link', { name: 'Open existing Reading List' })
    expect(open).toHaveAttribute('href', '/reading-lists/100')
    expect(screen.queryByRole('button', { name: 'Add this reading order' })).not.toBeInTheDocument()
    expect(mockCommitSource).not.toHaveBeenCalled()

    await user.click(open)
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/100')
    expect(mockCommitSource).not.toHaveBeenCalled()
  })

  it('keeps the Update review for an explicitly linked source even when the match is exact', async () => {
    const user = userEvent.setup()
    saveOwnedCblList({
      sourceId: 7,
      listId: 900,
      listVersion: 3,
      contentHash: 'hash-1',
      revisionSha: 'abcdef1234567890',
    })
    mockGetOwnedList.mockResolvedValue({
      id: 900,
      name: 'My Ultimate List',
      issue_count: 1,
      list_version: 3,
      source_content_hash: 'hash-1',
      source_revision_sha: 'abcdef1234567890',
      selections: { entry_decisions: {}, series_decisions: {}, series_overrides: {} },
      overlap_decisions: [],
    })
    respondWith([relationship({ reading_list_id: 100 })])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    expect(await screen.findByTestId('cbl-owned-list')).toHaveTextContent(
      'Previously added. Linked to Reading List #900',
    )
    expect(screen.getByRole('button', { name: 'Update this Reading List' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
  })

  it('never claims exact from an ambiguous or unmapped comparison', async () => {
    const user = userEvent.setup()
    respondWith([
      relationship({
        relationship: 'incomplete',
        occurrence_status: 'incomplete',
        ordered_common_occurrence_count: 2,
        list_unresolved_occurrence_count: 1,
      }),
    ])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    expect(await screen.findByTestId('cbl-adoption-relationships')).toHaveTextContent(
      'Incomplete comparison',
    )
    expect(screen.getByText(/This comparison is not an exact match/)).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeInTheDocument()
  })

  it('shows partial adaptation counts and links the explicit target for review', async () => {
    const user = userEvent.setup()
    respondWith([
      relationship({
        reading_list_id: 101,
        reading_list_name: 'Absolute Universe',
        relationship: 'adaptation',
        occurrence_status: 'partial',
        list_occurrence_count: 105,
        source_occurrence_count: 100,
        ordered_common_occurrence_count: 76,
        list_only_occurrence_count: 29,
        source_only_occurrence_count: 24,
        explicitly_linked: true,
        source_link_status: 'linked_current_revision',
      }),
    ])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    const notice = await screen.findByTestId('cbl-adoption-relationships')
    expect(notice).toHaveTextContent('Adaptation · partial overlap')
    expect(notice).toHaveTextContent('76 shared in order')
    expect(notice).toHaveTextContent('29 list-only')
    expect(notice).toHaveTextContent('24 source-only')
    expect(notice).toHaveTextContent('Nothing is linked or replaced automatically')
    expect(
      screen.getByRole('link', { name: 'Review Reading List #101' }),
    ).toHaveAttribute('href', '/reading-lists/101')
    // A partial adaptation is not an exact match: the explicit Add stays.
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeInTheDocument()
    expect(mockCommitSource).not.toHaveBeenCalled()
  })

  it('distinguishes a reordered adaptation from a partial one', async () => {
    const user = userEvent.setup()
    respondWith([
      relationship({
        reading_list_id: 102,
        reading_list_name: 'Same Issues New Order',
        relationship: 'adaptation',
        occurrence_status: 'reordered',
        list_occurrence_count: 76,
        source_occurrence_count: 76,
        ordered_common_occurrence_count: 70,
        list_only_occurrence_count: 6,
        source_only_occurrence_count: 6,
      }),
    ])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    const notice = await screen.findByTestId('cbl-adoption-relationships')
    expect(notice).toHaveTextContent('Adaptation · same issues, different order')
    expect(notice).toHaveTextContent('70 shared, order differs')
    expect(notice).toHaveTextContent('6 list-only')
    expect(notice).toHaveTextContent('6 source-only')
  })

  it('never claims exact when only the classification field says exact', async () => {
    const user = userEvent.setup()
    respondWith([
      relationship({
        relationship: 'exact',
        occurrence_status: 'reordered',
        ordered_common_occurrence_count: 129,
        list_only_occurrence_count: 1,
        source_only_occurrence_count: 1,
      }),
    ])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => expect(mockReadingListRelationships).toHaveBeenCalledWith(7))
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeInTheDocument()
  })

  it('keeps the normal explicit Add when the relationship check fails', async () => {
    const user = userEvent.setup()
    mockReadingListRelationships.mockRejectedValueOnce(new Error('temporarily unavailable'))
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => expect(mockReadingListRelationships).toHaveBeenCalledWith(7))
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('cbl-adoption-relationships')).not.toBeInTheDocument()
  })

  it('keeps the normal explicit Add for an unrelated new source', async () => {
    const user = userEvent.setup()
    respondWith([])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => expect(mockReadingListRelationships).toHaveBeenCalledWith(7))
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('cbl-adoption-relationships')).not.toBeInTheDocument()
    expect(mockCommitSource).not.toHaveBeenCalled()
  })
})
