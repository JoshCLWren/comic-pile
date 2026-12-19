/**
 * Issue #6035: detail navigation must return to the directory with the
 * URL-backed comparison selection intact. Keys are re-validated at each hop so
 * a malformed URL cannot be echoed back into navigation.
 */
import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import CreatorsPage from '../pages/CreatorsPage'
import CreatorDetailPage from '../pages/CreatorDetailPage'
import api from '../services/api'
import type { CreatorListItem, CreatorListResponse } from '../services/api-creators'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import { creatorDetailResponse } from './creatorRollAnalyticsFixtures'

const COVERAGE = {
  rated_issues_total: 2,
  rated_issues_with_creator_metadata: 2,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function makeItem(overrides: Partial<CreatorListItem> & { canonical_creator_key: string }): CreatorListItem {
  return {
    display_name: 'A Creator',
    normalized_roles: ['writer'],
    average_rating: 4.5,
    ratings_count: 2,
    ...overrides,
  }
}

const BRIAN = makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' })
const STEVE = makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' })

function renderDirectory(search = '') {
  return render(
    <MemoryRouter initialEntries={[`/creators${search}`]}>
      <Routes>
        <Route path="/creators" element={<CreatorsPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

function renderDetail(search = '') {
  return render(
    <MemoryRouter initialEntries={[`/creators/creator%3A7${search}`]}>
      <Routes>
        <Route path="/creators/:creatorKey" element={<CreatorDetailPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

beforeEach(() => {
  const items = [BRIAN, STEVE]
  ledger = installNetworkLedger(api, { handlers: {
    'GET /api/v2/creators': () => ({ data: {
      items, total: items.length, limit: 20, offset: 0, coverage: COVERAGE,
    } satisfies CreatorListResponse }),
    'GET /api/v2/creators/creator%3A7': () => ({ data: creatorDetailResponse({
      creatorKey: BRIAN.canonical_creator_key, displayName: BRIAN.display_name, ratingsCount: 2,
    }) }),
  } })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
  expect(ledger.unhandled()).toEqual([])
})

describe('Night Shift creator detail return navigation (#6035)', () => {
  it('carries the URL-backed selection into each directory detail link', async () => {
    renderDirectory('?keys=creator:7,creator:12')

    expect(await screen.findByRole('link', { name: /Brian K\. Vaughan/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A7?keys=creator%3A7%2Ccreator%3A12',
    )
    expect(await screen.findByRole('link', { name: /Steve McNiven/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A12?keys=creator%3A7%2Ccreator%3A12',
    )
  })

  it('omits return keys from detail links when nothing is selected', async () => {
    renderDirectory()

    expect(await screen.findByRole('link', { name: /Brian K\. Vaughan/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A7',
    )
  })

  it('canonicalizes malformed and duplicate keys before they reach a detail link', async () => {
    renderDirectory('?keys=creator:7,creator:7,bogus,creator:12')

    expect(await screen.findByRole('link', { name: /Brian K\. Vaughan/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A7?keys=creator%3A7%2Ccreator%3A12',
    )
  })

  it('returns to the directory with the selection intact', async () => {
    renderDetail('?keys=creator:7,creator:12')

    await screen.findByRole('heading', { name: BRIAN.display_name })
    expect(screen.getByRole('link', { name: 'Creators' })).toHaveAttribute(
      'href',
      '/creators?keys=creator%3A7%2Ccreator%3A12',
    )
  })

  it('drops malformed detail return keys instead of trusting the URL', async () => {
    renderDetail('?keys=creator:7,bogus,creator:7,creator:12')

    await screen.findByRole('heading', { name: BRIAN.display_name })
    expect(screen.getByRole('link', { name: 'Creators' })).toHaveAttribute(
      'href',
      '/creators?keys=creator%3A7%2Ccreator%3A12',
    )
  })
})
