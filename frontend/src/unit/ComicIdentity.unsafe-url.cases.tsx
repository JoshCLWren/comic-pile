import { render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'
import { queryClient } from '../query/queryClient'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { affinityInsufficientHistory } from './affinityFixtures'

// Registered by the related-discovery suite, whose shard duration is measured.
export function registerComicIdentityUnsafeUrlCases() {
  const toast = createToastSpy()

  function ToastWrapper({ children }: { children: ReactNode }) { return <ToastContextSpy value={toast}>{children}</ToastContextSpy> }

  function renderWithToast(ui: ReactElement) {
    return render(ui, { wrapper: ToastWrapper })
  }
  function waitForLoaded() {
    return waitFor(() => expect(screen.queryByLabelText('Loading comic details')).not.toBeInTheDocument())
  }
  let transport: ReadingListTransport
  let servedIntelligence: ComicVineIssueIntelligence | null

  describe('ComicIdentity unsafe stored URLs (#7128)', () => {
    beforeEach(() => {
      servedIntelligence = null
      queryClient.clear()
      const handlers: HandlerMap = {
        'GET /api/v2/reading-orders/': () => ({ data: { reading_orders: [] } }),
        'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
      }
      for (const id of [99]) {
        handlers[`GET /api/v2/issues/${id}/comicvine`] = () => ({ data: servedIntelligence })
        handlers[`GET /api/v2/issues/${id}/affinity`] = () => ({ data: affinityInsufficientHistory(id) })
      }
      transport = installReadingListTransport(handlers)
    })

    afterEach(() => { const unhandled = transport.ledger.unhandled(); transport.restore(); expect(unhandled).toEqual([]) })

    it('never emits a local-file cover or provider link from stored metadata', async () => {
      servedIntelligence = ({
        comicvine_issue_id: '7128',
        comicvine_url: 'file:///etc/passwd',
        series_name: 'Local Series',
        series_id: 7128,
        issue_number: '1',
        name: 'Local Issue',
        description: null,
        image_url: 'file:///covers/local.jpg',
        cover_date: null,
        store_date: null,
        metadata_status: 'complete',
        creators: [],
        story_arcs: [{
          comicvine_arc_id: 99,
          total_related_count: null,
          name: 'Local Arc',
          comicvine_url: 'javascript:alert(1)',
          related_issues: [],
        }],
      })

      const { container } = renderWithToast(<ComicIdentity issueId={99} coverUrl="file:///covers/card.jpg" />)
      await waitForLoaded()

      // No image load and no clickable unsafe link is emitted.
      expect(container.querySelector('img')).toBeNull()
      expect(container.querySelector('[src^="file:"]')).toBeNull()
      expect(container.querySelector('a[href^="file:"]')).toBeNull()
      expect(container.querySelector('a[href^="javascript:"]')).toBeNull()
      expect(screen.queryByRole('link', { name: /ComicVine/i })).not.toBeInTheDocument()
      expect(screen.queryByRole('link', { name: /Open on ComicVine/i })).not.toBeInTheDocument()
      // The existing missing-art fallback still renders.
      expect(screen.getByTestId('cover-placeholder')).toBeInTheDocument()
    })
  })
}
