import { useCallback, useState } from 'react'
import { Link } from 'react-router-dom'
import {
  useIdentityInbox,
  useConfirmInboxCandidate,
  useRejectInboxCandidate,
  useDeferInboxItem,
  useSkipInboxItem,
} from '../hooks/useIdentityInbox'
import type { IdentityInboxItem as InboxItem } from '../services/api-identity'
import {
  IdentityCandidateCard,
  IdentityMatchSearchPanel,
} from '../components/identity/IdentityCandidates'

function statusColor(status: string): string {
  switch (status) {
    case 'unresolved':
      return 'text-[var(--theme-text-primary)] bg-[var(--theme-comic-accent)]/20'
    case 'candidate':
      return 'text-[var(--theme-primary-action)] bg-[var(--theme-primary-action)]/15'
    case 'deferred':
      return 'text-[var(--theme-text-muted)] bg-[var(--theme-bg-panel)]'
    default:
      return 'text-[var(--theme-text-dim)] bg-[var(--theme-bg-panel)]'
  }
}

function InboxItemCard({
  item,
  onConfirm,
  onReject,
  onDefer,
  onSkip,
  expandedId,
  toggleExpand,
  isMutating,
}: {
  item: InboxItem
  onConfirm: (mappingId: number, identityId: number) => void
  onReject: (mappingId: number, identityId: number, reason: string) => Promise<void>
  onDefer: (mappingId: number) => void
  onSkip: (mappingId: number) => void
  expandedId: number | null
  toggleExpand: (id: number) => void
  isMutating: boolean
}) {
  const isExpanded = expandedId === item.mapping_id
  const [rejectReason, setRejectReason] = useState('')
  const [showRejectForm, setShowRejectForm] = useState(false)
  const [showSearch, setShowSearch] = useState(false)

  const handleReject = async (identityId: number) => {
    if (!rejectReason.trim()) {
      setShowRejectForm(true)
      return
    }
    const reason = rejectReason
    setShowRejectForm(false)
    try {
      await onReject(item.mapping_id, identityId, reason)
      setRejectReason('')
    } catch {
      setRejectReason(reason)
      setShowRejectForm(true)
    }
  }

  return (
    <article className="overflow-hidden rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] shadow-sm">
      <div className="flex items-start justify-between gap-3 px-4 py-3 transition-colors hover:bg-[var(--theme-bg-hover)]">
        <button
          type="button"
          onClick={() => toggleExpand(item.mapping_id)}
          aria-expanded={isExpanded}
          className="min-w-0 flex-1 cursor-pointer rounded text-left focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          <span className="flex items-center gap-2">
            <span className="truncate text-sm font-semibold text-[var(--theme-text-primary)] hover:underline">
              {item.thread_title}
            </span>
            <span className="text-xs text-[var(--theme-text-dim)]">#{item.issue_number}</span>
          </span>
          <span className="mt-0.5 block text-xs text-[var(--theme-text-muted)]">{item.why_stopped}</span>
        </button>
        <div className="flex shrink-0 items-center gap-2">
          <Link
            to={`/thread/${item.thread_id}`}
            className="shrink-0 text-xs text-[var(--theme-text-primary)] hover:underline"
            aria-label={`Open thread ${item.thread_id}`}
          >
            Open
          </Link>
          <span className={`rounded-full px-2 py-0.5 text-xs font-semibold ${statusColor(item.status)}`}>
            {item.status}
          </span>
          <span className="text-xs text-[var(--theme-text-dim)]">{isExpanded ? '\u25B2' : '\u25BC'}</span>
        </div>
      </div>

      {isExpanded && (
        <div className="border-t border-[var(--theme-border)] px-4 pb-4">
          <div className="mt-3 space-y-3">
            {/* The owned, unresolved issue is a separate surface from any
                provider suggestion. No provider cover or score is implied here. */}
            <section aria-label="Your unresolved issue" className="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] p-3">
              <p className="text-[10px] font-black uppercase tracking-[0.2em] text-[var(--theme-comic-accent)]">
                Your owned issue · unresolved
              </p>
              <div className="mt-2 flex flex-wrap items-start justify-between gap-3">
                <div className="min-w-0">
                  <p className="text-sm font-semibold text-[var(--theme-text-primary)]">
                    {item.thread_title} · issue {item.issue_number}
                  </p>
                  <p className="text-xs text-[var(--theme-text-muted)]">
                    Why it stopped: {item.why_stopped}
                  </p>
                </div>
                <Link
                  to={`/thread/${item.thread_id}`}
                  className="text-xs font-semibold text-[var(--theme-text-primary)] hover:underline focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
                >
                  Open exact issue
                </Link>
              </div>
            </section>

            <section aria-label="Suggested ComicVine candidates" className="space-y-2">
              <p className="text-xs font-semibold uppercase tracking-wider text-[var(--theme-text-muted)]">
                Suggested matches
              </p>
              {item.candidates.length === 0 ? (
                <p className="text-xs italic text-[var(--theme-text-dim)]">
                  No candidates found for this issue.
                </p>
              ) : (
                item.candidates.map((candidate) => (
                  <IdentityCandidateCard
                    key={candidate.external_identity_id}
                    candidate={candidate}
                    onConfirm={(identityId) => onConfirm(item.mapping_id, identityId)}
                    onReject={(identityId) => handleReject(identityId)}
                    isConfirming={isMutating}
                    isRejecting={isMutating}
                  />
                ))
              )}
            </section>

            {item.next_steps && item.next_steps.length > 0 && (
              <div className="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] p-2">
                <p className="text-[11px] font-semibold uppercase tracking-wider text-[var(--theme-text-muted)]">
                  Next steps
                </p>
                <ul className="mt-1 list-disc pl-4 text-xs text-[var(--theme-text-muted)]">
                  {item.next_steps.map((step, index) => (
                    <li key={`${step}-${index}`}>{step}</li>
                  ))}
                </ul>
              </div>
            )}

            {showRejectForm && (
              <div className="rounded-lg border border-[var(--theme-danger)]/30 bg-[var(--theme-danger)]/10 p-2">
                <label className="mb-1 block text-xs font-medium text-[var(--theme-danger)]" htmlFor={`reject-${item.mapping_id}`}>
                  Rejection reason
                </label>
                <input
                  id={`reject-${item.mapping_id}`}
                  type="text"
                  value={rejectReason}
                  onChange={(event) => setRejectReason(event.target.value)}
                  placeholder="Why is this candidate wrong?"
                  className="w-full rounded border border-[var(--theme-danger)]/40 bg-[var(--theme-bg-panel)] px-2 py-1 text-xs text-[var(--theme-text-primary)] focus:outline-none focus:ring-1 focus:ring-[var(--theme-danger)]"
                />
                <div className="mt-2 flex gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      setShowRejectForm(false)
                      setRejectReason('')
                    }}
                    className="px-2 py-1 text-xs text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)]"
                  >
                    Cancel
                  </button>
                </div>
              </div>
            )}

            {showSearch && <IdentityMatchSearchPanel item={item} />}

            <div className="mt-3 flex flex-wrap gap-2 border-t border-[var(--theme-border)] pt-3">
              <button
                type="button"
                onClick={() => setShowSearch((visible) => !visible)}
                className="rounded-md bg-[var(--theme-bg-hover)] px-3 py-1.5 text-xs font-medium text-[var(--theme-text-primary)] transition-colors"
              >
                {showSearch ? 'Hide search' : 'Find match'}
              </button>
              <button
                type="button"
                onClick={() => onDefer(item.mapping_id)}
                className="rounded-md bg-[var(--theme-bg-hover)] px-3 py-1.5 text-xs font-medium text-[var(--theme-text-primary)] transition-colors"
              >
                Defer
              </button>
              <button
                type="button"
                onClick={() => onSkip(item.mapping_id)}
                className="rounded-md bg-[var(--theme-bg-hover)] px-3 py-1.5 text-xs font-medium text-[var(--theme-text-primary)] transition-colors"
              >
                Skip
              </button>
            </div>
          </div>
        </div>
      )}
    </article>
  )
}

const INBOX_LIMIT = 20

export default function IdentityInboxPage() {
  const [offset, setOffset] = useState(0)
  const [expandedId, setExpandedId] = useState<number | null>(null)

  const { data, isPending, isError, error } = useIdentityInbox(offset)
  const confirmMutation = useConfirmInboxCandidate()
  const rejectMutation = useRejectInboxCandidate()
  const deferMutation = useDeferInboxItem()
  const skipMutation = useSkipInboxItem()

  const items = data?.items ?? []
  const total = data?.total ?? 0
  const isMutating = confirmMutation.isPending || rejectMutation.isPending || deferMutation.isPending || skipMutation.isPending

  const toggleExpand = useCallback((id: number) => {
    setExpandedId((prev) => (prev === id ? null : id))
  }, [])

  const handleConfirm = useCallback(
    (mappingId: number, identityId: number) => {
      confirmMutation.mutate({ mappingId, payload: { external_identity_id: identityId } })
    },
    [confirmMutation],
  )

  const handleReject = useCallback(
    async (mappingId: number, identityId: number, reason: string): Promise<void> => {
      await rejectMutation.mutateAsync({
        mappingId,
        payload: { external_identity_id: identityId, rejection_reason: reason },
      })
    },
    [rejectMutation],
  )

  const handleDefer = useCallback(
    (mappingId: number) => {
      deferMutation.mutate(mappingId)
    },
    [deferMutation],
  )

  const handleSkip = useCallback(
    (mappingId: number) => {
      skipMutation.mutate(mappingId)
    },
    [skipMutation],
  )

  const totalPages = Math.ceil(total / INBOX_LIMIT)
  const currentPage = Math.floor(offset / INBOX_LIMIT) + 1

  const errorMessage = isError
    ? error instanceof Error
      ? error.message
      : 'Failed to load inbox'
    : null

  const actionError =
    confirmMutation.error ?? rejectMutation.error ?? deferMutation.error ?? skipMutation.error
  const actionErrorMessage = actionError
    ? actionError instanceof Error
      ? actionError.message
      : 'Action failed'
    : null

  return (
    <section aria-label="Identity reconciliation inbox" className="w-full pt-4 pb-12">
      <div className="mb-6 flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="mb-2 text-2xl font-bold text-[var(--theme-text-primary)]">Identity Inbox</h1>
          <p className="text-sm text-[var(--theme-text-muted)]">
            Resolve unmatched or ambiguous external comic identities. Confirm the correct match,
            reject wrong candidates, or defer for later.
          </p>
        </div>
        <Link
          to="/duplicate-reconciliation"
          className="rounded-lg border border-[var(--theme-border)] px-3 py-2 text-sm text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-panel)]"
        >
          Resolve duplicates
        </Link>
      </div>

      {actionErrorMessage && (
        <div className="mb-4 rounded-lg border border-[var(--theme-danger)]/30 bg-[var(--theme-danger)]/10 p-3 text-sm text-[var(--theme-danger)]">
          {actionErrorMessage}
        </div>
      )}

      {errorMessage && (
        <div className="mb-4 rounded-lg border border-[var(--theme-danger)]/30 bg-[var(--theme-danger)]/10 p-3 text-sm text-[var(--theme-danger)]">
          {errorMessage}
        </div>
      )}

      {isPending ? (
        <div className="py-12 text-center text-[var(--theme-text-dim)]">Loading...</div>
      ) : items.length === 0 ? (
        <div className="py-12 text-center">
          <div className="mb-3 text-4xl">{'\u2714\uFE0F'}</div>
          <div className="text-sm font-medium text-[var(--theme-text-muted)]">All clear!</div>
          <div className="mt-1 text-xs text-[var(--theme-text-dim)]">No unresolved identities in your inbox.</div>
        </div>
      ) : (
        <>
          <p className="mb-3 text-xs text-[var(--theme-text-dim)]">
            {total} unresolved {total === 1 ? 'item' : 'items'}
          </p>
          <div className="space-y-3">
            {items.map((item) => (
              <InboxItemCard
                key={item.mapping_id}
                item={item}
                onConfirm={handleConfirm}
                onReject={handleReject}
                onDefer={handleDefer}
                onSkip={handleSkip}
                expandedId={expandedId}
                toggleExpand={toggleExpand}
                isMutating={isMutating}
              />
            ))}
          </div>
          {totalPages > 1 && (
            <div className="mt-6 flex items-center justify-center gap-4">
              <button
                type="button"
                onClick={() => setOffset((current) => Math.max(0, current - INBOX_LIMIT))}
                disabled={offset === 0}
                className="rounded-md bg-[var(--theme-bg-hover)] px-3 py-1.5 text-xs font-medium text-[var(--theme-text-primary)] transition-colors disabled:cursor-not-allowed disabled:opacity-40"
              >
                Previous
              </button>
              <span className="text-xs text-[var(--theme-text-dim)]">
                Page {currentPage} of {totalPages}
              </span>
              <button
                type="button"
                onClick={() => setOffset((current) => current + INBOX_LIMIT)}
                disabled={currentPage >= totalPages}
                className="rounded-md bg-[var(--theme-bg-hover)] px-3 py-1.5 text-xs font-medium text-[var(--theme-text-primary)] transition-colors disabled:cursor-not-allowed disabled:opacity-40"
              >
                Next
              </button>
            </div>
          )}
        </>
      )}
    </section>
  )
}
