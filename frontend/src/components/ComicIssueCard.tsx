import { useId, useState, type CSSProperties, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { rememberIssueCover } from '../query/cacheEffects'
import ImageWithLoading from './ImageWithLoading'
import ComicIssueMappingAction from './ComicIssueMappingAction'
import { useComicIssueActions } from '../hooks/useComicIssueActions'
import { invalidateIssueCards } from '../query/cacheEffects'
import type { IssueCard, IssueReadRateResponse } from '../services/issueCardsApi'
import type { IssueIdentityResponse } from '../services/api-comicvine'
import { getApiErrorDetail } from '../utils/apiError'
import { coverUrlForDisplay, type CoverDisplaySize } from '../utils/coverImageSource'
import { DIRECT_RATING_DEFAULT } from './comicIssueRatingScale'

/** Responsive presentation variants of one underlying card implementation. */
export type ComicIssueCardVariant = 'compact' | 'standard' | 'featured'

/** Props for the source-scoped cover artwork state. */
interface ComicIssueCoverArtworkProps {
  coverImageUrl: string | null
  threadTitle: string
  issueNumber: string
  eager: boolean
  displaySize: CoverDisplaySize
  imageClassName: string
  altText?: string
<<<<<<< HEAD
  onImageLoad?: (img: HTMLImageElement) => void
=======
  onImageLoad?: (img: HTMLImageElement, displayUrl: string) => void
>>>>>>> origin/main
  onImageError?: () => void
  placeholderTestId: string
  children?: ReactNode
}

function ComicIssueCoverArtwork({
  coverImageUrl,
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
<<<<<<< HEAD
          onLoad={onImageLoad}
          onError={() => {
            setFailedUrl(coverImageUrl)
=======
          onLoad={(img) => onImageLoad?.(img, displayUrl ?? '')}
          onError={() => {
            if (displayUrl) setFailedUrl(displayUrl)
>>>>>>> origin/main
            onImageError?.()
          }}
        />
      ) : (
        <div
          className="flex h-full w-full flex-col items-center justify-center gap-1 p-1 text-center"
          data-testid={placeholderTestId}
          aria-label={`No cover for ${issueLabel}`}
        >
          <span className="text-[10px] font-black uppercase tracking-wider text-[var(--theme-text-dim)]">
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
  threadTitle,
  issueNumber,
  variant = 'standard',
  frameClassName,
  frameStyle,
  imageClassName = 'h-full w-full',
  altText,
  testId = 'comic-issue-cover',
  placeholderTestId = 'comic-issue-cover-placeholder',
  onImageLoad,
  onImageError,
  children,
  issueId,
}: {
  coverImageUrl: string | null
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
  const artworkKey = JSON.stringify([coverImageUrl, threadTitle, issueNumber])

  return (
    <div
      className={`relative ${frameClassName ?? sizeClass} shrink-0 overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)]`}
      style={frameStyle ?? { aspectRatio: '2 / 3' }}
      data-testid={testId}
    >
      <ComicIssueCoverArtwork
        key={artworkKey}
        coverImageUrl={coverImageUrl}
        threadTitle={threadTitle}
        issueNumber={issueNumber}
        eager={eager}
        displaySize={variant}
        imageClassName={imageClassName}
        altText={altText}
<<<<<<< HEAD
        onImageLoad={onImageLoad}
=======
        onImageLoad={(img, loadedUrl) => {
          if (issueId != null) rememberIssueCover(queryClient, issueId, loadedUrl)
          onImageLoad?.(img)
        }}
>>>>>>> origin/main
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
  providerIssueNumber,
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
  providerIssueNumber?: string | null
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
  const providerNumber = providerIssueNumber?.trim()
  const showAlias = alias && alias.toLowerCase() !== issueNumber.trim().toLowerCase()
  const showProvider = providerNumber && providerNumber.toLowerCase() !== issueNumber.trim().toLowerCase() && (!showAlias || providerNumber.toLowerCase() !== alias!.toLowerCase())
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
      {showProvider && (
        <p className="mt-0.5 text-[11px] text-[var(--theme-text-dim)]" data-testid="comic-issue-provider-number">
          Provider #{providerNumber}
        </p>
      )}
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

/** Advisory-only Option E/CBL context. It never gates the manual actions. */
export function ComicIssueAvailability({ advisory }: { advisory: string | null | undefined }) {
  if (!advisory) return null
  return (
    <p className="text-xs italic text-[var(--theme-continuity-accent)]" data-testid="comic-issue-availability">
      {advisory}
    </p>
  )
}

/**
 * Shared 0.5–5.0 rating slider. DecisionCard (Roll) and the manual editor both
 * render this control; the die/queue consequence copy stays in DecisionCard
 * so manual mode never promises Roll-only effects.
 */
export function ComicIssueRatingSlider({
  value,
  onChange,
  disabled = false,
  inputId = 'comic-issue-rating-input',
  valueId = 'comic-issue-rating-value',
  describedBy,
  showScaleNote = true,
  showValue = true,
}: {
  value: number
  onChange: (value: string) => void
  disabled?: boolean
  inputId?: string
  valueId?: string
  /** Overrides the default "value" description for hosts with richer context. */
  describedBy?: string
  showScaleNote?: boolean
  /** Hosts that render their own big rating readout set this to false. */
  showValue?: boolean
}) {
  const fillPct = Math.min(100, Math.max(0, ((value - 0.5) / (5.0 - 0.5)) * 100))
  const resolvedDescribedBy = describedBy ?? (showValue ? valueId : undefined)
  return (
    <div className="min-w-0 flex-1 space-y-1">
      {showValue && (
        <p className="text-3xl font-black leading-none text-[var(--theme-personal-accent)]" id={valueId}>
          {value.toFixed(1)}
        </p>
      )}
      <input
        type="range"
        id={inputId}
        name="rating"
        min="0.5"
        max="5.0"
        step="0.5"
        value={value}
        disabled={disabled}
        className="rating-slider h-4 w-full disabled:opacity-50"
        // SAFETY: the custom property is read by the slider fill gradient, not by React's CSSProperties
        style={{ '--slider-fill': `${fillPct}%` } as CSSProperties}
        aria-label="Rating from 0.5 to 5.0 in steps of 0.5"
        aria-describedby={resolvedDescribedBy}
        onChange={(event) => onChange(event.target.value)}
      />
      {showScaleNote && <p className="text-[11px] text-[var(--theme-text-dim)]">0.5 – 5.0 in half steps</p>}
    </div>
  )
}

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
  /** Request the shared provider/tag reading details when an editor opens. */
  onReadingDetailsRequest?: () => void
  /** Hide the mapping control (provider-only entries use Add to ComicPile instead). */
  showMapping?: boolean
  /**
   * Hide the local cover when the host already renders the provider art for
   * this exact issue (the manual read view mirrors the post-roll pillar).
   */
  showCover?: boolean
  /** Opens the Add-to-ComicPile flow for provider-only entries. */
  onAddToLibrary?: () => void
  isOwned?: boolean
}

/** Build a minimal identity projection for the mapping action from the card batch. */
function buildIdentity(card: IssueCard | null | undefined, threadTitle: string): IssueIdentityResponse | undefined {
  if (!card) return undefined
  const state = card.mapping_state.trim().toLowerCase()
  return {
    issue_id: card.issue_id,
    thread_id: card.thread_id,
    thread_title: card.thread_title || threadTitle,
    has_confirmed_identity: card.has_confirmed_identity,
    comicvine_issue_id: card.comicvine_issue_id ?? null,
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: !card.has_confirmed_identity && state !== 'unmapped' && state !== 'none',
  }
}

/**
 * The single issue-centered card family for direct reading (#4444).
 *
 * Read now, Rate / Mark read, Edit rating and Mark unread act on this exact
 * issue through the shared `useComicIssueActions` write path. The actions are
 * never disabled by availability, blocked, hold, inactive, excluded, later or
 * queue membership. Opening the editor writes nothing; Save commits one direct
 * write with no die/queue effects. The mapping control (#4450) is composed
 * when `showMapping` so an unmapped issue stays readable. It remains available
 * while the rating editor is open; mapping refreshes never replace the draft.
 */
export function ComicIssueCard({
  issueId,
  card,
  threadTitle,
  issueNumber,
  issueNumberAlias,
  status,
  rating,
  variant = 'standard',
  advisory,
  children,
  onMutated,
  onReadingDetailsRequest,
  showMapping = true,
  showCover = true,
  onAddToLibrary,
  isOwned = true,
}: ComicIssueCardProps) {
  const queryClient = useQueryClient()
  // Each card instance owns stable, unique ids for its slider controls so
  // aria-describedby never points at another card's value element.
  const baseId = useId()
  const ratingInputId = `${baseId}-input`
  const ratingValueId = `${baseId}-value`
  const actions = useComicIssueActions(issueId, { onMutated })
  const [editor, setEditor] = useState<{ mode: 'read' | 'edit'; draftRating: number } | null>(null)
  const [aliasEditor, setAliasEditor] = useState<{ draft: string } | null>(null)

  const resolvedTitle = card?.thread_title || threadTitle
  const resolvedNumber = card?.issue_number || issueNumber
  const resolvedAlias = card?.issue_number_alias ?? issueNumberAlias ?? null
  const resolvedProviderNumber = card?.provider_issue_number ?? null
  const resolvedStatus = (card?.status ?? status) === 'read' ? 'read' : 'unread'
  const resolvedRating = card?.rating ?? rating ?? null
  const coverImageUrl = card?.cover_image_url ?? null
  const aliasLabel = resolvedAlias && resolvedAlias.toLowerCase() !== resolvedNumber.toLowerCase() ? ` (${resolvedAlias})` : ''
  const issueLabel = `${resolvedTitle} #${resolvedNumber}${aliasLabel}`

  /** Open the in-card rating editor without writing anything. */
  function openEditor(mode: 'read' | 'edit') {
    actions.reset()
    onReadingDetailsRequest?.()
    setAliasEditor(null)
    setEditor({ mode, draftRating: resolvedRating ?? DIRECT_RATING_DEFAULT })
  }

  /** Commit the editor as one direct write (read+rate or rating correction). */
  async function handleSave() {
    if (!editor || actions.isPending) return
    try {
      if (editor.mode === 'edit') {
        await actions.updateRating(editor.draftRating)
      } else {
        await actions.markReadAndRate(editor.draftRating)
      }
      setEditor(null)
    } catch {
      // The mutation owns the error state; the editor stays open with Retry.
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

  async function handleSaveAlias() {
    if (!aliasEditor || actions.isPending) return
    const trimmed = aliasEditor.draft.trim()
    try {
      await actions.updateIssueNumberAlias(trimmed === '' ? null : trimmed)
      setAliasEditor(null)
    } catch {
      // Error renders below.
    }
  }

  const primaryClass =
    'inline-flex min-h-11 items-center justify-center rounded-xl bg-[var(--theme-primary-action)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-50'
  const secondaryClass =
    'inline-flex min-h-11 items-center justify-center rounded-lg px-3 text-sm font-bold text-[var(--theme-primary-action)] transition-colors hover:underline disabled:opacity-50'

  const identityForMapping = buildIdentity(card, resolvedTitle)
  const horizontal = variant !== 'featured'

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
              issueId={issueId}
              threadTitle={resolvedTitle}
              issueNumber={resolvedNumber}
              variant={variant}
            />
          )}
          <div className="min-w-0 flex-1 space-y-1">
            <ComicIssueIdentity
              threadTitle={resolvedTitle}
              issueNumber={resolvedNumber}
              issueNumberAlias={resolvedAlias}
              providerIssueNumber={resolvedProviderNumber}
              status={resolvedStatus}
              rating={resolvedRating}
              variant={variant}
            />
            <ComicIssueAvailability advisory={advisory} />
            {card?.has_confirmed_identity && card.comicvine_issue_id && (
              <p className="text-[11px] text-[var(--theme-text-muted)]" data-testid="comic-issue-provider-identity">
                ComicVine #{card.comicvine_issue_id}
                {card.provider_issue_number ? ` · provider issue #${card.provider_issue_number}` : ''}
              </p>
            )}
            {children}
          </div>
        </div>
      </div>

      {aliasEditor ? (
        <div className="mt-2 space-y-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-hover)] p-3" data-testid="comic-issue-alias-editor">
          <p className="text-sm font-bold text-[var(--theme-text-primary)]">Alternate number for {issueLabel}</p>
          <label className="block text-xs text-[var(--theme-text-muted)]" htmlFor={`${baseId}-alias`}>
            Story-arc or overall number (leave blank to clear)
          </label>
          <input
            id={`${baseId}-alias`}
            type="text"
            maxLength={50}
            value={aliasEditor.draft}
            onChange={(event) => setAliasEditor({ draft: event.target.value })}
            disabled={actions.isPending}
            className="min-h-11 w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 text-sm text-[var(--theme-text-primary)]"
            placeholder="e.g. 100"
          />
          <div className="flex flex-wrap items-center gap-2">
            <button type="button" onClick={() => void handleSaveAlias()} disabled={actions.isPending} className={primaryClass}>
              {actions.isPending ? 'Saving…' : 'Save alias'}
            </button>
            <button type="button" onClick={() => setAliasEditor(null)} disabled={actions.isPending} className="inline-flex min-h-11 items-center justify-center rounded-lg border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] disabled:opacity-50">
              Cancel
            </button>
          </div>
        </div>
      ) : !editor ? (
        <div className="mt-2 flex flex-wrap items-start gap-1" data-testid="comic-issue-actions">
          {!isOwned ? null : resolvedStatus !== 'read' ? (
            <>
              <button
                type="button"
                onClick={() => openEditor('read')}
                disabled={actions.isPending}
                className={primaryClass}
              >
                Read now
              </button>
              <button
                type="button"
                onClick={() => openEditor('read')}
                disabled={actions.isPending}
                className={secondaryClass}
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
                className={secondaryClass}
              >
                Edit rating
              </button>
              <button
                type="button"
                onClick={() => void handleMarkUnread()}
                disabled={actions.isPending}
                className={secondaryClass}
              >
                {actions.isPending ? 'Saving…' : 'Mark unread'}
              </button>
            </>
          )}
          {isOwned && (
            <button
              type="button"
              onClick={() => {
                actions.reset()
                setAliasEditor({ draft: resolvedAlias ?? '' })
                setEditor(null)
              }}
              disabled={actions.isPending}
              className={secondaryClass}
              data-testid="comic-issue-edit-alias"
            >
              {resolvedAlias ? 'Edit alias' : 'Add alias'}
            </button>
          )}
        </div>
      ) : (
        <div className="mt-2 space-y-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-hover)] p-3" data-testid="comic-issue-rating-editor">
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
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => void handleSave()}
              disabled={actions.isPending}
              className={primaryClass}
            >
              {actions.isPending ? 'Saving…' : editor.mode === 'edit' ? 'Save rating' : 'Mark read & save'}
            </button>
            <button
              type="button"
              onClick={() => setEditor(null)}
              disabled={actions.isPending}
              className="inline-flex min-h-11 items-center justify-center rounded-lg border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] disabled:opacity-50"
            >
              Cancel
            </button>
          </div>
          <p className="text-xs text-[var(--theme-text-dim)]">Direct read only — no die or queue change.</p>
        </div>
      )}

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
            onAddToLibrary={onAddToLibrary}
            onMapped={() => invalidateIssueCards(queryClient)}
          />
        </div>
      )}

      {actions.isError && (
        <p role="alert" className="mt-2 text-sm text-[var(--theme-error)]">
          {getApiErrorDetail(actions.error)
            || (aliasEditor
              ? 'Could not save the alternate number — try again.'
              : 'Could not save. Your rating was not recorded — try again.')}
          <button
            type="button"
            onClick={() => {
              if (aliasEditor) void handleSaveAlias()
              else if (editor) void handleSave()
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
