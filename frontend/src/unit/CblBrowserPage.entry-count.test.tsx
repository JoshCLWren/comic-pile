import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { renderPage, searchPage, serveBrowse, source } from './CblBrowserPage.fixture'

describe('CblBrowserPage catalog', () => {
  it('shows the actual entry count when the manifest declares a different count (#8102)', async () => {
    const user = userEvent.setup()
    serveBrowse(searchPage('ultimate', [{ ...source, declared_issue_count: 15, entry_count: 11 }]))
    renderPage()
    await user.type(screen.getByLabelText('Search source lists'), 'ultimate')
    await user.click(screen.getByRole('button', { name: 'Search' }))
    const card = await screen.findByRole('button', { name: /Ultimate Universe/ })
    expect(card).toHaveTextContent('11 issues')
    expect(card).not.toHaveTextContent('15 issues')
  })
})
