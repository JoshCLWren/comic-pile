import {
  useFollowReleaseSource,
  useReleaseCandidates,
  useReleaseSources,
  useRemoveReleaseSource,
  useSetReleaseSourceEnabled,
} from '../hooks/useReleaseSubscriptions'
import type {
  ReadingListReleaseCandidate,
  ReadingListReleaseSource,
} from '../services/api-release-subscriptions'

const LIMIT_COPY =
  'Following a volume adds its issues after ComicVine reports their release date. It does not import future solicitations or track purchases.'

function volumeTitle(title: string | null | undefined, volumeId: string): string {
  const trimmed = title?.trim()
  return trimmed ? trimmed : `ComicVine volume ${volumeId}`
}

function volumeMeta(
  publisher: string | null | undefined,
  startYear: number | null | undefined,
  issueCount: number | null | undefined,
): string {
  return [
    publisher,
    startYear != null ? String(startYear) : null,
    issueCount != null ? `${issueCount} ${issueCount === 1 ? 'issue' : 'issues'}` : null,
  ]
    .filter((part): part is string => Boolean(part))
    .join(' · ')
}

function formatLastSync(value: string | null | undefined): string {
  if (!value) return 'Never synced'
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? 'Never synced' : date.toLocaleString()
}

function SourceRow({ listId, source }: { listId: number; source: ReadingListReleaseSource }) {
  const enable = useSetReleaseSourceEnabled(listId)
  const remove = useRemoveReleaseSource(listId)
  const title = volumeTitle(source.provider_title, source.provider_volume_id)
  const meta = volumeMeta(
    source.provider_publisher,
    source.provider_start_year,
    source.provider_issue_count,
  )
  return (
    <li className="flex flex-col gap-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3 sm:flex-row sm:items-center sm:justify-between">
      <div className="min-w-0">
        <p className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">{title}</p>
        {meta && <p className="truncate text-xs text-[var(--theme-text-muted)]">{meta}</p>}
        <p className="text-xs text-[var(--theme-text-muted)]">
          Target series #{source.thread_id} · Last sync: {formatLastSync(source.last_synced_at)}
        </p>
      </div>
      <div className="flex shrink-0 gap-2">
        <button
          type="button"
          aria-pressed={source.enabled}
          aria-label={`${source.enabled ? 'Stop following' : 'Follow'} ${title}`}
          disabled={enable.isPending}
          onClick={() => enable.mutate({ sourceId: source.source_id, enabled: !source.enabled })}
          className="min-h-11 rounded-xl border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
        >
          {enable.isPending ? 'Saving…' : source.enabled ? 'Pause' : 'Resume'}
        </button>
        <button
          type="button"
          aria-label={`Remove release follow for ${title}`}
          disabled={remove.isPending}
          onClick={() => remove.mutate(source.source_id)}
          className="min-h-11 rounded-xl border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-muted)] disabled:opacity-50"
        >
          {remove.isPending ? 'Removing…' : 'Remove'}
        </button>
      </div>
    </li>
  )
}

function CandidateRow({
  listId,
  candidate,
}: {
  listId: number
  candidate: ReadingListReleaseCandidate
}) {
  const follow = useFollowReleaseSource(listId)
  const title = volumeTitle(candidate.provider_title, candidate.provider_volume_id)
  const meta = volumeMeta(
    candidate.provider_publisher,
    candidate.provider_start_year,
    candidate.provider_issue_count,
  )
  return (
    <li className="flex flex-col gap-2 rounded-lg border border-dashed border-[var(--theme-border)] p-3 sm:flex-row sm:items-center sm:justify-between">
      <div className="min-w-0">
        <p className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">{title}</p>
        <p className="truncate text-xs text-[var(--theme-text-muted)]">
          {candidate.thread_title}
          {meta ? ` · ${meta}` : ''}
        </p>
      </div>
      <button
        type="button"
        aria-label={`Follow ${title}`}
        disabled={!candidate.enableable || follow.isPending}
        onClick={() =>
          follow.mutate({
            list_id: listId,
            thread_id: candidate.thread_id,
            external_identity_id: candidate.external_identity_id,
          })
        }
        className="min-h-11 shrink-0 rounded-xl border border-[var(--theme-continuity-accent)] px-3 text-sm font-bold text-[var(--theme-continuity-accent)] disabled:opacity-50"
      >
        {follow.isPending ? 'Following…' : 'Follow'}
      </button>
    </li>
  )
}

/**
 * Release subscriptions for one owned Reading List.
 *
 * Followed volumes stay attached to the List rather than to the retired Plan
 * product, and a reader can pause or stop following without deleting comics or
 * list membership.
 */
export function ReleaseSubscriptionsSection({ listId }: { listId: number }) {
  const sources = useReleaseSources(listId)
  const candidates = useReleaseCandidates(listId)
  const error = sources.error ?? candidates.error
  const hasContent = (sources.data?.length ?? 0) + (candidates.data?.candidates.length ?? 0) > 0

  return (
    <section
      aria-labelledby="release-subscriptions-heading"
      className="rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
    >
      <h2 id="release-subscriptions-heading" className="text-base font-bold text-[var(--theme-text-primary)]">
        New releases
      </h2>
      <p className="mt-1 text-xs text-[var(--theme-text-muted)]">{LIMIT_COPY}</p>
      {error && (
        <p role="alert" className="mt-2 text-sm font-semibold text-[var(--theme-danger)]">
          {error instanceof Error ? error.message : 'Unable to load release subscriptions.'}
        </p>
      )}
      {!hasContent && !sources.isPending && !candidates.isPending && (
        <p className="mt-3 text-sm text-[var(--theme-text-muted)]">
          Add comics from a series with a ComicVine match to this Reading List to follow their new releases.
        </p>
      )}
      {(sources.data?.length ?? 0) > 0 && (
        <ul className="mt-3 space-y-2">
          {sources.data?.map((source) => (
            <SourceRow key={source.source_id} listId={listId} source={source} />
          ))}
        </ul>
      )}
      {(candidates.data?.candidates.length ?? 0) > 0 && (
        <div className="mt-4">
          <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">Available to follow</h3>
          <ul className="mt-2 space-y-2">
            {candidates.data?.candidates.map((candidate) => (
              <CandidateRow
                key={`${candidate.thread_id}:${candidate.external_identity_id}`}
                listId={listId}
                candidate={candidate}
              />
            ))}
          </ul>
        </div>
      )}
    </section>
  )
}
