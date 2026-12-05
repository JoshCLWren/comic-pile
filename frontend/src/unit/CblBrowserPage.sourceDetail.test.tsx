import { screen, waitFor } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { mockPreview, renderPage, sourceOnlyPreview } from './CblBrowserPage.fixture'

describe('CblBrowserPage source detail', () => {
  it('shows the source-only preview without needing owned comics', async () => {
    mockPreview.mockResolvedValue(sourceOnlyPreview())
    renderPage('/cbl-sources?list=7')
    const detail = await screen.findByTestId('cbl-source-detail')
    expect(detail).toHaveTextContent('4000-1')
    expect(detail).toHaveTextContent('4000-2')
    // Ownership evidence is read-only: no owned id means no shared card, and
    // each source-only row keeps its independent add flow.
    await waitFor(() => expect(mockPreview).toHaveBeenCalledWith(7))
    expect(screen.queryByTestId(/^issue-card-trigger/)).not.toBeInTheDocument()
    expect(screen.getAllByTestId('comic-mapping-action')).toHaveLength(2)
  })
})
