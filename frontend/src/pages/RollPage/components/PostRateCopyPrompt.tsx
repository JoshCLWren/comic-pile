import { useEffect, useState } from 'react'
import { ComicIssueCover } from '../../../components/ComicIssueCard'
import { ROLL_COVER_SIZE } from '../../../utils/coverImageSource'
import type { RollReadNextDestination } from '../../../services/rollResourcesApi'
import { rollPrimaryActionClass, rollUtilityActionClass } from '../actionClasses'

/** The just-rated comic reference offered on the post-rate copy prompt. */
export interface PostRateReference {
  title: string
  issueNumber: string
  rating: number
  /**
   * Exact provider URL already loaded by the rating card. Kept in page state so
   * the notice never asks Comic Vine for the same cover again (#6111).
   */
  coverUrl?: string | null
  /** Canonical issue id, used to publish the retained URL into the shared cache. */
  issueId?: number | null
  /** Rated series id, so Undo can lift the temporary snooze this rating added (#6026). */
  threadId?: number | null
  /** Exact pre-action snapshot for this save, so Undo restores the whole state (#7544). */
  undoSnapshotId?: number | null
}

interface PostRateCopyPromptProps {
  reference: PostRateReference | null
  onDismiss: () => void
  /** Reverses the rating behind this notice. Owned by the page, not this prompt. */
  onUndo?: () => void
  /** Pending state of the page-owned undo mutation. */
  undoPending?: boolean
  canUndo?: boolean
  /**
   * Eligible continuation resolved by the canonical reading-order
   * evaluator (#8337), or null/undefined when none exists. The page owns
   * opening it through the normal Read Now flow; this prompt only names
   * the actual destination, including a prerequisite in another series.
   */
  readNext?: RollReadNextDestination | null
  onReadNext?: (destination: RollReadNextDestination) => void
  /** Omit outer card chrome when rendered inside the translucent FloatingPanel shell. */
  embedded?: boolean
}

function destinationLabel(destination: RollReadNextDestination): string {
  const issue = destination.issue_number.startsWith('#')
    ? destination.issue_number
    : `#${destination.issue_number}`
  return `${destination.thread_title} ${issue}`
}

/**
 * Dismissible post-rate recovery affordance for external reviews. After a
 * successful rating the reader lands back on the die view, so this prompt
 * surfaces the exact series title + issue string the pre-rate Copy title
 * control would have offered before Mark Read & Save. It never blocks the
 * next roll and follows the pre-rate clipboard feedback pattern.
 *
 * The optional undo action is what keeps a mis-tap from being buried three
 * screens deep in History → session → snapshots (#3194); the page owns the
 * mutation and passes its pending state down so the notice stays the single
 * source of truth for both actions.
 *
 * The cover is the exact URL from the card projection the reader just saw; it
 * is displayed at compact CSS dimensions and issues no request of its own. A
 * missing cover uses the shared accessible placeholder (#6111).
 */
export function PostRateCopyPrompt({
  reference,
  onDismiss,
  onUndo,
  undoPending = false,
  canUndo = false,
  readNext = null,
  onReadNext,
  embedded = false,
}: PostRateCopyPromptProps) {
  const [copyStatus, setCopyStatus] = useState<'idle' | 'copied' | 'failed'>('idle')

  useEffect(() => {
    setCopyStatus('idle')
  }, [reference])

  if (!reference) return null

  const { title, issueNumber } = reference

  async function handleCopyComicReference() {
    try {
      await navigator.clipboard.writeText(`${title} ${issueNumber}`)
      setCopyStatus('copied')
    } catch {
      setCopyStatus('failed')
    }
  }

  return (
    <section
      aria-label="Just rated"
      aria-live="polite"
      data-testid="post-rate-copy-prompt"
      className={
        embedded
          ? 'w-full min-w-0'
          : 'mx-auto w-full max-w-xl rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4 shadow-lg'
      }
    >
      <div className="flex items-start gap-3">
        <ComicIssueCover
          displaySize={ROLL_COVER_SIZE}
          coverImageUrl={reference.coverUrl ?? null}
          issueId={reference.issueId}
          threadTitle={title}
          issueNumber={issueNumber}
          variant="compact"
          frameClassName="h-16 w-12"
          imageClassName="h-full w-full object-cover"
          altText={`${title} ${issueNumber} cover`}
          testId="post-rate-cover"
          placeholderTestId="post-rate-cover-placeholder"
        />
        <p className="min-w-0 flex-1 text-sm text-[var(--theme-text-primary)]">
          You just rated{' '}
          <strong className="text-[var(--theme-text-primary)]">
            {title} {issueNumber}
          </strong>{' '}
          a <strong className="text-[var(--theme-personal-accent)]">{reference.rating}/5</strong>.
        </p>
      </div>
      {readNext && onReadNext && (
        <div className="mt-3">
          <button
            type="button"
            onClick={() => onReadNext(readNext)}
            className={`${rollPrimaryActionClass} break-words text-left min-h-11`}
            aria-label={`Read next: ${destinationLabel(readNext)}`}
            data-testid="post-rate-read-next"
          >
            Read next: {destinationLabel(readNext)}
          </button>
          {readNext.kind === 'prerequisite' && (
            <p className="mt-1.5 text-xs text-[var(--theme-text-muted)]">
              Read this first in your reading order.
            </p>
          )}
        </div>
      )}
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={handleCopyComicReference}
          className={`min-h-11 ${rollUtilityActionClass(copyStatus)}`}
          aria-label={`Copy ${title} ${issueNumber}`}
          aria-live="polite"
        >
          <svg
            className="h-4 w-4 shrink-0"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <path d="M4 4.5A2.5 2.5 0 0 1 6.5 2H11a3 3 0 0 1 3 3v17a3 3 0 0 0-3-3H6.5A2.5 2.5 0 0 0 4 21.5v-17Z"></path>
            <path d="M20 4.5A2.5 2.5 0 0 0 17.5 2H14"></path>
            <path d="M20 4.5v17A2.5 2.5 0 0 0 17.5 19H14"></path>
          </svg>
          {copyStatus === 'copied' ? 'Copied' : copyStatus === 'failed' ? 'Retry copy' : 'Copy title and issue'}
        </button>
        {canUndo && onUndo && (
          <button
            type="button"
            onClick={onUndo}
            disabled={undoPending}
            className={`min-h-11 ${rollUtilityActionClass()}`}
            aria-label="Undo this rating"
            data-testid="undo-rating"
          >
            {undoPending ? 'Undoing...' : 'Undo rating'}
          </button>
        )}
        <p className="text-[10px] font-medium text-[var(--theme-text-muted)]">
          Copies “{title} {issueNumber}”
        </p>
        {copyStatus === 'failed' ? (
          <p className="text-[10px] font-bold text-[var(--theme-danger)]" role="status">
            Copy failed. Use Retry copy to try again.
          </p>
        ) : null}
      </div>
      <button
        type="button"
        onClick={onDismiss}
        className="mt-3 rounded-lg px-2 py-1.5 text-xs font-medium text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
        aria-label="Dismiss rating saved notice"
      >
        Dismiss
      </button>
    </section>
  )
}