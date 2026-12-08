import { useState, useCallback, useEffect } from 'react'
import Modal from './Modal'
import ImageWithLoading from './ImageWithLoading'
import { comicVineApi } from '../services/api-comicvine'
import { readingOrdersApi, type ReadingOrderSummary } from '../services/api-reading-orders'
import { useToast } from '../contexts/useToast'
import { getApiErrorDetail } from '../utils/apiError'

interface AddToComicPileDialogProps {
  isOpen: boolean
  seriesName: string | null
  issueNumber: string | null
  comicvineIssueId: string
  /** Comic Vine volume identity (`4050-<id>` or a bare id) of the issue's series. */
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
      const cleanSeriesName = seriesName?.split('#')[0].trim();
setTitle(cleanSeriesName ?? '');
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
        comicvine_volume_id:
          comicvineVolumeId == null || String(comicvineVolumeId).trim() === ''
            ? null
            : String(comicvineVolumeId),
        reading_order_id: selectedOrderId ? Number(selectedOrderId) : null,
        anchor_before_thread_id: anchorBeforeThreadId,
        anchor_after_thread_id: anchorAfterThreadId,
      })

      showToast(`Added "${title.trim()}" to ComicPile`, 'success')
      onAdded(result.thread_id)
      onClose()
    } catch (err: unknown) {
      setError(err?.response?.status === 409 ? "This series already exists in your ComicPile" : getApiErrorDetail(err))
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
