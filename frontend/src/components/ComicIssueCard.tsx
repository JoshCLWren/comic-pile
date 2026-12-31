import { focusRatingPanel } from './focusRatingPanel'
import { useId, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { rememberIssueCover } from '../query/cacheEffects'
import ImageWithLoading from './ImageWithLoading'
import ComicIssueMappingAction from './ComicIssueMappingAction'
import { useIssueCover } from '../hooks/useIssueCover'
import { useComicIssueActions } from '../hooks/useComicIssueActions'
import { invalidateIssueCards } from '../query/cacheEffects'
import type { IssueCard, IssueReadRateResponse } from '../services/issueCardsApi'
import { buildIdentity } from './issueCardMappingIdentity'
import { getApiErrorDetail } from '../utils/apiError'
import { coverUrlForDisplay, type CoverDisplaySize } from '../utils/coverImageSource'
import { comicVineIssueUrl } from '../utils/comicVineIssueLink'
import { ComicIssueRatingSlider } from './ComicIssueRatingSlider'
import StopReadingSeriesAction from './StopReadingSeriesAction'

export { ComicIssueRatingSlider } from './ComicIssueRatingSlider'

/** Responsive presentation variants of one underlying card implementation. */
export type ComicIssueCardVariant = 'compact' | 'standard' | 'featured'

/** Props for the source-scoped cover artwork state. */
interface ComicIssueCoverArtworkProps {
  coverImageUrl: string | null
  coverPending: boolean
  threadTitle: string
  issueNumber: string
  eager: boolean
  displaySize: CoverDisplaySize
  imageClassName: string
  altText?: string
  onImageLoad?: (img: HTMLImageElement, displayUrl: string) => void
  onImageError?: () => void
  placeholderTestId: string
  children?: ReactNode
}

function ComicIssueCoverArtwork({
  coverImageUrl,
  coverPending,
  threadTitle,
  issueNumber,
  eager,
  displaySize,
  imageClassName,
  altText,
  onImageLoad,
  onImageError,
  placeholderTestId,
  children,
}: ComicIssueCoverArtworkProps) {
  const [failedUrl, setFailedUrl] = useState<string | null>(null)
  const displayUrl = coverUrlForDisplay(coverImageUrl, displaySize)
  const hasCover = displayUrl != null && displayUrl !== '' && failedUrl !== displayUrl
  const issueLabel = issueNumber ? `${threadTitle} #${issueNumber}` : threadTitle

  return (
    <>
      {hasCover ? (
        <ImageWithLoading
          src={displayUrl ?? ''}
          alt={altText ?? `Cover for ${issueLabel}`}
          loading={eager ? 'eager' : 'lazy'}
          className={imageClassName}
          onLoad={(img) => onImageLoad?.(img, displayUrl ?? '')}
          onError={() => {
            if (displayUrl) setFailedUrl(displayUrl)
            onImageError?.()
          }}
        />
      ) : coverPending ? (
        <div className="h-full w-full" data-testid={placeholderTestId} aria-hidden="true" />
      ) : (
        <div
          className="flex h-full w-full flex-col items-center justify-center gap-1 p-1 text-center"
          data-testid={placeholderTestId}
          aria-label={`No cover for ${issueLabel}`}
        >
          <span className="text-xs text-[var(--theme-text-dim)]">
            No cover
          </span>
        </div>
      )}
      {hasCover && children}
    </>
  )
}

/**
 * The provider CDN image at the smallest size that fits its display. Compact
 * frames request Comic Vine's `scale_small` asset and larger frames
 * `scale_medium`; only full-size art keeps `original`. No runtime processing,
 * proxying or rehosting is introduced, and non-Comic Vine URLs keep their exact
 * wire value.
 */
export function ComicIssueCover({
  coverImageUrl,
  coverPending = false,
  threadTitle,
  issueNumber,
  variant = 'standard',
  frameClassName,
  frameStyle,
  /** The frame keeps its geometry; the artwork is proportionally contained in
   *  it, so surrounding layout can never squeeze or stretch a cover (#6329). */
  imageClassName = 'h-full w-full object-contain',
  altText,
  testId = 'comic-issue-cover',
  placeholderTestId = 'comic-issue-cover-placeholder',
  onImageLoad,
  onImageError,
  children,
  issueId,
}: {
  coverImageUrl: string | null
  /** Metadata has not resolved for this issue, so absence is not confirmed. */
  coverPending?: boolean
  threadTitle: string
  issueNumber: string
  variant?: ComicIssueCardVariant
  /** Optional host geometry for Roll; only the provider's size variant changes. */
  frameClassName?: string
  frameStyle?: CSSProperties
  imageClassName?: string
  /** Featured Roll art is decorative because the exact title is adjacent. */
  altText?: string
  testId?: string
  placeholderTestId?: string
  onImageLoad?: (img: HTMLImageElement) => void
  onImageError?: () => void
  children?: ReactNode
  /** Issue id to record when this URL is first loaded, for cache-only reuse. */
  issueId?: number | null
}) {
  const sizeClass =
    variant === 'featured'
      ? 'w-36 sm:w-44'
      : variant === 'compact'
        ? 'w-12'
        : 'w-16 sm:w-20'
  const eager = variant === 'featured'
  const queryClient = useQueryClient()
  const artworkKey = JSON.stringify([issueId ?? [threadTitle, issueNumber], coverUrlForDisplay(coverImageUrl, variant)])

  return (
    <div
      className={`relative ${frameClassName ?? sizeClass} shrink-0 overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)]`}
      style={frameStyle ?? { aspectRatio: '2 / 3' }}
      data-testid={testId}
    >
      <ComicIssueCoverArtwork
        key={artworkKey}
        coverImageUrl={coverImageUrl}
        coverPending={coverPending}
        threadTitle={threadTitle}
        issueNumber={issueNumber}
        eager={eager}
        displaySize={variant}
        imageClassName={imageClassName}
        altText={altText}
        onImageLoad={(img, loadedUrl) => {
          if (issueId != null) rememberIssueCover(queryClient, issueId, loadedUrl)
          onImageLoad?.(img)
        }}
        onImageError={onImageError}
        placeholderTestId={placeholderTestId}
      >
        {children}
      </ComicIssueCoverArtwork>
    </div>
  )
}

/** Canonical identity line: series, authored/alternate numbers, read/rating state. */
export function ComicIssueIdentity({
  threadTitle,
  issueNumber,
  issueNumberAlias,
  status,
  rating,
  variant = 'standard',
  heading = false,
  headingTestId,
  showStatus = true,
}: {
  threadTitle: string
  issueNumber: string
  issueNumberAlias?: string | null
  status: 'read' | 'unread'
  rating: number | null
  variant?: ComicIssueCardVariant
  /** Roll is a featured heading; its completion state lives in DecisionCard. */
  heading?: boolean
  headingTestId?: string
  showStatus?: boolean
}) {
  const titleClass = variant === 'featured' ? 'text-xl' : 'text-sm'
  const Title = heading ? 'h2' : 'p'
  const alias = issueNumberAlias?.trim()
  const showAlias = alias && alias.toLowerCase() !== issueNumber.trim().toLowerCase()
  return (
    <div className="min-w-0">
      <Title data-testid={headingTestId} className={`break-words ${heading ? 'font-black' : 'font-bold'} leading-snug text-[var(--theme-text-primary)] ${titleClass}`}>
        {threadTitle}{' '}
        <span className="text-[var(--theme-comic-accent)]">#{issueNumber}</span>
        {showAlias && (
          <>
            {' '}
            <span className="text-[var(--theme-text-muted)]" data-testid="comic-issue-alias-number">
              ({alias})
            </span>
          </>
        )}
      </Title>
      {showStatus && <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
        {status === 'read' ? (
          <>
            <span className="font-semibold text-[var(--theme-success)]">Read</span>
            {rating != null && <span> · Rated {rating}</span>}
          </>
        ) : (
          <span className="font-semibold text-[var(--theme-text-dim)]">Unread</span>
        )}
      </p>}
    </div>
  )
}

/** Advisory-only Reading List/CBL context. It never gates the manual actions. */
export function ComicIssueAvailability({ advisory }: { advisory: string | null | undefined }) {
  if (!advisory) return null
  return (
    <p className="text-xs text-[var(--theme-continuity-accent)]" data-testid="comic-issue-availability">
      {advisory}
    </p>
  )
}

/**
 * Shared 0.5–5.0 rating slider. DecisionCard (Roll) and the manual editor both
 * render this control; each surface states its own committed effects — a Roll
 * completion also repositions the queue, a direct save never does (#8338).
 */
export interface ComicIssueCardProps {
  /** Canonical owned issue id — every surface of this card refers to it. */
  issueId: number
  /** Batched owner-scoped projection; enriches cover/rating/mapping when present. */
  card?: IssueCard | null
  /** Fallbacks from the owning list/thread payload while the batch loads. */
  threadTitle: string
  issueNumber: string
  /** Alternate overall/story number (#4652) when known outside the card batch. */
  issueNumberAlias?: string | null
  status: 'read' | 'unread'
  rating?: number | null
  variant?: ComicIssueCardVariant
  /** Non-blocking reading-order note ("Normally follows B.P.R.D."). */
  advisory?: string | null
  /** Extra row-local slot (tags, credits, gate widgets) preserved by callers. */
  children?: ReactNode
  /** Notified after a committed mutation so parents can reconcile snapshots. */
  onMutated?: (response: IssueReadRateResponse) => void
  /** Notified after a deliberate read-and-rate save completes on this issue. */
  onReadSaved?: (response: IssueReadRateResponse) => void
  /** Request the shared provider/tag reading details when an editor opens. */
  onReadingDetailsRequest?: () => void
  /** Hide the mapping control (provider-only entries use Add to ComicPile instead). */
  showMapping?: boolean
  /** Host already renders the single visible title/status for this exact issue. */
  hideIdentity?: boolean
  /**
   * Hide the local cover when the host already renders the provider art for
   * this exact issue (the manual read view mirrors the post-roll pillar).
   */
  showCover?: boolean
  /** Opens the Add-to-ComicPile flow for provider-only entries. */
  onAddToLibrary?: () => void
  isOwned?: boolean
  /**
   * Stack the direct actions full-width in a narrow container (the
   * cover-forward direct-read panel on mobile). Intrinsic-width buttons return
   * once the surrounding `@container` is wide enough.
   */
  actionsFullWidth?: boolean
  /**
   * Host already owns the series-level Stop reading action (a Reading List
   * entry card next to this issue card), so the shared card does not repeat it.
   */
  beforeMapping?: ReactNode
  readerActionProvided?: boolean
  showStopReading?: boolean
}

/**
 * The single issue-centered card family for direct reading (#4444).
 *
 * Read now, Rate / Mark read, Edit rating and Mark unread act on this exact
 * issue through the shared `useComicIssueActions` write path. The actions are
 * never disabled by availability, blocked, hold, inactive, excluded, later or
 * queue membership. Opening the editor writes nothing; Save commits one direct
 * write: a committed rating steps the die and refreshes reading state wherever
 * the read started (#8338), while the queue placement and any pending Roll
 * offer stay unchanged. The mapping control (#4450) is composed when
 * `showMapping` so an unmapped issue stays readable. It remains available
 * while the rating editor is open; mapping refreshes never replace the draft.
 */
export function ComicIssueCard({
  issueId,
  card: suppliedCard,
  threadTitle,
  issueNumber,
  issueNumberAlias,
  status,
  rating,
  variant = 'standard',
  advisory,
  children,
  onMutated,
  onReadSaved,
  onReadingDetailsRequest,
  showMapping = true,
  hideIdentity = false,
  showCover = true,
  onAddToLibrary,
  isOwned = true,
  actionsFullWidth = false,
  showStopReading = true,
  beforeMapping,
  readerActionProvided = false,
}: ComicIssueCardProps) {
  const queryClient = useQueryClient()
  // Each card instance owns stable, unique ids for its slider controls so
  // aria-describedby never points at another card's value element.
  const baseId = useId()
  const ratingInputId = `${baseId}-input`
  const ratingValueId = `${baseId}-value`
  const ratingReasonId = `${baseId}-rating-reason`
  const actions = useComicIssueActions(issueId, { onMutated })
  const savingRef = useRef(false)
  const [editor, setEditor] = useState<{ mode: 'read' | 'edit'; draftRating: number | null } | null>(null)

  const card = suppliedCard?.issue_id === issueId ? suppliedCard : undefined
  const coverPending = isOwned && card == null
  const cachedCover = useIssueCover(coverPending && showCover ? issueId : null)
  const resolvedTitle = card?.thread_title || threadTitle
  const resolvedNumber = card?.issue_number || issueNumber
  const resolvedAlias = card?.issue_number_alias ?? issueNumberAlias ?? null
  const resolvedProviderNumber = card?.provider_issue_number ?? null
  const resolvedStatus = (card?.status ?? status) === 'read' ? 'read' : 'unread'
  const resolvedRating = card?.rating ?? rating ?? null
  const coverImageUrl = card ? card.cover_image_url ?? null : cachedCover
  const aliasLabel = resolvedAlias && resolvedAlias.toLowerCase() !== resolvedNumber.toLowerCase() ? ` (${resolvedAlias})` : ''
  const issueLabel = `${resolvedTitle} #${resolvedNumber}${aliasLabel}`

  /** Open the in-card rating editor without writing anything. */
  function openEditor(mode: 'read' | 'edit') {
    actions.reset()
    onReadingDetailsRequest?.()
    setEditor({ mode, draftRating: resolvedRating })
  }

  /** Commit the editor as one direct write (read+rate or rating correction). */
  async function handleSave() {
    // Save is disabled while no rating is picked; the write path refuses too,
    // so no default can ever reach the mutation. The ref closes the same-tick
    // double-activation gap before React renders the disabled button.
    if (!editor || editor.draftRating === null || actions.isPending || savingRef.current) return
    savingRef.current = true
    const mode = editor.mode
    try {
      const response = mode === 'edit'
        ? await actions.updateRating(editor.draftRating)
        : await actions.markReadAndRate(editor.draftRating)
      setEditor(null)
      if (mode === 'read') onReadSaved?.(response)
    } catch {
      // The mutation owns the error state; the editor stays open with Retry.
    } finally {
      savingRef.current = false
    }
  }

  /** Explicit unread correction, distinct from a rating edit. */
  async function handleMarkUnread() {
    if (actions.isPending) return
    try {
      await actions.markUnread()
    } catch {
      // Error renders below.
    }
  }

  const primaryClass =
    'inline-flex min-h-11 items-center justify-center rounded-xl bg-[var(--theme-primary-action)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-50'
  const secondaryClass =
    'inline-flex min-h-11 items-center justify-center rounded-lg px-3 text-sm font-bold text-[var(--theme-primary-action)] transition-colors hover:underline disabled:opacity-50'
  // The direct-read panel is one column on a phone: stack its actions so each
  // target spans the card instead of wrapping at intrinsic width. The
  // surrounding `@container` restores the inline row once it is wide enough.
  const actionRowClass = actionsFullWidth
    ? 'mt-2 grid grid-cols-1 gap-2 @md:flex @md:flex-wrap @md:items-start @md:gap-1'
    : 'mt-2 flex flex-wrap items-start gap-1'
  const actionButtonClass = (base: string) =>
    actionsFullWidth ? `${base} w-full @md:w-auto` : base

  const identityForMapping = buildIdentity(card, resolvedTitle)
  const horizontal = variant !== 'featured'
  const providerIdentityUrl = card?.has_confirmed_identity
    ? comicVineIssueUrl(card.comicvine_issue_id)
    : null
  // The series-level stop targets the exact owned thread the batch names;
  // without a card there is no canonical thread to stop.
  const stopThreadId = isOwned && showStopReading ? card?.thread_id ?? null : null

  return (
    <article
      className={`surface-panel rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3 ${horizontal ? '' : 'space-y-3'}`}
      aria-label={`Issue ${issueLabel}`}
      data-testid="comic-issue-card"
      data-variant={variant}
    >
      <div className={horizontal ? 'flex items-start gap-3' : ''}>
        <div className={horizontal ? 'flex min-w-0 flex-1 items-start gap-3' : 'flex items-start gap-3'}>
          {showCover && (
            <ComicIssueCover
              coverImageUrl={coverImageUrl}
              coverPending={coverPending}
              issueId={issueId}
              threadTitle={resolvedTitle}
              issueNumber={resolvedNumber}
              variant={variant}
            />
          )}
          <div className="min-w-0 flex-1 space-y-1">
            {!hideIdentity && (
              <ComicIssueIdentity
                threadTitle={resolvedTitle}
                issueNumber={resolvedNumber}
                issueNumberAlias={resolvedAlias}
                status={resolvedStatus}
                rating={resolvedRating}
                variant={variant}
              />
            )}
            <ComicIssueAvailability advisory={advisory} />
            {card?.has_confirmed_identity && card.comicvine_issue_id && (
              <p className="text-[11px] text-[var(--theme-text-muted)]" data-testid="comic-issue-provider-identity">
                {providerIdentityUrl ? (
                  <a
                    href={providerIdentityUrl}
                    target="_blank"
                    rel="noreferrer"
                    className="underline hover:text-[var(--theme-text-primary)]"
                  >
                    View on ComicVine
                  </a>
                ) : (
                  <>ComicVine</>
                )}
              </p>
            )}
            {children}
          </div>
        </div>
      </div>

      {!editor ? (
        <div className={actionRowClass} data-testid="comic-issue-actions">
          {!isOwned ? null : resolvedStatus !== 'read' ? (
            <>
              {!readerActionProvided && <button
                type="button"
                onClick={() => openEditor('read')}
                disabled={actions.isPending}
                className={actionButtonClass(primaryClass)}
              >
                Read now
              </button>}
              <button
                type="button"
                onClick={() => openEditor('read')}
                disabled={actions.isPending}
                className={actionButtonClass(secondaryClass)}
              >
                Rate / Mark read
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                onClick={() => openEditor('edit')}
                disabled={actions.isPending}
                className={actionButtonClass(secondaryClass)}
              >
                Edit rating
              </button>
              <button
                type="button"
                onClick={() => void handleMarkUnread()}
                disabled={actions.isPending}
                className={actionButtonClass(secondaryClass)}
              >
                {actions.isPending ? 'Saving…' : 'Mark unread'}
              </button>
            </>
          )}
          {stopThreadId != null && (
            <StopReadingSeriesAction
              threadId={stopThreadId}
              seriesTitle={resolvedTitle}
              className={actionButtonClass(secondaryClass)}
            />
          )}
        </div>
      ) : (
        <div tabIndex={-1} ref={readerActionProvided ? focusRatingPanel : undefined} className="mt-2 space-y-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-hover)] p-3" data-testid="comic-issue-rating-editor">
          <p className="text-sm font-bold text-[var(--theme-text-primary)]">
            {editor.mode === 'edit' ? `Edit rating for ${issueLabel}` : `Rate ${issueLabel}`}
          </p>
          <div className="flex items-center gap-3">
            <ComicIssueRatingSlider
              inputId={ratingInputId}
              valueId={ratingValueId}
              value={editor.draftRating}
              onChange={(raw) => {
                const draftRating = Number(raw)
                setEditor((current) => (current ? { ...current, draftRating } : current))
              }}
              disabled={actions.isPending}
            />
          </div>
          <div className={actionsFullWidth ? 'grid grid-cols-1 gap-2 @md:flex @md:flex-wrap @md:items-center' : 'flex flex-wrap items-center gap-2'}>
            <button
              type="button"
              onClick={() => void handleSave()}
              disabled={actions.isPending || editor.draftRating === null}
              aria-describedby={editor.draftRating === null ? ratingReasonId : undefined}
              className={actionButtonClass(primaryClass)}
            >
              {actions.isPending ? 'Saving…' : editor.mode === 'edit' ? 'Save rating' : 'Mark read & save'}
            </button>
            <button
              type="button"
              onClick={() => setEditor(null)}
              disabled={actions.isPending}
              className={actionButtonClass('inline-flex min-h-11 items-center justify-center rounded-lg border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] disabled:opacity-50')}
            >
              Cancel
            </button>
          </div>
          <p className="text-xs text-[var(--theme-text-dim)]" data-testid="comic-issue-rating-effect">
            Saving a rating updates your die, reading order and My Comics.
          </p>
          {editor.draftRating === null && (
            <p id={ratingReasonId} className="text-xs font-bold text-[var(--theme-text-muted)]">Pick a rating first.</p>
          )}
        </div>
      )}
      {beforeMapping}
      {showMapping && (
        <div className="mt-2 flex flex-wrap items-start gap-1" data-testid="comic-issue-mapping">
          <ComicIssueMappingAction
            issueId={isOwned ? issueId : null}
            threadTitle={resolvedTitle}
            issueNumber={resolvedNumber}
            issueNumberAlias={resolvedAlias}
            providerIssueNumber={resolvedProviderNumber}
            initialIdentity={identityForMapping}
            fetchEnabled={card != null}
            isOwned={isOwned}
            compact={variant === 'compact'}
            coverMissing={card != null ? card.has_confirmed_identity && !card.cover_image_url : undefined}
            onAddToLibrary={onAddToLibrary}
            onMapped={() => invalidateIssueCards(queryClient)}
          />
        </div>
      )}

      {actions.isError && (
        <p role="alert" className="mt-2 text-sm text-[var(--theme-error)]">
          {getApiErrorDetail(actions.error) || 'Could not save. Your rating was not recorded — try again.'}
          <button
            type="button"
            onClick={() => {
              if (editor) void handleSave()
              else void handleMarkUnread()
            }}
            className="ml-2 font-bold underline"
          >
            Retry
          </button>
        </p>
      )}
    </article>
  )
}
