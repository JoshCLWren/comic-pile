import { formatCalendarDate } from '../../../utils/dateFormat'

interface ReadRatedDatesProps {
  readAt?: string | null
  ratedAt?: string | null
}

/**
 * When the reader read and rated one issue, as local calendar dates with the
 * year (#6875). Only persisted read and rating times are shown; a missing or
 * unparseable one is left out rather than replaced by another date, and two
 * on the same local day collapse into one combined label.
 */
export function ReadRatedDates({ readAt, ratedAt }: ReadRatedDatesProps) {
  const read = formatCalendarDate(readAt)
  const rated = formatCalendarDate(ratedAt)
  if (!read && !rated) return null
  const parts =
    read && rated && read === rated
      ? [`Read and rated ${read}`]
      : [read ? `Read ${read}` : '', rated ? `Rated ${rated}` : ''].filter(Boolean)
  return (
    <span
      data-testid="read-rated-dates"
      className="min-w-0 break-words text-[11px] tabular-nums text-[var(--theme-text-muted)]"
    >
      {parts.join(' · ')}
    </span>
  )
}
