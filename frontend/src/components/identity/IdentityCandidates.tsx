import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { comicVineApi } from '../../services/api-comicvine'
import { invalidateIdentityInbox } from '../../query/cacheEffects'
import { queryClient } from '../../query/queryClient'
import { isObject, isNonEmptyString, isString, type JsonRecord } from '../../utils/runtimeChecks'
import { useIdentityInboxSearch } from '../../hooks/useIdentityInbox'
import type {
  IdentityInboxCandidate as InboxCandidate,
  IdentityInboxItem as InboxItem,
} from '../../services/api-identity'
import { ComicIssueCover } from '../ComicIssueCard'

/** Confidence is shown only when the provider actually supplied a score. */
function ConfidenceBar({ confidence }: { confidence: number | null }) {
  if (confidence === null) {
    return <span className="text-xs text-[var(--theme-text-dim)]">Confidence not supplied</span>
  }
  const pct = Math.round(confidence * 100)
  const color = pct >= 70
    ? 'bg-[var(--theme-primary-action)]'
    : pct >= 40
      ? 'bg-[var(--theme-comic-accent)]'
      : 'bg-[var(--theme-danger)]'
  return (
    <div className="flex items-center gap-2" aria-label={`Confidence ${pct}%`}>
      <span className="text-xs text-[var(--theme-text-dim)]">Confidence</span>
      <div className="h-1.5 w-16 overflow-hidden rounded-full bg-[var(--theme-border)]">
        <div className={`h-full rounded-full ${color}`} style={{ width: `${pct}%` }} />
      </div>
      <span className="text-xs text-[var(--theme-text-dim)]">{pct}%</span>
    </div>
  )
}

/**
 * A provider candidate is never an owned issue. Its cover is resolved only
 * from that candidate's own metadata, so no confirmed mapping is implied and
 * no other identity's artwork is borrowed (MQA-IDENTITY-001).
 */
export function IdentityCandidateCard({
  candidate,
  onConfirm,
  onReject,
  isConfirming,
  isRejecting,
}: {
  candidate: InboxCandidate
  onConfirm: (id: number) => void
  onReject: (id: number) => void
  isConfirming: boolean
  isRejecting: boolean
}) {
  const meta = candidate.metadata_json
  const toText = (value: unknown): string | null =>
    isNonEmptyString(value) ? value : null

  const volumeObj = meta.volume
  const volumeName =
    isObject(volumeObj)
      ? toText(volumeObj.name)
      : toText(meta.volume_name)
  const issueName = toText(meta.name) ?? toText(meta.issue_name)
  const image = isObject(meta.image) ? meta.image : null
  const raw = isObject(meta.raw_provider_payload) ? meta.raw_provider_payload : null
  const rawImage = raw && isObject(raw.image) ? raw.image : null
  const pickImage = (obj: JsonRecord | null) =>
    obj ? (
      toText(obj.original_url) ??
      toText(obj.super_url) ??
      toText(obj.screen_large_url) ??
      toText(obj.medium_url) ??
      toText(obj.screen_url) ??
      toText(obj.small_url) ??
      toText(obj.thumb_url) ??
      toText(obj.tiny_url) ??
      toText(obj.icon_url)
    ) : null
  const coverUrl =
    toText(meta.image_url) ??
    toText(meta.primary_image) ??
    pickImage(image) ??
    pickImage(rawImage) ??
    (raw ? (toText(raw.image_url) ?? toText(raw.primary_image)) : null)
  const evidenceItems = Array.isArray(candidate.evidence_json.evidence)
    ? candidate.evidence_json.evidence.filter(isString)
    : []

  return (
    <article className="surface-panel rounded-xl p-3 transition-colors hover:border-[var(--theme-text-dim)]">
      <div className="flex items-start justify-between gap-2">
        <ComicIssueCover
          coverImageUrl={coverUrl}
          threadTitle={volumeName ?? issueName ?? 'ComicVine candidate'}
          issueNumber={toText(meta.issue_number) ?? ''}
          variant="compact"
          imageClassName="h-full w-full object-cover"
        />
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">
            {candidate.comicvine_id ? `#${candidate.comicvine_id}` : 'Unknown'}
            {volumeName && (
              <span className="ml-1 font-normal text-[var(--theme-text-muted)]">({volumeName})</span>
            )}
          </div>
          {issueName && (
            <div className="mt-0.5 text-xs text-[var(--theme-text-muted)]">{issueName}</div>
          )}
          <div className="mt-1.5 flex flex-wrap items-center gap-3">
            <ConfidenceBar confidence={candidate.confidence} />
            {candidate.evidence_source && (
              <span className="text-xs text-[var(--theme-text-dim)]">{candidate.evidence_source}</span>
            )}
          </div>
          {evidenceItems.length > 0 && (
            <ul className="mt-2 flex flex-wrap gap-1">
              {evidenceItems.map((evidence, index) => (
                <li
                  key={`${evidence}-${index}`}
                  className="rounded border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-2 py-0.5 text-xs text-[var(--theme-text-muted)]"
                >
                  {evidence}
                </li>
              ))}
            </ul>
          )}
          {candidate.external_url && (
            <a
              href={candidate.external_url}
              target="_blank"
              rel="noopener noreferrer"
              className="mt-1 inline-block text-xs text-[var(--theme-text-primary)] hover:underline"
            >
              View on provider
            </a>
          )}
        </div>
        <div className="flex shrink-0 gap-1.5">
          <button
            type="button"
            onClick={() => onConfirm(candidate.external_identity_id)}
            disabled={isConfirming || candidate.status === 'confirmed'}
            className="rounded-md bg-[var(--theme-primary-action)] px-2.5 py-1 text-xs font-semibold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {candidate.status === 'confirmed' ? 'Confirmed' : isConfirming ? '...' : 'Confirm'}
          </button>
          <button
            type="button"
            onClick={() => onReject(candidate.external_identity_id)}
            disabled={isRejecting || candidate.status === 'rejected'}
            className="rounded-md bg-[var(--theme-danger)]/15 px-2.5 py-1 text-xs font-semibold text-[var(--theme-danger)] transition-colors hover:bg-[var(--theme-danger)]/25 disabled:cursor-not-allowed disabled:opacity-40"
          >
            {isRejecting ? '...' : 'Reject'}
          </button>
        </div>
      </div>
    </article>
  )
}

/** #5434: explainable discovery with a partial-series plan and retryable failures. */
export function IdentityMatchSearchPanel({ item }: { item: InboxItem }) {
  const [input, setInput] = useState('')
  const [query, setQuery] = useState('')
  const { data, isPending, isError, refetch } = useIdentityInboxSearch(
    query,
    item.issue_id,
    query.length > 0,
  )
  const confirmMatch = useMutation({
    mutationFn: ({ issueId, comicvineIssueId }: { issueId: number; comicvineIssueId: number }) =>
      comicVineApi.confirmIdentity(issueId, comicvineIssueId),
    onSuccess: async () => {
      await invalidateIdentityInbox(queryClient)
      await refetch()
    },
  })

  return (
    <div className="mt-3 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] p-3">
      <div className="text-xs font-semibold text-[var(--theme-text-primary)]">
        Find a ComicVine match
      </div>
      <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
        Search by a different name or paste a ComicVine volume or issue URL.
      </p>
      <form
        className="mt-2 flex gap-2"
        onSubmit={(event) => {
          event.preventDefault()
          setQuery(input.trim())
        }}
      >
        <input
          type="text"
          value={input}
          onChange={(event) => setInput(event.target.value)}
          placeholder="Series name or ComicVine URL"
          aria-label="ComicVine search query"
          className="min-w-0 flex-1 rounded border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2 py-1 text-xs text-[var(--theme-text-primary)] focus:outline-none focus:ring-1 focus:ring-[var(--theme-focus-ring)]"
        />
        <button
          type="submit"
          className="rounded bg-[var(--theme-primary-action)] px-3 py-1 text-xs font-medium text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)]"
        >
          Search
        </button>
      </form>

      {isPending && <p className="mt-2 text-xs text-[var(--theme-text-muted)]">Searching…</p>}
      {isError && (
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <p className="text-xs text-[var(--theme-error)]">
            Search is unavailable right now. You can defer or map this issue manually.
          </p>
          <button
            type="button"
            onClick={() => void refetch()}
            className="rounded-md border border-[var(--theme-border)] px-2 py-0.5 text-xs font-semibold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] focus:outline-none focus:ring-1 focus:ring-[var(--theme-focus-ring)]"
          >
            Retry search
          </button>
        </div>
      )}
      {confirmMatch.isError && (
        <p className="mt-2 text-xs text-[var(--theme-error)]">
          Confirmation failed. The issue is unchanged; try again from its inbox card.
        </p>
      )}

      {data && (
        <div className="mt-3 space-y-3">
          {data.partial_matches.map((plan) => (
            <div key={plan.comicvine_volume_id} className="rounded-lg border border-[var(--theme-border)] p-2">
              <div className="text-xs font-medium text-[var(--theme-text-primary)]">
                {plan.actionable_reason}
              </div>
              <ul className="mt-1 space-y-1">
                {plan.matched.map((match) => (
                  <li key={`matched-${match.issue_id}`} className="flex items-center justify-between gap-2 text-xs text-[var(--theme-text-muted)]">
                    <span>
                      #{match.issue_number} → ComicVine #{match.comicvine_issue_id}
                    </span>
                    <button
                      type="button"
                      disabled={confirmMatch.isPending}
                      onClick={() =>
                        confirmMatch.mutate({
                          issueId: match.issue_id,
                          comicvineIssueId: match.comicvine_issue_id,
                        })
                      }
                      className="rounded bg-[var(--theme-primary-action)] px-2 py-0.5 text-xs font-medium text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60"
                    >
                      Confirm
                    </button>
                  </li>
                ))}
                {plan.unmatched.map((unmatched) => (
                  <li key={`unmatched-${unmatched.issue_id}`} className="text-xs text-[var(--theme-text-muted)]">
                    #{unmatched.issue_number}: {unmatched.reason}
                  </li>
                ))}
              </ul>
            </div>
          ))}

          {data.results.map((result) => (
            <div key={result.comicvine_issue_id} className="rounded-lg border border-[var(--theme-border)] p-2">
              <div className="flex items-center justify-between gap-2 text-xs text-[var(--theme-text-primary)]">
                <span>
                  #{result.issue_number ?? '?'} {result.volume_name ? `(${result.volume_name})` : ''}
                </span>
                {result.score !== null && (
                  <span className="text-[var(--theme-text-dim)]">
                    {Math.round(result.score * 100)}% match
                  </span>
                )}
              </div>
              {result.evidence.length > 0 && (
                <ul className="mt-1 flex flex-wrap gap-1">
                  {result.evidence.map((evidence, index) => (
                    <li
                      key={`${evidence}-${index}`}
                      className="rounded border border-[var(--theme-border)] px-2 py-0.5 text-[11px] text-[var(--theme-text-muted)]"
                    >
                      {evidence}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ))}

          {data.partial_matches.length === 0 && data.results.length === 0 && (
            <p className="text-xs text-[var(--theme-text-muted)]">
              {data.no_match_reason ?? 'No matches found.'} Try another name, paste a URL, or map
              manually.
            </p>
          )}
        </div>
      )}
    </div>
  )
}
