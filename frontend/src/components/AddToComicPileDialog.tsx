import { useState, useCallback, useEffect } from 'react'
import { Link } from 'react-router-dom'
import { useQueryClient } from '@tanstack/react-query'
import Modal from './Modal'
import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { comicVineApi, normalizeComicVineVolumeId } from '../services/api-comicvine'
import { readingOrdersApi, type ReadingOrderSummary } from '../services/api-reading-orders'
import { useToast } from '../contexts/useToast'
import { invalidateComicVineDetails } from '../query/comicVineCacheEffects'
import { formatImportConflictMessage, getImportConflictTarget } from '../utils/apiError'
import { threadIssueRoutePath } from '../utils/threadRoutes'

interface AddToComicPileDialogProps {
  isOpen: boolean
  seriesName: string | null
  volumeYear?: number | null
  issueNumber: string | null
  comicvineIssueId: string
  comicvineVolumeId?: string | number | null
  imageUrl: string | null
  anchorBeforeThreadId?: number | null
  anchorAfterThreadId?: number | null
  onClose: () => void
  onAdded: (threadId: number) => void
}

export default function AddToComicPileDialog({
  isOpen,
  seriesName,
  volumeYear = null,
  issueNumber,
  comicvineIssueId,
  comicvineVolumeId = null,
  imageUrl,
  anchorBeforeThreadId = null,
  anchorAfterThreadId = null,
  onClose,
  onAdded,
}: AddToComicPileDialogProps) {
  const { showToast } = useToast()
  const queryClient = useQueryClient()

  const [title, setTitle] = useState('')
  const [readingOrders, setReadingOrders] = useState<ReadingOrderSummary[]>([])
  const [selectedOrderId, setSelectedOrderId] = useState<string>('')
  const [isLoadingOrders, setIsLoadingOrders] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [conflictTarget, setConflictTarget] = useState<{
    threadId: number
    threadTitle: string
    issueId: number | null
  } | null>(null)
  const [isSubmitting, setIsSubmitting] = useState(false)

  useEffect(() => {
    if (isOpen) {
      const computedTitle = seriesName?.trim()
        ? (volumeYear ? `${seriesName.trim()} (${volumeYear})` : seriesName.trim())
        : ''
      setTitle(computedTitle)
      setSelectedOrderId('')
      setError(null)
      setConflictTarget(null)

      setIsLoadingOrders(true)
      readingOrdersApi.list().then((response) => {
        setReadingOrders(response.reading_orders)
      }).catch(() => {
        setReadingOrders([])
      }).finally(() => {
        setIsLoadingOrders(false)
      })
    }
  }, [isOpen, seriesName, volumeYear])

  const handleSubmit = useCallback(async () => {
    if (!title.trim()) {
      setError('Title is required')
      return
    }
    const parsedComicvineIssueId = Number.parseInt(comicvineIssueId, 10)
    if (!Number.isFinite(parsedComicvineIssueId)) {
      setError('This issue has no usable ComicVine match to keep')
      return
    }
    const normalizedVolumeId = normalizeComicVineVolumeId(comicvineVolumeId)

    setError(null)
    setIsSubmitting(true)
    try {
      const result = await comicVineApi.importIssue({
        title: title.trim(),
        comicvine_issue_id: parsedComicvineIssueId,
        issue_number: issueNumber,
        comicvine_volume_id: normalizedVolumeId,
        reading_order_id: selectedOrderId ? Number(selectedOrderId) : null,
        anchor_before_thread_id: anchorBeforeThreadId,
        anchor_after_thread_id: anchorAfterThreadId,
      })

      showToast(`Added "${title.trim()}" to ComicPile`, 'success')
      void invalidateComicVineDetails(queryClient)
      onAdded(result.thread_id)
      onClose()
    } catch (err: unknown) {
      setConflictTarget(getImportConflictTarget(err))
      setError(formatImportConflictMessage(err, { seriesName, issueNumber }))
    } finally {
      setIsSubmitting(false)
    }
  }, [title, comicvineIssueId, comicvineVolumeId, issueNumber, selectedOrderId, anchorBeforeThreadId, anchorAfterThreadId, onAdded, onClose, showToast, seriesName, queryClient])

  return (
    <Modal
      isOpen={isOpen}
      title="Add to ComicPile"
      onClose={onClose}
      data-testid="add-to-comicpile-dialog"
    >
      <div className="space-y-4">
        {error && (
          <div className="space-y-2 p-3 rounded-lg bg-[var(--theme-error)]/30 border border-[var(--theme-error)]/40 text-sm text-[var(--theme-error)]" role="alert">
            <p>{error}</p>
            {conflictTarget && (
              <Link
                to={threadIssueRoutePath(conflictTarget.threadId, conflictTarget.issueId)}
                onClick={onClose}
                aria-label={`Open ${conflictTarget.threadTitle}`}
                className="inline-flex min-h-11 items-center font-bold text-[var(--theme-comic-accent)] underline hover:text-[var(--theme-text-primary)]"
              >
                Open “{conflictTarget.threadTitle}”
              </Link>
            )}
          </div>
        )}

        <div className="flex items-start gap-3 p-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50">
          {imageUrl && (
            <ImageWithLoading
              src={coverUrlForDisplay(imageUrl, 'compact') ?? ''}
              alt=""
              className="w-12 h-16 object-cover rounded-lg shrink-0"
            />
          )}
          <div className="min-w-0">
            <p className="text-xs text-[var(--theme-text-dim)]">
              ComicVine issue
            </p>
            <p className="text-sm font-bold text-[var(--theme-text-primary)] truncate">
              {seriesName ?? 'Unknown Series'}{issueNumber ? ` #${issueNumber}` : ''}
            </p>
            <p className="text-xs text-[var(--theme-text-dim)]">ID: {comicvineIssueId}</p>
          </div>
        </div>

        {(anchorBeforeThreadId != null || anchorAfterThreadId != null) && (
          <p
            className="text-xs text-[var(--theme-text-muted)]"
            data-testid="placement-anchor-hint"
          >
            Will be placed between its story-arc neighbors in the selected order.
          </p>
        )}

        <div>
          <label htmlFor="add-thread-title" className="block text-sm font-medium text-[var(--theme-text-primary)] mb-1.5">
            Series Title
          </label>
          <input
            id="add-thread-title"
            type="text"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="e.g. Batman #125"
            className="w-full min-h-11 rounded-xl px-4 text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] focus:border-[var(--theme-comic-accent)] focus:ring-1 focus:ring-[var(--theme-focus-ring)] outline-none transition"
          />
        </div>

        <div>
          <label htmlFor="reading-order-select" className="block text-sm font-medium text-[var(--theme-text-primary)] mb-1.5">
            Add to Reading Order (optional)
          </label>
          <select
            id="reading-order-select"
            value={selectedOrderId}
            onChange={(e) => setSelectedOrderId(e.target.value)}
            className="w-full min-h-11 rounded-xl px-4 text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] focus:border-[var(--theme-comic-accent)] focus:ring-1 focus:ring-[var(--theme-focus-ring)] outline-none transition"
          >
            <option value="">{isLoadingOrders ? 'Loading reading orders...' : 'None'}</option>
            {readingOrders.map((order) => (
              <option key={order.id} value={order.id}>
                {order.name} ({order.total_items} items)
              </option>
            ))}
          </select>
        </div>

        <button
          type="button"
          onClick={handleSubmit}
          disabled={isSubmitting || !title.trim()}
          className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-primary-action-text)] bg-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] transition disabled:opacity-50"
        >
          {isSubmitting ? 'Adding...' : 'Add to ComicPile'}
        </button>
      </div>
    </Modal>
  )
}
