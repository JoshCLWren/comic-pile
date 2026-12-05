import { render } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy, type ToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { creatorsApi } from '../services/creatorsApi'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'
import { queryClient } from '../query/queryClient'

/**
 * Shared harness for the Roll comic-identity creator analytics specs.
 *
 * `ComicIdentity.creatorAnalytics.test.tsx` keeps the original summary-metric
 * coverage while `ComicIdentity.creatorExamples.test.tsx` adds the on-demand
 * example and collaboration behavior for issue #5998. Both files need the same
 * toast/router/query-client render harness and the same intelligence and
 * summary fixtures, so they live here instead of being duplicated per spec.
 */

const toast: ToastSpy = createToastSpy()

function AnalyticsToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

/** Render any analytics tree with the recording toast context. */
export function renderAnalyticsTree(ui: ReactElement) {
  return render(ui, { wrapper: AnalyticsToastWrapper })
}

/** Render ComicIdentity with the router and query client every analytics spec needs. */
export function renderComicIdentity(issueId = 1) {
  return renderAnalyticsTree(
    <MemoryRouter>
      <QueryClientProvider client={queryClient}>
        <ComicIdentity issueId={issueId} />
      </QueryClientProvider>
    </MemoryRouter>,
  )
}

/** Drop every cached query so one analytics spec cannot feed the next one. */
export function resetAnalyticsQueryCache() {
  queryClient.clear()
}

export function baseIntelligence(overrides: Partial<ComicVineIssueIntelligence> = {}): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '999',
    comicvine_url: null,
    series_name: 'Test Series',
    series_id: 1,
    issue_number: '1',
    name: 'Issue One',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [],
    story_arcs: [],
    ...overrides,
  }
}

export function summariesResponse(
  summaries: Record<string, { display_name: string; average_rating: number | null; ratings_count: number; upcoming_count: number; normalized_roles?: string[] }>,
  coverage: Partial<{
    ratings_complete: boolean
    upcoming_complete: boolean
    rated_issues_total: number
    rated_issues_with_creator_metadata: number
    read_unrated_complete: boolean
    read_unrated_issues_total: number
    read_unrated_issues_with_creator_metadata: number
    unread_issues_total: number
    unread_issues_with_creator_metadata: number
  }> = {},
) {
  const normalized: Record<string, { canonical_creator_key: string; display_name: string; normalized_roles: string[]; average_rating: number | null; ratings_count: number; read_unrated_count: number; upcoming_count: number }> = {}
  for (const [key, value] of Object.entries(summaries)) {
    normalized[key] = {
      canonical_creator_key: key,
      display_name: value.display_name,
      normalized_roles: value.normalized_roles ?? [],
      average_rating: value.average_rating,
      ratings_count: value.ratings_count,
      read_unrated_count: 0,
      upcoming_count: value.upcoming_count,
    }
  }
  return {
    summaries: normalized,
    coverage: {
      rated_issues_total: 10,
      rated_issues_with_creator_metadata: coverage.ratings_complete === false ? 5 : 10,
      ratings_complete: coverage.ratings_complete ?? true,
      read_unrated_issues_total: 0,
      read_unrated_issues_with_creator_metadata: 0,
      read_unrated_complete: true,
      unread_issues_total: 10,
      unread_issues_with_creator_metadata: coverage.upcoming_complete === false ? 5 : 10,
      upcoming_complete: coverage.upcoming_complete ?? true,
      ...coverage,
    },
  } satisfies Awaited<ReturnType<typeof creatorsApi.getSummaries>>
}