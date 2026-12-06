import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import CblReplaceReviewPanel, { type ReplaceEntry } from '../components/CblReplaceReviewPanel'
import { after, before } from './fixtures/cblReplacePanelFixture'

describe('CblReplaceReviewPanel review guards', () => {
  it('shows exact issue and Comic Vine identity on both sides of the review', () => {
    const identityBefore: ReplaceEntry[] = [
      {
        comicId: 26360,
        title: 'Starman #55',
        issueNumber: '55',
        included: true,
        saved: true,
      },
    ]
    const identityAfter: ReplaceEntry[] = [
      {
        comicId: 30002,
        title: 'JSA #1',
        issueNumber: '1',
        comicvineIssueId: '4000-12345',
        cblEntryId: 7,
        included: true,
        defaultIncluded: true,
        series_group_id: 'jsa',
        series_name: 'JSA',
        volume_year: 1999,
      },
    ]
    render(
      <CblReplaceReviewPanel
        listName="Starman into JSA"
        listId={9}
        mode="loose"
        before={identityBefore}
        after={identityAfter}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    )

    expect(screen.getByTestId('before-26360')).toHaveTextContent('#55')
    expect(screen.getByTestId('before-issue-number-26360')).toHaveTextContent('55')
    expect(screen.getByTestId('after-30002')).toHaveTextContent('4000-12345')
    expect(screen.getByTestId('after-issue-number-30002')).toHaveTextContent('#1')
    expect(screen.getByTestId('after-cv-issue-30002')).toHaveTextContent('CV 4000-12345')
  })

  it('surfaces unresolved source material inside the review panel', () => {
    const { rerender } = render(
      <CblReplaceReviewPanel
        listName="Starman"
        listId={9}
        mode="loose"
        before={before}
        after={after}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    )
    expect(screen.queryByTestId('cbl-replace-unresolved')).not.toBeInTheDocument()

    rerender(
      <CblReplaceReviewPanel
        listName="Starman"
        listId={9}
        mode="loose"
        before={before}
        after={after}
        unresolvedCount={2}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    )
    expect(screen.getByTestId('cbl-replace-unresolved')).toHaveTextContent(
      '2 source entries are not in your library yet',
    )
  })

  it('requires explicit opt-out before dropping saved manual extras and reports the intent', async () => {
    const user = userEvent.setup()
    const onConfirm = vi.fn()
    const onConfirmWithIntent = vi.fn()
    render(
      <CblReplaceReviewPanel
        listName="Starman into JSA"
        listId={9}
        mode="loose"
        before={before}
        after={after}
        onConfirm={onConfirm}
        onConfirmWithIntent={onConfirmWithIntent}
        onCancel={vi.fn()}
      />,
    )

    expect(screen.getByTestId('toggle-30001')).toBeChecked()
    expect(screen.queryByTestId('cbl-replace-manual-removal')).not.toBeInTheDocument()
    expect(screen.getByTestId('confirm-replace')).not.toBeDisabled()

    await user.click(screen.getByTestId('toggle-30001'))
    expect(screen.getByTestId('cbl-replace-manual-removal')).toHaveTextContent('30001')
    expect(screen.getByTestId('confirm-replace')).toBeDisabled()
    await user.click(screen.getByTestId('confirm-manual-removal'))
    await user.click(screen.getByTestId('confirm-replace'))

    expect(onConfirm).toHaveBeenCalledWith([26360, 30002])
    expect(onConfirmWithIntent).toHaveBeenCalledWith({
      selectedIssueIds: [26360, 30002],
      omittedManualIssueIds: [30001],
      confirmManualRemovals: true,
    })
  })

  it('lets the reader revoke and re-give manual-removal confirmation', async () => {
    const user = userEvent.setup()
    const onConfirmWithIntent = vi.fn()
    render(
      <CblReplaceReviewPanel
        listName="Starman into JSA"
        listId={9}
        mode="loose"
        before={before}
        after={after}
        onConfirm={vi.fn()}
        onConfirmWithIntent={onConfirmWithIntent}
        onCancel={vi.fn()}
      />,
    )

    await user.click(screen.getByTestId('toggle-30001'))
    const optOut = screen.getByTestId('confirm-manual-removal')
    expect(optOut).not.toBeChecked()
    expect(screen.getByTestId('confirm-replace')).toBeDisabled()

    await user.click(optOut)
    expect(optOut).toBeChecked()
    expect(screen.getByTestId('confirm-replace')).not.toBeDisabled()

    await user.click(optOut)
    expect(optOut).not.toBeChecked()
    expect(screen.getByTestId('confirm-replace')).toBeDisabled()

    await user.click(optOut)
    await user.click(screen.getByTestId('confirm-replace'))
    expect(onConfirmWithIntent).toHaveBeenCalledWith({
      selectedIssueIds: [26360, 30002],
      omittedManualIssueIds: [30001],
      confirmManualRemovals: true,
    })
  })

  it('retains the opt-out when no manual entry is omitted', async () => {
    const user = userEvent.setup()
    const onConfirmWithIntent = vi.fn()
    render(
      <CblReplaceReviewPanel
        listName="Starman into JSA"
        listId={9}
        mode="loose"
        before={before}
        after={after}
        onConfirm={vi.fn()}
        onConfirmWithIntent={onConfirmWithIntent}
        onCancel={vi.fn()}
      />,
    )

    await user.click(screen.getByTestId('confirm-replace'))
    expect(onConfirmWithIntent).toHaveBeenCalledWith({
      selectedIssueIds: [26360, 30002, 30001],
      omittedManualIssueIds: [],
      confirmManualRemovals: false,
    })
  })

  it('requires the opt-out before dropping an unchecked saved source occurrence', async () => {
    const user = userEvent.setup()
    const onConfirmWithIntent = vi.fn()
    render(
      <CblReplaceReviewPanel
        listName="Starman into JSA"
        listId={9}
        mode="loose"
        before={before}
        after={after}
        onConfirm={vi.fn()}
        onConfirmWithIntent={onConfirmWithIntent}
        onCancel={vi.fn()}
      />,
    )

    // 26360 is a saved source entry (not a manual addition); unchecking it
    // still drops a saved row, so the commit guard needs explicit consent.
    await user.click(screen.getByTestId('toggle-26360'))
    expect(screen.getByTestId('cbl-replace-manual-removal')).toHaveTextContent('26360')
    expect(screen.getByTestId('confirm-replace')).toBeDisabled()
    await user.click(screen.getByTestId('confirm-manual-removal'))
    await user.click(screen.getByTestId('confirm-replace'))

    expect(onConfirmWithIntent).toHaveBeenCalledWith({
      selectedIssueIds: [30002, 30001],
      omittedManualIssueIds: [26360],
      confirmManualRemovals: true,
    })
  })
})
