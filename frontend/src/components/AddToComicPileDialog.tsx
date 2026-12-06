import { useState, useCallback, useEffect } from 'react'
import Modal from './Modal'
import ImageWithLoading from './ImageWithLoading'
import { comicVineApi } from '../services/api-comicvine'
import { readingOrdersApi, type ReadingOrderSummary } from '../services/api-reading-orders'
import { useToast } from '../contexts/useToast'
import { getApiErrorDetail, getApiErrorDetailValue } from '../utils/apiError'
import { isObject, isString } from '../utils/runtimeChecks'

interface AddToComicPileDialogProps {
  isOpen: boolean
  seriesName: string | null
  issueNumber: string | null
  comicvineIssueId: string
  /** Comic Vine volume id of the issue, when the caller knows it. */
  comicvineVolumeId?: string | number | null
  imageUrl: string | null
  anchorBeforeThreadId?: number | null
  anchorAfterThreadId?: number | null
  onClose: () => void
  onAdded: (threadId: number) => void
}

/**
 * Comic Vine volume ids arrive as a bare number or in the `4050-<id>` form, so
 * the raw identity is passed through instead of parsed as an int (`4050-123`
 * would otherwise truncate to 4050).
 */
function volumeIdPayload(value: string | number | null | undefined): string | null {
  if (value == null) return null
  const raw = String(value).trim()
  return raw === '' ? null : raw
}

/**
 * Turn an import failure into the reader's next action.
 *
 * A bare axios message ("Request failed with status code 409") hides the real
 * conflict, so structured details for an already-owned issue or an occupied
 * issue number are rendered as plain language. Everything else keeps the
 * shared server-detail formatting.
 */
function describeAddFailure(
  error: unknown,
  seriesName: string | null,
  issueNumber: string | null,
): string {
  const detail = getApiErrorDetailValue(error)
  if (isObject(detail)) {
    const code = detail.code
    if (code === 'duplicate_physical_issue') {
      const label = [
        seriesName?.trim() || null,
        issueNumber?.trim() ? `#${issueNumber.trim()}` : null,
      ]
        .filter((part): part is string => part !== null)
        .join(' ')
      return label
        ? `This issue is already in your library as ${label}.`
        : 'This issue is already in your library.'
    }
    if (code === 'issue_number_conflict') {
      const title = isString(detail.thread_title) ? detail.thread_title : seriesName
      const number = isString(detail.issue_number) ? detail.issue_number : issueNumber
      if (title && number) {
        return `"${title}" already contains issue #${number}. Open that series to review it instead of adding a duplicate.`
      }
    }
  }
  return getApiErrorDetail(error)
}

export default function AddToComicPileDialog({
  isOpen,
  seriesName,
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

  const [title, setTitle] = useState('')
  const [readingOrders, setReadingOrders] = useState<ReadingOrderSummary[]>([])
  const [selectedOrderId, setSelectedOrderId] = useState<string>('')
  const [isLoadingOrders, setIsLoadingOrders] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [isSubmitting, setIsSubmitting] = useState(false)

  useEffect(() => {
    if (isOpen) {
      // The title names the series/thread, not the issue: appending the issue
      // number here produced threads literally titled "Series #1" whose single
      // issue then displayed as "Series #1 #1" (#6336).
      setTitle(seriesName?.trim() ?? '')
      setSelectedOrderId('')
      setError(null)

      setIsLoadingOrders(true)
      readingOrdersApi.list().then((response) => {
        setReadingOrders(response.reading_orders)
      }).catch(() => {
        setReadingOrders([])
      }).finally(() => {
        setIsLoadingOrders(false)
      })
    }
  }, [isOpen, seriesName])

  const handleSubmit = useCallback(async () => {
    if (!title.trim()) {
      setError('Title is required')
      return
    }
    const parsedComicvineIssueId = Number.parseInt(comicvineIssueId, 10)
    if (!Number.isFinite(parsedComicvineIssueId)) {
      setError('This issue has no usable ComicVine identity to preserve')
      return
    }

    setError(null)
    setIsSubmitting(true)
    try {
      const result = await comicVineApi.importIssue({
        title: title.trim(),
        comicvine_issue_id: parsedComicvineIssueId,
        issue_number: issueNumber,
        comicvine_volume_id: volumeIdPayload(comicvineVolumeId),
        reading_order_id: selectedOrderId ? Number(selectedOrderId) : null,
        anchor_before_thread_id: anchorBeforeThreadId,
        anchor_after_thread_id: anchorAfterThreadId,
      })

      showToast(`Added "${title.trim()}" to ComicPile`, 'success')
      onAdded(result.thread_id)
      onClose()
    } catch (err: unknown) {
      setError(describeAddFailure(err, seriesName, issueNumber))
    } finally {
      setIsSubmitting(false)
    }
  }, [title, comicvineIssueId, comicvineVolumeId, issueNumber, selectedOrderId, anchorBeforeThreadId, anchorAfterThreadId, onAdded, onClose, seriesName, showToast])

  return (
    <Modal
      isOpen={isOpen}
      title="Add to ComicPile"
      onClose={onClose}
      data-testid="add-to-comicpile-dialog"
    >
      <div className="space-y-4">
        {error && (
          <div className="p-3 rounded-lg bg-[var(--theme-error)]/30 border border-[var(--theme-error)]/40 text-sm text-[var(--theme-error)]" role="alert">
            {error}
          </div>
        )}

        <div className="flex items-start gap-3 p-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50">
          {imageUrl && (
            <ImageWithLoading
              src={imageUrl}
              alt=""
              className="w-12 h-16 object-cover rounded-lg shrink-0"
            />
          )}
          <div className="min-w-0">
            <p className="text-[10px] font-black uppercase tracking-wider text-[var(--theme-text-dim)]">
              ComicVine Issue
            </p>
            <p className="text-sm font-bold text-[var(--theme-text-primary)] truncate">
              {seriesName ?? 'Unknown Series'}{issueNumber ? ` #${issueNumber}` : ''}
            </p>
            <p className="text-[10px] text-[var(--theme-text-dim)]">ID: {comicvineIssueId}</p>
          </div>
        </div>

        {(anchorBeforeThreadId != null || anchorAfterThreadId != null) && (
          <p
            className="text-[10px] text-[var(--theme-text-muted)]"
            data-testid="placement-anchor-hint"
          >
            Will be placed between its story-arc neighbors in the selected order.
          </p>
        )}

        <div>
          <label htmlFor="add-thread-title" className="block text-[10px] font-black uppercase tracking-wider text-[var(--theme-text-dim)] mb-1.5">
            Thread Title
          </label>
          <input
            id="add-thread-title"
            type="text"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="e.g. Batman"
            className="w-full min-h-11 rounded-xl px-4 text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] focus:border-[var(--theme-comic-accent)] focus:ring-1 focus:ring-[var(--theme-focus-ring)] outline-none transition"
          />
        </div>

        <div>
          <label htmlFor="reading-order-select" className="block text-[10px] font-black uppercase tracking-wider text-[var(--theme-text-dim)] mb-1.5">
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
