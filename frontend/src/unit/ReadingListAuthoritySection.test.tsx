import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ReadingListAuthoritySection } from '../components/ReadingListAuthoritySection'

vi.mock('../components/ReadingPlanRecovery', () => ({
  ReadingPlanRecovery: ({ allowLinkedRelink }: { allowLinkedRelink?: boolean }) => (
    <div data-testid="plan-recovery" data-linked-relink={String(allowLinkedRelink)} />
  ),
}))

describe('ReadingListAuthoritySection (#6625)', () => {
  it('opens the linked authority change from a delete-blocked list link even with one linked list', () => {
    render(<ReadingListAuthoritySection planId={12} readingListId={11000008} initiallyOpen onRecovered={() => {}} />)
    expect(screen.getByRole('heading', { name: 'Reading List authority' })).toBeInTheDocument()
    expect(screen.getByText(/follows Reading List #11000008/)).toBeInTheDocument()
    expect(screen.getByTestId('plan-recovery')).toHaveAttribute('data-linked-relink', 'true')
    expect(screen.getByRole('button', { name: 'Hide reading-order source' })).toHaveAttribute('aria-expanded', 'true')
  })

  it('stays collapsed until the reader asks to change the source', () => {
    render(<ReadingListAuthoritySection planId={12} readingListId={11000008} initiallyOpen={false} onRecovered={() => {}} />)
    expect(screen.queryByTestId('plan-recovery')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Change reading-order source' }))
    expect(screen.getByTestId('plan-recovery')).toBeInTheDocument()
  })
})
