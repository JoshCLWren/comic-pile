import type { CSSProperties, KeyboardEvent } from 'react'
import { CheckIcon } from '@heroicons/react/24/outline'
import { ComicIssueCover } from '../../../components/ComicIssueCard'
import { ROLL_COVER_SIZE } from '../../../utils/coverImageSource'
import { useIssueCover } from '../../../hooks/useIssueCover'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollPoolThread } from '../../../types/roll'

interface RollCoverProps {
  thread: RollPoolThread
  /** One-based die face, stable for the lifetime of the current pool. */
  face: number
  card?: IssueCard | null
  /** True for the authoritative winning face after a roll. */
  winner?: boolean
  /** Gallery-only presentation flags. */
  center?: boolean
  far?: boolean
  style?: CSSProperties
  className?: string
  onOpen: () => void
}

/**
 * One activation target for one die face (issue #6032). The whole cover is a
 * native button with an exact, face-aware accessible name; it opens the shared
 * issue action surface. No nested trigger or hover-only action chrome remains,
 * so pointer, touch and keyboard activation all target the same owned issue.
 * The die itself stays a separate Roll control.
 */
export function RollCover({
  thread,
  face,
  card,
  winner = false,
  center = false,
  far = false,
  style,
  className = '',
  onOpen,
}: RollCoverProps) {
  const displayTitle = card?.thread_title ?? thread.title
  const issueNumber = card?.issue_number ?? thread.issue_number
  // The bounded projection covers most faces. If a stale pool snapshot omitted
  // a face, its cover is still available from the shared per-issue cache.
  const cachedCover = useIssueCover(thread.issue_id ?? null)
  const tagNames = (thread.tags ?? []).map((tag) => tag.name).filter(Boolean)
  const routeLabels = (thread.route_labels ?? []).filter(Boolean)
  const label = `Die face ${face}: ${displayTitle}${issueNumber ? `, issue ${issueNumber}` : ''}${
    tagNames.length ? `, tagged ${tagNames.join(', ')}` : ''
  }${routeLabels.length ? `, connected to ${routeLabels.join(', ')}` : ''}${
    (thread.overflow_routes_count ?? 0) > 0
      ? `, ${thread.overflow_routes_count} more connected routes`
      : ''
  }. Open issue actions.`

  function handleKeyDown(event: KeyboardEvent<HTMLButtonElement>) {
    // Native buttons synthesize a click for Enter/Space; handling both here
    // keeps jsdom keyboard regressions and browser keyboard behavior identical.
    // preventDefault stops the browser from firing a second click on keyup.
    if (event.key === 'Enter' || event.key === ' ' || event.key === 'Spacebar') {
      event.preventDefault()
      onOpen()
    }
  }

  const classes = [
    'roll-cover',
    winner ? 'roll-cover-winner' : '',
    center ? 'roll-cover-center' : '',
    far ? 'roll-cover-far' : '',
    className,
  ]
    .filter(Boolean)
    .join(' ')

  return (
    <button
      type="button"
      className={classes}
      style={style}
      data-roll-face={face}
      data-roll-thread-id={thread.id}
      data-testid="roll-pool-cover"
      tabIndex={far ? -1 : 0}
      aria-label={label}
      aria-haspopup="dialog"
      onClick={onOpen}
      onKeyDown={handleKeyDown}
    >
      <ComicIssueCover
        displaySize={ROLL_COVER_SIZE}
        coverImageUrl={card?.cover_image_url ?? cachedCover}
        issueId={thread.issue_id}
        threadTitle={displayTitle}
        issueNumber={issueNumber ?? ''}
        variant="compact"
        frameClassName="roll-cover-frame"
        imageClassName="roll-cover-art"
      />
      <span className="roll-cover-face" aria-hidden="true">
        {face}
      </span>
      {card?.status === 'read' ? (
        <span className="roll-cover-read" aria-hidden="true">
          <CheckIcon className="h-3.5 w-3.5" />
        </span>
      ) : null}
    </button>
  )
}
