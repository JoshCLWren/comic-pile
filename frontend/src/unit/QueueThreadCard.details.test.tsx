import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'

describe('Queue row details on expand (#7827)', () => {
  it('hides details in the collapsed row and expands them by keyboard', async () => {
    const user = userEvent.setup()
    renderCard(
      createMockThread({
        id: 7,
        title: 'Saga',
        notes: 'A private note',
        series_metadata: { year: 2012, volume: 'Vol. 1', publisher: 'Image Comics' },
      }),
      {
        expanded: false,
        readingListReferences: [{ listId: 12, name: 'Ultimate Universe' }],
      },
    )

    // Collapsed: only the short row is visible. Detail sections are not rendered.
    expect(screen.getByTestId('queue-thread-position')).toHaveTextContent('#1')
    expect(screen.getByRole('button', { name: 'Open Saga' })).toBeInTheDocument()
    const toggle = screen.getByRole('button', { name: 'Show details for Saga' })
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    // The details region is not mounted while collapsed, so the toggle must not
    // point aria-controls at an id that does not exist (#8166 review).
    expect(toggle).not.toHaveAttribute('aria-controls')
    expect(screen.queryByTestId('queue-thread-details')).not.toBeInTheDocument()
    expect(screen.queryByText('A private note')).not.toBeInTheDocument()
    expect(screen.queryByTestId('queue-series-metadata')).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Ultimate Universe' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Stop reading Saga' })).not.toBeInTheDocument()

    toggle.focus()
    await user.keyboard('{Enter}')

    const expandedToggle = screen.getByRole('button', { name: 'Hide details for Saga' })
    expect(expandedToggle).toHaveAttribute('aria-expanded', 'true')
    const details = screen.getByTestId('queue-thread-details')
    expect(details).toHaveAttribute('id', toggle.getAttribute('aria-controls'))
    expect(within(details).getByText('A private note')).toBeVisible()
    expect(within(details).getByText('Image Comics')).toBeVisible()
    expect(within(details).getByRole('link', { name: 'Ultimate Universe' })).toBeVisible()
    expect(within(details).getByRole('button', { name: 'Stop reading Saga' })).toBeVisible()

    // The same toggle closes the details again with Space.
    await user.keyboard(' ')
    expect(screen.getByRole('button', { name: 'Show details for Saga' })).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByTestId('queue-thread-details')).not.toBeInTheDocument()
  })
})
