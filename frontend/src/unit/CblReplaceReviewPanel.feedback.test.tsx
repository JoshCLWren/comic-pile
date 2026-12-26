import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import CblReplaceReviewPanel from '../components/CblReplaceReviewPanel'
import { after, before } from './fixtures/cblReplacePanelFixture'

describe('CblReplaceReviewPanel feedback and preservation', () => {
  it('discloses that kept issues preserve waits, checkpoints, skips and manual additions', () => {
    render(
      <CblReplaceReviewPanel
        listName="Starman into JSA"
        listId={9}
        mode="loose"
        before={before}
        after={after}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    )

    expect(screen.getByTestId('cbl-replace-preserved')).toHaveTextContent(
      'Kept issues keep their waits, checkpoints, skips and your manual additions.',
    )
  })

  it('shows accessible busy feedback and blocks edits while replacement is pending', async () => {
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
        busy
      />,
    )

    expect(screen.getByTestId('cbl-replace-review')).toHaveAttribute('aria-busy', 'true')
    const confirm = screen.getByTestId('confirm-replace')
    expect(confirm).toHaveTextContent('Replacing Reading List…')
    expect(confirm).toBeDisabled()
    expect(confirm).toHaveAttribute('aria-busy', 'true')
    expect(screen.getByTestId('cancel-replace')).toBeDisabled()
    expect(screen.getByTestId('toggle-30002')).toBeDisabled()
    expect(screen.getByRole('checkbox', { name: 'Include JSA (1999) series' })).toBeDisabled()

    await user.click(screen.getByTestId('toggle-30002'))
    expect(screen.getByTestId('toggle-30002')).toBeChecked()
    expect(onConfirmWithIntent).not.toHaveBeenCalled()
  })

  it('shows a failed commit inside the review and keeps the choices for retry', async () => {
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
        error="Connection lost"
      />,
    )

    expect(screen.getByRole('alert')).toHaveTextContent('Connection lost')
    expect(screen.getByTestId('cbl-replace-error')).toHaveTextContent(
      'Your choices are still here. Confirm replacement again to retry the same save.',
    )
    // Earlier choices survive the failure and remain editable for the retry.
    await user.click(screen.getByTestId('toggle-30002'))
    expect(screen.getByTestId('toggle-30002')).not.toBeChecked()
    expect(screen.getByTestId('confirm-replace')).not.toBeDisabled()
    await user.click(screen.getByTestId('confirm-replace'))
    expect(onConfirmWithIntent).toHaveBeenCalledWith({
      selectedIssueIds: [26360, 30001],
      omittedManualIssueIds: [],
      confirmManualRemovals: false,
    })
  })
})
