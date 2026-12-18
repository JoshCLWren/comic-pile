import { screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import {
  browsePage,
  renderPage,
  serveBrowse,
  source,
} from './CblBrowserPage.fixture'

describe('CblBrowserPage preview order', () => {
  it('puts the Add action before the ordered issues (#7112 A3)', async () => {
    serveBrowse(browsePage({ items: [source], total: 1, total_pages: 1 }))
    renderPage('/cbl-sources?list=7')

    const add = await screen.findByRole('button', { name: 'Add to my reading lists' })
    const detail = await screen.findByTestId('cbl-source-detail')
    const firstPosition = await screen.findByTestId('cbl-source-entry-1')

    // Reading order follows DOM order: the preview action must precede the
    // source detail panel and its ordered positions.
    expect(add.compareDocumentPosition(detail) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0)
    expect(add.compareDocumentPosition(firstPosition) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0)
  })
})
