import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { customCBLApi } from '../services/api-custom-cbl'
import type { CBLSourceReadingListRelationship } from '../services/api-cbl-sources'
import { readingGraphPreview, withSavedChoice } from './readingGraphFixture'
import { saveOwnedCblList } from '../utils/cblAdoptionOwnership'
import {
  commitCalls,
  ownedList,
  queueRelationshipsResponder,
  relationshipsRequestIds,
  renderPage,
  searchFor,
  selectSource,
  serveGraphResponder,
  serveOwnedList,
  serveRelationships,
} from './CblBrowserPage.fixture'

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
  serveRelationships({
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
    expect(screen.queryByRole('button', { name: 'Add to my reading lists' })).not.toBeInTheDocument()
    expect(commitCalls()).toHaveLength(0)

    await user.click(open)
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/100')
    expect(commitCalls()).toHaveLength(0)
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
    serveOwnedList(ownedList())
    const templateLookup = vi.spyOn(customCBLApi, 'sharedDefinitionForList')
    respondWith([relationship({ reading_list_id: 100 })])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    expect(await screen.findByTestId('cbl-owned-list')).toHaveTextContent(
      'Previously added. Linked to your Reading List “My Ultimate List”.',
    )
    expect(screen.getByTestId('cbl-owned-list')).not.toHaveTextContent('#900')
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Update this Reading List' })).toBeEnabled()
    })
    expect(templateLookup).not.toHaveBeenCalled()
    templateLookup.mockRestore()
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
  })

  it('explains the difference between preview and Roll before a new adoption', async () => {
    const user = userEvent.setup()
    serveGraphResponder(() => ({ data: withSavedChoice('continue_series') }))
    renderPage()
    await searchFor(user)
    await selectSource(user)
    expect(await screen.findByText(/Overlap answers only change this preview/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Add to my reading lists' }))
    const dialog = await screen.findByRole('dialog')
    expect(dialog).toHaveAccessibleName('Add to my reading lists?')
    expect(dialog).toHaveTextContent('To change Roll, set your overlap choices on the saved Reading List.')
    expect(commitCalls()).toHaveLength(0)
  })

  it.each([
    ['overlap', 'Review overlapping series on your saved Reading List before updating this source.'],
    ['unavailable', 'Retry the reading graph before updating your saved Reading List.'],
  ])('does not offer an unverified linked update: %s', async (reason, message) => {
    const user = userEvent.setup()
    saveOwnedCblList({
      sourceId: 7, listId: 900, listVersion: 3, contentHash: 'hash-1', revisionSha: 'abcdef1234567890',
    })
    serveOwnedList(ownedList())
    serveGraphResponder(() => reason === 'overlap'
      ? { data: readingGraphPreview() }
      : { status: 503, data: { detail: 'Unavailable' } })
    renderPage()
    await searchFor(user)
    await selectSource(user)
    expect(await screen.findByText(message)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Update this Reading List' })).toBeDisabled()
    expect(commitCalls()).toHaveLength(0)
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
    expect(screen.getByRole('button', { name: 'Add to my reading lists' })).toBeInTheDocument()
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
    expect(notice).not.toHaveTextContent('#101')
    expect(notice).not.toHaveTextContent('Reading List #')
    expect(
      screen.getByRole('link', { name: 'Review “Absolute Universe”' }),
    ).toHaveAttribute('href', '/reading-lists/101')
    // A partial adaptation is not an exact match: the explicit Add stays.
    expect(screen.getByRole('button', { name: 'Add to my reading lists' })).toBeInTheDocument()
    expect(commitCalls()).toHaveLength(0)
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

    await waitFor(() => expect(relationshipsRequestIds()).toContain(7))
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Add to my reading lists' })).toBeInTheDocument()
  })

  it('keeps the normal explicit Add when the relationship check fails', async () => {
    const user = userEvent.setup()
    queueRelationshipsResponder(() => ({
      status: 503,
      data: { detail: 'temporarily unavailable' },
    }))
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => expect(relationshipsRequestIds()).toContain(7))
    expect(screen.getByRole('button', { name: 'Add to my reading lists' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('cbl-adoption-relationships')).not.toBeInTheDocument()
  })

  it('keeps the normal explicit Add for an unrelated new source', async () => {
    const user = userEvent.setup()
    respondWith([])
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => expect(relationshipsRequestIds()).toContain(7))
    expect(screen.getByRole('button', { name: 'Add to my reading lists' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open existing Reading List' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('cbl-adoption-relationships')).not.toBeInTheDocument()
    expect(commitCalls()).toHaveLength(0)
  })
})
