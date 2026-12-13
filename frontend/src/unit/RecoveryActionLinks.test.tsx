import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { RecoveryActionLinks } from '../components/RecoveryActionLinks'
import {
  RECOVERY_LABELS,
  readingRecoveryLinks,
  recoveryActionForReason,
  type RecoveryContext,
  type RecoveryKind,
} from '../utils/recoveryActions'

const BASE: RecoveryContext = {
  listId: 12,
  threadId: 34,
  issueId: 56,
  authoredIssueNumber: '105',
}

function renderLinks(context: RecoveryContext) {
  return render(
    <MemoryRouter>
      <RecoveryActionLinks links={readingRecoveryLinks(context)} />
    </MemoryRouter>,
  )
}

describe('#4657 recovery deep links', () => {
  it('classifies each named blocker from the reading engine', () => {
    expect(recoveryActionForReason('Strict order in Julix: waiting on Other #2')).toBe('review-reading-order')
    expect(recoveryActionForReason('Strict order in Prerequisite Queue: waiting on Other #2')).toBe('review-reading-order')
    expect(recoveryActionForReason('Strict order in Julix: waiting on Prerequisite Series #2')).toBe('review-reading-order')
    expect(recoveryActionForReason('Hold in Julix: waiting on Other #2')).toBe('review-reading-order')
    expect(recoveryActionForReason('Wait for previous in Julix')).toBe('review-reading-order')
    expect(recoveryActionForReason('Reading constraint cycle in Julix')).toBe('review-reading-order')
    expect(recoveryActionForReason('Dependency cycle in Julix')).toBe('review-reading-order')
    expect(recoveryActionForReason('Reader prerequisite: waiting on Other #55')).toBe('edit-blocked-prerequisite')
    expect(recoveryActionForReason('Converted prerequisite: waiting on Other #3')).toBe('edit-blocked-prerequisite')
    expect(recoveryActionForReason('Potential duplicate issue detected')).toBe('resolve-duplicate')
    expect(recoveryActionForReason('Fix number alias for this issue')).toBe('fix-number-alias')
    expect(recoveryActionForReason('Identity mapping is not confirmed')).toBe('map-exact-issue')
    expect(recoveryActionForReason('Undo last bulk action')).toBe('undo-bulk-action')
    expect(recoveryActionForReason('No available unread issue')).toBeNull()
    expect(recoveryActionForReason('Something unrelated')).toBeNull()
  })

  it('links Review reading order to the existing Reading List editor', () => {
    renderLinks({
      ...BASE,
      reasons: ['Strict order in Julix: waiting on Other #2'],
    })
    const link = screen.getByTestId('recovery-review-reading-order')
    expect(link).toHaveTextContent(RECOVERY_LABELS['review-reading-order'])
    expect(link).toHaveAttribute('href', '/reading-lists/12')
    expect(link).not.toHaveTextContent('12')
  })

  it('links Edit blocked prerequisite to the Thread dependency editor', () => {
    renderLinks({
      ...BASE,
      reasons: ['Reader prerequisite: waiting on Other #55'],
      blockers: [{ label: 'Reader prerequisite', threadId: 78, issueId: 90 }],
    })
    const link = screen.getByTestId('recovery-edit-blocked-prerequisite')
    expect(link).toHaveTextContent(RECOVERY_LABELS['edit-blocked-prerequisite'])
    expect(link).toHaveAttribute('href', '/thread/78?prerequisites=1')
    expect(link).not.toHaveTextContent('78')
  })

  it('links a cross-List strict-order blocker to the List that owns it', () => {
    renderLinks({
      ...BASE,
      listId: 12,
      blockers: [{
        label: 'Strict order in Synthetic List B: waiting on Other #2',
        threadId: 78,
        issueId: 90,
        listId: 99,
      }],
    })
    expect(screen.getByTestId('recovery-review-reading-order')).toHaveAttribute(
      'href', '/reading-lists/99',
    )
    expect(screen.getByTestId('recovery-review-reading-order')).not.toHaveTextContent('99')
    expect(screen.queryByTestId('recovery-edit-blocked-prerequisite')).not.toBeInTheDocument()
  })

  it('routes a strict-order-only blocker only to Review reading order', () => {
    renderLinks({
      ...BASE,
      blockers: [{
        label: 'Strict order in Julix: waiting on Other #2',
        threadId: 78,
        issueId: 90,
      }],
    })
    expect(screen.getByTestId('recovery-review-reading-order')).toHaveAttribute(
      'href', '/reading-lists/12',
    )
    expect(screen.queryByTestId('recovery-edit-blocked-prerequisite')).not.toBeInTheDocument()
  })

  it('routes a prerequisite-only blocker only to Edit blocked prerequisite', () => {
    renderLinks({
      ...BASE,
      blockers: [{
        label: 'Reader prerequisite: waiting on Other #55',
        threadId: 78,
        issueId: 90,
      }],
    })
    expect(screen.getByTestId('recovery-edit-blocked-prerequisite')).toHaveAttribute(
      'href', '/thread/78?prerequisites=1',
    )
    expect(screen.queryByTestId('recovery-review-reading-order')).not.toBeInTheDocument()
  })

  it('does not invent a recovery control for an unknown blocker with an issue id', () => {
    renderLinks({ ...BASE, blockers: [{ label: 'Unclassified blocker', threadId: 78, issueId: 90 }] })
    expect(screen.queryByTestId('recovery-edit-blocked-prerequisite')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-review-reading-order')).not.toBeInTheDocument()
  })

  it('uses the named prerequisite thread when the engine has no exact issue id', () => {
    renderLinks({
      ...BASE,
      blockers: [{ label: 'Reader prerequisite: Starman #55', threadId: 78 }],
    })
    expect(screen.getByTestId('recovery-edit-blocked-prerequisite')).toHaveAttribute(
      'href', '/thread/78?prerequisites=1',
    )
    expect(screen.queryByTestId('recovery-review-reading-order')).not.toBeInTheDocument()
  })

  it.each(['Hold in Julix', 'Reading constraint cycle in Julix'])(
    'routes a %s blocker only to Review reading order',
    (label) => {
      renderLinks({ ...BASE, blockers: [{ label, threadId: 78, issueId: 90 }] })
      expect(screen.getByTestId('recovery-review-reading-order')).toBeInTheDocument()
      expect(screen.queryByTestId('recovery-edit-blocked-prerequisite')).not.toBeInTheDocument()
    },
  )

  it('links Map exact issue to the canonical issue deep link', () => {
    renderLinks({ ...BASE, mappingState: 'unmapped', hasConfirmedIdentity: false })
    const link = screen.getByTestId('recovery-map-exact-issue')
    expect(link).toHaveTextContent(RECOVERY_LABELS['map-exact-issue'])
    expect(link).toHaveClass('min-h-11')
    expect(link).toHaveAttribute('href', '/thread/34?issue=56#issue-56')
    expect(link).not.toHaveTextContent('56')
  })

  it('links Compare issue numbers when authored and provider numbers disagree', () => {
    renderLinks({
      ...BASE,
      hasConfirmedIdentity: true,
      mappingState: 'confirmed',
      issueNumberAlias: '109',
      providerIssueNumber: '109',
    })
    const link = screen.getByTestId('recovery-fix-number-alias')
    expect(link).toHaveTextContent(RECOVERY_LABELS['fix-number-alias'])
    expect(link).toHaveAttribute('href', '/thread/34?issue=56#issue-56')
  })

  it('links Resolve duplicate to the existing reconciliation page', () => {
    renderLinks({ ...BASE, duplicateAdvisory: true })
    const link = screen.getByTestId('recovery-resolve-duplicate')
    expect(link).toHaveTextContent(RECOVERY_LABELS['resolve-duplicate'])
    expect(link).toHaveAttribute('href', '/duplicate-reconciliation')
  })

  it('links Undo last bulk action to the existing history surface', () => {
    renderLinks({ ...BASE, undoAvailable: true })
    const link = screen.getByTestId('recovery-undo-bulk-action')
    expect(link).toHaveTextContent(RECOVERY_LABELS['undo-bulk-action'])
    expect(link).toHaveAttribute('href', '/history')
  })

  it('links every remaining named blocker reason to its existing control', () => {
    renderLinks({
      ...BASE,
      reasons: [
        'Identity mapping is not confirmed',
        'Fix number alias for this issue',
        'Potential duplicate issue detected',
        'Undo last bulk action',
      ],
    })
    expect(screen.getByTestId('recovery-map-exact-issue')).toHaveAttribute(
      'href', '/thread/34?issue=56#issue-56',
    )
    expect(screen.getByTestId('recovery-fix-number-alias')).toHaveAttribute(
      'href', '/thread/34?issue=56#issue-56',
    )
    expect(screen.getByTestId('recovery-resolve-duplicate')).toHaveAttribute(
      'href', '/duplicate-reconciliation',
    )
    expect(screen.getByTestId('recovery-undo-bulk-action')).toHaveAttribute('href', '/history')
  })

  it('emits each kind at most once and never invents a link for an unknown reason', () => {
    const links = readingRecoveryLinks({
      ...BASE,
      reasons: ['Strict order in Julix', 'Wait for previous in Julix', 'Something unrelated'],
    })
    const kinds = links.map((item) => item.kind)
    const undoKind: RecoveryKind = 'undo-bulk-action'
    expect(kinds.filter((kind) => kind === 'review-reading-order')).toHaveLength(1)
    expect(kinds).not.toContain(undoKind)
    expect(readingRecoveryLinks({ ...BASE, reasons: ['Something unrelated'] })).toEqual([])
  })
})
