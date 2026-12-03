import { useId, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import GlossaryLink from '../../components/GlossaryLink'
import type { CreatorListItem } from '../../services/api-creators'
import { creatorRoutePath, parseCreatorKey } from '../../utils/creatorKey'
import { SMALL_SAMPLE_THRESHOLD } from '../../utils/creatorUtils'

/**
 * One personal creator card in the directory grid.
 *
 * The scoped directory projection carries no issue or cover identifiers, so
 * this card never pretends to have artwork. It shows only real personal
 * metrics: roles, rated-issue sample and the small-sample caveat. The compare
 * control sits outside the detail link so keyboard, pointer and touch users
 * cannot accidentally navigate when they meant to select for comparison.
 */
export default function CreatorDirectoryCard({
  item,
  isSelected,
  onToggle,
  selectionCount,
  maxSelection,
  detailReturnKeys,
}: {
  item: CreatorListItem
  isSelected: boolean
  onToggle: () => void
  selectionCount: number
  maxSelection: number
  /** Canonical `keys` selection to restore when the reader returns from detail. */
  detailReturnKeys?: string
}) {
  const key = item.canonical_creator_key
  const detailPath = parseCreatorKey(key) != null ? creatorRoutePath(key) : null
  const detailHref = detailPath && detailReturnKeys
    ? `${detailPath}?keys=${encodeURIComponent(detailReturnKeys)}`
    : detailPath
  const roles = item.normalized_roles.join(', ')
  const ratingsCount = item.ratings_count
  const average = item.average_rating
  const canSelect = isSelected || selectionCount < maxSelection
  const [showSampleHelp, setShowSampleHelp] = useState(false)
  const helpId = useId()
  const sampleButtonRef = useRef<HTMLButtonElement>(null)

  const checkbox = (
    <input
      type="checkbox"
      checked={isSelected}
      onChange={onToggle}
      disabled={!canSelect}
      aria-label={`Select ${item.display_name} for comparison`}
      className="mt-0.5 h-4 w-4 shrink-0 rounded border-[var(--theme-border)] text-[var(--theme-primary-action)] focus:ring-2 focus:ring-[var(--theme-focus-ring)] disabled:opacity-50"
    />
  )

  const body = (
    <>
      <span className="block min-w-0 break-words text-sm font-semibold" style={{ color: 'var(--theme-text-primary)' }}>
        {item.display_name}
      </span>
      <span className="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        {roles.length > 0 && <span className="break-words">{roles}</span>}
        <span>
          {ratingsCount} rated issue{ratingsCount === 1 ? '' : 's'}
        </span>
        {average != null ? (
          <span className="font-bold" style={{ color: 'var(--theme-personal-accent)' }} aria-label={`Your average rating ${average} out of 5 from ${ratingsCount} rated issues`}>
            {average.toFixed(1)}★
          </span>
        ) : (
          <span>unrated</span>
        )}
      </span>
    </>
  )

  const showSmallSample = average != null && ratingsCount < SMALL_SAMPLE_THRESHOLD
  const sampleHelp = showSmallSample ? (
    <div
      className="mt-1 flex flex-wrap items-start gap-x-2 text-xs"
      onKeyDown={(event) => {
        if (event.key === 'Escape' && showSampleHelp) {
          event.preventDefault()
          setShowSampleHelp(false)
          sampleButtonRef.current?.focus()
        }
      }}
    >
      <button
        ref={sampleButtonRef}
        type="button"
        className="-mx-1 inline-flex min-h-6 items-center rounded px-1 font-semibold underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        style={{ color: 'var(--theme-warning)' }}
        aria-expanded={showSampleHelp}
        aria-controls={helpId}
        aria-label={`Small sample: fewer than ${SMALL_SAMPLE_THRESHOLD} rated comics. Average ratings based on a small sample may be less representative.`}
        onClick={() => setShowSampleHelp((open) => !open)}
      >
        small sample
      </button>
      <span
        id={helpId}
        hidden={!showSampleHelp}
        className="mt-0.5 basis-full break-words"
        style={{ color: 'var(--theme-text-muted)' }}
      >
        Fewer than {SMALL_SAMPLE_THRESHOLD} rated comics (distinct comics you have
        rated — not read items or credited roles). Average ratings based on a small
        sample may be less representative. This is a confidence/context indicator,
        not a data-quality defect or a new rating-scoring formula.{' '}
        <GlossaryLink id="small-sample">Glossary</GlossaryLink>
      </span>
    </div>
  ) : null

  return (
    <li
      className="surface-panel flex min-w-0 items-start gap-3 rounded-xl border p-3"
      style={{ borderColor: 'var(--theme-border)' }}
    >
      <div className="shrink-0 self-start">{checkbox}</div>
      <div className="min-w-0 flex-1">
        {detailHref ? (
          <Link
            to={detailHref}
            className="block min-w-0 rounded-lg focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            {body}
          </Link>
        ) : (
          <div className="min-w-0">{body}</div>
        )}
        {sampleHelp}
      </div>
    </li>
  )
}
