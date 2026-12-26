import ComicVineSearchDialog from './ComicVineSearchDialog'
import ComicVineMetadataStatus from './ComicVineMetadataStatus'
import { RemoveComicMappingDialog } from './RemoveComicMappingDialog'
import { useComicIssueMapping } from '../hooks/useComicIssueMapping'
import { useExactIssueCoverRefresh } from '../hooks/useExactIssueCoverRefresh'
import type { IssueIdentityResponse } from '../services/api-comicvine'

export interface ComicIssueMappingActionProps {
  /** Canonical owned Issue id, or null for a provider-only entry. */
  issueId: number | null
  /** Series title used as the dialog search seed. */
  threadTitle: string
  issueNumber: string | null
  /** Alternate overall/story number for the same physical comic (#4652). */
  issueNumberAlias?: string | null
  /** Provider's issue number from confirmed identity (#4652). */
  providerIssueNumber?: string | null
  /** Batched identity projection; skips the per-issue identity GET. */
  initialIdentity?: IssueIdentityResponse | null
  /** Whether the identity GET may run when no identity is supplied. */
  fetchEnabled?: boolean
  /** False for provider-only entries: shows Add to ComicPile instead. */
  isOwned?: boolean
  /** Called after confirm/replace/remove so parents can refresh. */
  onMapped?: () => void | Promise<void>
  /** Opens the Add-to-ComicPile flow for provider-only entries. */
  onAddToLibrary?: () => void
  /** Compact treatment for dense rows. */
  compact?: boolean
  /**
   * True only when this exact issue is confirmed but its persisted cover is
   * missing. Renders a standalone exact-ID refresh instead of remapping (#6203).
   * Leave undefined when cover state is unknown so no false repair is offered.
   */
  coverMissing?: boolean
}

const BASE_BUTTON =
  'inline-flex min-h-11 sm:min-h-9 items-center justify-center rounded-lg px-3 text-xs font-bold transition-colors disabled:opacity-50'

/**
 * Shared ComicVine mapping control for every owned issue card (#4450).
 *
 * An unmapped owned issue always exposes a visible `Map comic` action next to
 * the reading actions — never hidden behind an overflow menu. Mapped issues
 * show a `Mapped` badge with `Change mapping` and a remove affordance, and
 * ambiguous candidates show `Review mapping`. Provider-only entries offer
 * `Add to ComicPile` instead and never call the owner-scoped mapping
 * mutation. The search dialog mounts only after the reader opens it, so
 * rendered lists issue no provider search. Mapping is optional for reading:
 * a failed identity lookup renders a non-blocking status with Retry and
 * never disables the parent card's Read/Rate actions.
 */
export default function ComicIssueMappingAction({
  issueId,
  threadTitle,
  issueNumber,
  issueNumberAlias,
  providerIssueNumber,
  initialIdentity,
  fetchEnabled,
  isOwned = true,
  onMapped,
  onAddToLibrary,
  compact = false,
  coverMissing,
}: ComicIssueMappingActionProps) {
  // Only a canonical owned issue may enter the owner-scoped mapping workflow.
  // A provider-only reference or a legacy placeholder id must never trigger an
  // identity lookup or open a dialog that could map a different comic.
  const ownedIssueId =
    isOwned && issueId != null && Number.isInteger(issueId) && issueId > 0 ? issueId : null
  const mapping = useComicIssueMapping({
    issueId: ownedIssueId,
    threadTitle,
    issueNumber,
    initialIdentity,
    fetchEnabled,
    isOwned,
    onMapped,
  })
  // Standalone exact-ID repair: only a confirmed issue with a genuinely
  // missing cover offers it. It never enters the mapping/remap dialog.
  const coverRefreshEnabled = mapping.isMapped && coverMissing === true && ownedIssueId != null
  const coverRefresh = useExactIssueCoverRefresh({
    issueId: ownedIssueId,
    identity: mapping.identity?.comicvine_issue_id ?? null,
    enabled: coverRefreshEnabled,
  })

  if (!isOwned) {
    return (
      <span className="inline-flex items-center gap-2" data-testid="comic-mapping-action" data-mapping-scope="provider-only">
        <button
          type="button"
          onClick={onAddToLibrary}
          className={`${BASE_BUTTON} border border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)]`}
        >
          Add to ComicPile
        </button>
      </span>
    )
  }

  const alias = issueNumberAlias?.trim()
  const providerNum = providerIssueNumber?.trim()
  const showAlias = alias && issueNumber && alias.toLowerCase() !== issueNumber.toLowerCase()
  const showProvider = providerNum && issueNumber && providerNum.toLowerCase() !== issueNumber.toLowerCase() && (!showAlias || providerNum.toLowerCase() !== alias!.toLowerCase())
  const numberSuffix = issueNumber
    ? `#${issueNumber}${showAlias ? ` (${alias})` : ''}${showProvider ? ` [CV #${providerNum}]` : ''}`
    : null
  const issueLabel = numberSuffix ? `issue ${numberSuffix}` : 'this issue'
  const statusDot = mapping.isMapped ? 'bg-[var(--theme-comic-accent)]' : 'bg-[var(--theme-text-dim)]'
  const statusText =
    mapping.status === 'mapped'
      ? 'Matched'
      : mapping.status === 'ambiguous'
        ? 'ComicVine match needs review'
        : mapping.status === 'error'
          ? 'ComicVine match status unavailable'
          : mapping.isLoading
            ? 'Checking ComicVine match…'
            : 'Not matched'

  return (
    <span className="inline-flex flex-wrap items-center gap-2" data-testid="comic-mapping-action">
      <span
        data-testid="comic-mapping-status"
        data-mapping-status={mapping.isMapped ? 'linked' : 'unlinked'}
        className={`inline-flex min-h-6 items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-semibold ${
          mapping.isMapped
            ? 'border-[var(--theme-comic-accent)]/30 text-[var(--theme-comic-accent)]'
            : 'border-[var(--theme-border)] text-[var(--theme-text-dim)]'
        }`}
      >
        <span aria-hidden="true" className={`h-1.5 w-1.5 rounded-full ${statusDot}`} />
        {statusText}
      </span>

      {mapping.isError && (
        <button
          type="button"
          onClick={() => void mapping.fetchIdentity()}
          data-testid="comic-mapping-retry"
          className={`${BASE_BUTTON} border border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)]`}
        >
          Retry
        </button>
      )}

      {!mapping.isMapped && !mapping.isLoading && (
        <button
          type="button"
          onClick={() => mapping.openMappingDialog('confirm')}
          data-testid="comic-mapping-map"
          aria-label={`Match ${issueLabel} to ComicVine`}
          className={`${BASE_BUTTON} border border-[var(--theme-border)] text-[var(--theme-comic-accent)] hover:bg-[var(--theme-bg-hover)]`}
        >
          {mapping.isAmbiguous ? 'Review ComicVine match' : compact ? 'Match' : 'Match comic'}
        </button>
      )}

      {mapping.isMapped && (
        <>
          <button
            type="button"
            onClick={() => mapping.openMappingDialog('replace')}
            data-testid="comic-mapping-change"
            aria-label={`Change ComicVine match for ${issueLabel}`}
            className={`${BASE_BUTTON} border border-[var(--theme-border)] text-[var(--theme-comic-accent)] hover:bg-[var(--theme-bg-hover)]`}
          >
            {compact ? 'Change' : 'Change ComicVine match'}
          </button>
          <button
            type="button"
            onClick={mapping.openRemoveDialog}
            data-testid="comic-mapping-remove"
            aria-label={`Remove ComicVine match for ${issueLabel}`}
            className={`${BASE_BUTTON} text-[var(--theme-text-muted)] hover:text-[var(--theme-danger)]`}
          >
            Remove
          </button>
        </>
      )}

      {coverRefreshEnabled && (
        <span className="inline-flex flex-wrap items-center gap-2" data-testid="comic-mapping-cover-repair">
          {coverRefresh.presentation == null && (
            <button
              type="button"
              onClick={() => void coverRefresh.retry()}
              disabled={coverRefresh.isHydrating}
              data-testid="comic-mapping-refresh-cover"
              aria-label={`Refresh ComicVine cover and details for ${issueLabel}`}
              className={`${BASE_BUTTON} border border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)]`}
            >
              {coverRefresh.isHydrating ? 'Refreshing…' : 'Refresh cover'}
            </button>
          )}
          <ComicVineMetadataStatus state={coverRefresh} />
        </span>
      )}

      {mapping.isSearchDialogOpen && ownedIssueId != null && (
        <ComicVineSearchDialog
          isOpen
          issueId={ownedIssueId}
          threadTitle={threadTitle}
          issueNumber={issueNumber}
          issueNumberAlias={issueNumberAlias}
          providerIssueNumber={providerIssueNumber}
          mode={mapping.searchMode}
          onClose={mapping.closeSearchDialog}
          onConfirmed={mapping.handleIdentityConfirmed}
        />
      )}

      <RemoveComicMappingDialog mapping={mapping} issueLabel={issueLabel} />
    </span>
  )
}
