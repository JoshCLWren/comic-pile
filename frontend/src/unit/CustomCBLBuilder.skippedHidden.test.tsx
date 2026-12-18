import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AxiosHeaders, type AxiosAdapter } from 'axios'
import api from '../services/api'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { visiblePageForIndex, visiblePageForSavedPosition } from '../components/customCBLBuilderHelpers'
import type { CustomCBLEntry } from '../services/api-custom-cbl'
import { issueCardsApi } from '../services/issueCardsApi'
import { groupEntriesBySeries } from '../utils/seriesSkipGroups'
import { existingList } from './fixtures/customCblFixture'

// Serve the real API clients at the axios transport instead of mocking modules.
const originalAdapter = api.defaults.adapter
const served = new Map<string, unknown>()
const writes: Array<{ key: string; body: unknown }> = []
const transport: AxiosAdapter = async (config) => {
  const key = `${(config.method ?? 'get').toUpperCase()} ${config.baseURL ?? ''}${config.url ?? ''}`
  if (key.startsWith('PUT ') || key.startsWith('POST ')) {
    // axios has already serialized the JSON body by the time it reaches the adapter.
    writes.push({ key, body: JSON.parse(String(config.data)) })
  }
  const found = served.has(key)
  return {
    data: found ? served.get(key) : { detail: 'Not Found' },
    status: found ? 200 : 404,
    statusText: found ? 'OK' : 'Not Found',
    headers: new AxiosHeaders(),
    config,
  }
}
const listUpdates = () => writes.filter((write) => write.key === 'PUT /api/v2/reading-lists/9')

const PANTHER = 3186
const PANTHER_POSITIONS = new Set(Array.from({ length: 23 }, (_, k) => 4 + k * 5))

/**
 * Synthetic 130-entry Ultimate-style list: 23 Ultimate Black Panther entries
 * spread through it, all skipped (the first 12 read, 11 unread), between
 * unrelated series.
 *
 * Panther #24 (`OUTSIDE_PANTHER_24_ISSUE_ID`) is unread and exists only
 * outside this list. It is served by the issue-candidates search below and
 * asserted in its own test to appear nowhere in this list's sequence,
 * in-list search, counts or saved membership — only as an Add candidate.
 */
const OUTSIDE_PANTHER_24_ISSUE_ID = 50_024
const outsidePanther24 = {
  issue_id: OUTSIDE_PANTHER_24_ISSUE_ID,
  thread_id: PANTHER,
  series_name: 'Ultimate Black Panther',
  issue_number: '24',
  status: 'unread',
}
function ultimateEntries(): CustomCBLEntry[] {
  let panther = 0
  let other = 0
  return Array.from({ length: 130 }, (_, index) => {
    if (PANTHER_POSITIONS.has(index)) {
      panther += 1
      return {
        ...existingList.entries[0]!, gate: 'none', id: 1000 + index, position: index, issue_id: 50_000 + panther,
        thread_id: PANTHER, series_name: 'Ultimate Black Panther', issue_number: String(panther),
        status: panther <= 12 ? 'read' : 'unread', skipped: true,
        checkpoint_target_issue_ids: [] as number[],
      }
    }
    other += 1
    const thread = 4000 + (other % 4)
    return {
      ...existingList.entries[0]!, gate: 'none', id: 1000 + index, position: index, issue_id: 60_000 + other,
      thread_id: thread, series_name: `Ultimate Series ${thread}`, issue_number: String(other),
      status: other <= 20 ? 'read' : 'unread', skipped: false,
    }
  })
}

const ultimateList = { ...existingList, name: 'Ultimate Universe', issue_count: 130, entries: ultimateEntries() }

function renderBuilder() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false }, mutations: { retry: false } } })
  render(<QueryClientProvider client={client}><MemoryRouter><CustomCBLBuilder /></MemoryRouter></QueryClientProvider>)
}

async function openUltimate() {
  renderBuilder()
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
  fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
  await screen.findByText('Ordered issues (107 of 130)')
}

function visibleTitles(): string[] {
  const list = screen.getByRole('list', { name: 'Custom CBL ordered issues' })
  return within(list).getAllByTestId('reading-list-entry-title').map((node) => node.textContent ?? '')
}

describe('#6735 skipped series are hidden from the saved-list editor', () => {
  beforeEach(() => {
    vi.restoreAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    served.clear()
    writes.length = 0
    served.set('GET /api/v2/reading-lists', [{ id: 9, name: 'Ultimate Universe', description: null, mode: 'loose', issue_count: 130, updated_at: existingList.updated_at }])
    served.set('GET /api/v2/reading-lists/9', ultimateList)
    served.set('PUT /api/v2/reading-lists/9', ultimateList)
    served.set('GET /api/v2/reading-lists/issue-candidates', [outsidePanther24])
    api.defaults.adapter = transport
  })
  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('omits every skipped entry from every page and counts only the remaining comics', async () => {
    await openUltimate()
    expect(screen.getByText(/107 issues shown · Page 1 of 4 · 23 skipped hidden/)).toBeInTheDocument()
    const seen: string[] = []
    for (let page = 0; page < 4; page += 1) {
      seen.push(...visibleTitles())
      if (page < 3) fireEvent.click(screen.getAllByRole('button', { name: 'Next 30' })[0]!)
    }
    expect(seen).toHaveLength(107)
    expect(seen.some((title) => title.includes('Ultimate Black Panther'))).toBe(false)
    expect(screen.queryByRole('button', { name: /^Remove Ultimate Black Panther/ })).not.toBeInTheDocument()
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()
    expect(screen.getByText(/All 23 issues skipped in this list/)).toBeInTheDocument()

    // Search never surfaces a skipped entry.
    fireEvent.change(screen.getByLabelText('Find an issue in this reading list'), { target: { value: 'Black Panther' } })
    expect(screen.getByText(/No active issues match this search/)).toBeInTheDocument()
  })

  it('keeps an unread issue outside the list out of the sequence, search, counts and saved membership', async () => {
    await openUltimate()

    // Membership is exactly the 130 saved entries: the outside unread issue
    // appears on no page of the visible sequence.
    const seen: string[] = []
    for (let page = 0; page < 4; page += 1) {
      seen.push(...visibleTitles())
      if (page < 3) fireEvent.click(screen.getAllByRole('button', { name: 'Next 30' })[0]!)
    }
    expect(seen).toHaveLength(107)
    expect(seen.some((title) => title.includes('Ultimate Black Panther'))).toBe(false)

    // The in-list finder matches neither the skipped series nor the exact
    // outside issue.
    const finder = screen.getByLabelText('Find an issue in this reading list')
    fireEvent.change(finder, { target: { value: 'Black Panther #24' } })
    expect(screen.getByText(/No active issues match this search/)).toBeInTheDocument()
    fireEvent.change(finder, { target: { value: '' } })

    // The outside issue really exists in the search universe: it is served
    // as an Add candidate, and only there. It is not in the ordered list.
    const addSearch = screen.getByLabelText('Search issues for custom CBL')
    fireEvent.change(addSearch, { target: { value: 'Ultimate Black Panther' } })
    fireEvent.submit(addSearch.closest('form')!)
    expect(await screen.findByRole('button', { name: 'Ultimate Black Panther #24 Series ID 3186 Add' })).toBeInTheDocument()
    expect(screen.getByText('Ordered issues (107 of 130)')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /^Remove Ultimate Black Panther #24/ })).not.toBeInTheDocument()

    // Skipped counts describe members only: 23 entries, 11 unread. Counting
    // the outside unread #24 would report 12 unread.
    fireEvent.click(screen.getByRole('button', { name: /Manage skipped issues \(23\)/ }))
    expect(screen.getByText(/1 series · 12 read, 11 unread/)).toBeInTheDocument()

    // Saving after an exact-entry restore persists exactly the stored 130
    // members; the outside issue gains no membership or skip intent.
    fireEvent.click(screen.getByRole('button', { name: 'Restore Ultimate Black Panther #13' }))
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    await waitFor(() => expect(listUpdates()).toHaveLength(1))
    // SAFETY: the save above sends the CustomCBLBuilder write payload as the PUT body.
    const payload = listUpdates()[0]!.body as { issue_ids: number[]; entry_intents: Record<number, { skipped: boolean }> }
    expect(payload.issue_ids).toEqual(ultimateList.entries.map((entry) => entry.issue_id))
    expect(payload.issue_ids).not.toContain(OUTSIDE_PANTHER_24_ISSUE_ID)
    expect(payload.entry_intents[OUTSIDE_PANTHER_24_ISSUE_ID]).toBeUndefined()
  })

  it('summarizes skipped series on request and restores one exact entry or the whole series', async () => {
    await openUltimate()
    expect(screen.queryByTestId('skipped-series-group')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /Manage skipped issues \(23\)/ }))
    expect(screen.getByText(/1 series · 12 read, 11 unread/)).toBeInTheDocument()
    expect(screen.getByText(/Position 5 · Ultimate Black Panther #1 · Read/)).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Restore Ultimate Black Panther #13' }))
    expect(screen.getByText('Ordered issues (108 of 130)')).toBeInTheDocument()
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toHaveProperty('indeterminate', true)

    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    await waitFor(() => expect(listUpdates()).toHaveLength(1))
    // SAFETY: the save above sends the CustomCBLBuilder write payload as the PUT body.
    const payload = listUpdates()[0]!.body as { issue_ids: number[]; entry_intents: Record<number, { skipped: boolean }> }
    // Membership and saved order are exactly the stored list.
    expect(payload.issue_ids).toEqual(ultimateList.entries.map((entry) => entry.issue_id))
    expect(payload.entry_intents[50_013]!.skipped).toBe(false)
    expect(payload.entry_intents[50_012]!.skipped).toBe(true)

    fireEvent.click(screen.getByRole('button', { name: 'Restore series' }))
    expect(screen.getByText('Ordered issues (130 of 130)')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Manage skipped issues/ })).not.toBeInTheDocument()
  })
})

describe('#6735 visible paging and series grouping helpers', () => {
  const entries = ultimateEntries()

  it('pages by the visible sequence while saved positions stay stable', () => {
    expect(visiblePageForIndex(entries, 0, 30)).toBe(0)
    // Saved index 40 has 8 skipped entries before it, so it is visible entry 32.
    expect(visiblePageForIndex(entries, 40, 30)).toBe(1)
    expect(visiblePageForIndex(entries, -1, 30)).toBe(0)
    // A skipped saved position lands on the next visible entry.
    expect(visiblePageForSavedPosition(entries, 5, 30)).toBe(0)
    expect(visiblePageForSavedPosition(entries, 130, 30)).toBe(3)
    const allSkipped = entries.map((entry) => ({ ...entry, skipped: true }))
    expect(visiblePageForSavedPosition(allSkipped, 10, 30)).toBe(0)
  })

  it('reports read and unread skipped counts per series', () => {
    const panther = groupEntriesBySeries(entries).find((group) => group.threadId === PANTHER)!
    expect(panther).toMatchObject({ entryCount: 23, skippedCount: 23, readSkippedCount: 12, unreadSkippedCount: 11, fullySkipped: true })
  })
})
