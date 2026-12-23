import { useState } from 'react'
import { Link } from 'react-router-dom'
import { PauseIcon, PlayIcon } from '@heroicons/react/24/outline'
import ConnectedAmbientCoverCanvas from '../components/ConnectedAmbientCoverCanvas'
import { useAuth } from '../contexts/AuthContext'
import { useReaderStats } from '../hooks/useReaderStats'
import type { ReaderStats } from '../services/api-reader-stats'

/** Bounded range choices; the server rejects anything outside 1–3660 days. */
const RANGES = [
  { days: 7, label: '7 days' },
  { days: 30, label: '30 days' },
  { days: 90, label: '90 days' },
  { days: 365, label: 'Year' },
] as const

function RetryButton({ onRetry }: { onRetry: () => void }) {
  return (
    <button
      type="button"
      onClick={onRetry}
      className="min-h-11 px-4 rounded-lg border border-[var(--theme-border)] text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] transition-colors"
    >
      Retry
    </button>
  )
}

function Stat({ label, value, note }: { label: string; value: string; note?: string }) {
  return (
    <div className="surface-panel p-4">
      <p className="text-xs font-semibold text-[var(--theme-text-muted)]">{label}</p>
      <p className="mt-1 text-2xl font-black tracking-tight text-[var(--theme-text-primary)]">{value}</p>
      {note ? <p className="mt-1 text-xs text-[var(--theme-text-dim)]">{note}</p> : null}
    </div>
  )
}

/** Seven-day blocks from the already-bounded calendar, never a new request. */
function weeklyTrend(stats: ReaderStats): { from: string; reads: number }[] {
  const blocks: { from: string; reads: number }[] = []
  for (let index = 0; index < stats.calendar.length; index += 7) {
    const chunk = stats.calendar.slice(index, index + 7)
    const first = chunk[0]
    if (!first) continue
    blocks.push({
      from: first.date,
      reads: chunk.reduce((sum, day) => sum + day.reads, 0),
    })
  }
  return blocks
}

function Calendar({ stats }: { stats: ReaderStats }) {
  return (
    <section className="surface-panel p-4 md:p-6 space-y-3">
      <div>
        <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Reading calendar</h2>
        <p className="text-xs text-[var(--theme-text-muted)]">
          {stats.from} to {stats.to} · {stats.timezone} · every day is shown, including zero days.
        </p>
      </div>
      <div className="grid grid-cols-7 gap-1.5 md:gap-2" data-testid="reader-stats-calendar">
        {stats.calendar.map((day) => (
          <div
            key={day.date}
            data-testid={`reader-stats-day-${day.date}`}
            role="img"
            aria-label={`${day.date}: ${day.reads} completed reads`}
            title={`${day.weekday} ${day.date}: ${day.reads} reads`}
            className={`rounded-lg border p-1.5 text-center ${
              day.reads > 0
                ? 'border-[var(--theme-personal-accent)] bg-[var(--theme-bg-hover)]'
                : 'border-[var(--theme-border)]'
            }`}
          >
            <p className="text-[11px] text-[var(--theme-text-dim)]">{day.date.slice(8)}</p>
            <p className="text-sm font-bold text-[var(--theme-text-primary)]">{day.reads}</p>
          </div>
        ))}
      </div>
      {/* Non-color-only equivalent of the grid for keyboard and screen readers. */}
      <details className="text-sm text-[var(--theme-text-muted)]">
        <summary className="cursor-pointer font-semibold">Read counts by day</summary>
        <div className="mt-2 overflow-x-auto">
          <table className="w-full text-left text-xs">
            <caption className="sr-only">Completed reads for each reader-local day in the selected range</caption>
            <thead>
              <tr className="border-b border-[var(--theme-border)]">
                <th scope="col" className="py-1 pr-3">Date</th>
                <th scope="col" className="py-1 pr-3">Day</th>
                <th scope="col" className="py-1">Reads</th>
              </tr>
            </thead>
            <tbody>
              {stats.calendar.map((day) => (
                <tr key={day.date} className="border-b border-[var(--theme-border)]">
                  <td className="py-1 pr-3">{day.date}</td>
                  <td className="py-1 pr-3">{day.weekday}</td>
                  <td className="py-1">{day.reads}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
      <div>
        <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">Recent rhythm</h3>
        <ul className="mt-1 text-xs text-[var(--theme-text-muted)]">
          {weeklyTrend(stats).map((block) => (
            <li key={block.from}>7 days from {block.from}: {block.reads} reads</li>
          ))}
        </ul>
      </div>
    </section>
  )
}

function StatBreakdowns({ stats }: { stats: ReaderStats }) {
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <section className="surface-panel p-4 md:p-6">
        <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Most-read series</h2>
        {stats.top_series.length === 0 ? (
          <p className="mt-2 text-sm text-[var(--theme-text-muted)]">No series read in this period.</p>
        ) : (
          <table className="mt-3 w-full text-left text-sm">
            <caption className="sr-only">Series ranked by completed reads in the selected range</caption>
            <thead>
              <tr className="border-b border-[var(--theme-border)] text-xs text-[var(--theme-text-muted)]">
                <th scope="col" className="py-1 pr-3">Series</th>
                <th scope="col" className="py-1 pr-3">Reads</th>
                <th scope="col" className="py-1">Issues</th>
              </tr>
            </thead>
            <tbody>
              {stats.top_series.map((series) => (
                <tr key={series.thread_id} className="border-b border-[var(--theme-border)]">
                  <td className="py-2 pr-3">
                    <Link
                      to={`/thread/${series.thread_id}`}
                      className="font-semibold underline decoration-dotted underline-offset-2 hover:text-[var(--theme-text-primary)]"
                    >
                      {series.title}
                    </Link>
                  </td>
                  <td className="py-2 pr-3">{series.read_count}</td>
                  <td className="py-2">{series.distinct_issues}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
      <section className="surface-panel p-4 md:p-6 space-y-2">
        <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Ratings overview</h2>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Rated issues: <span className="font-bold text-[var(--theme-text-primary)]">{stats.rated_issues}</span>
        </p>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Average rating:{' '}
          <span className="font-bold text-[var(--theme-text-primary)]">
            {stats.average_rating == null ? 'No ratings recorded' : stats.average_rating.toFixed(1)}
          </span>
        </p>
        <p className="text-xs text-[var(--theme-text-dim)]">
          Counted once per issue after corrections, separately from read actions.
        </p>
      </section>
    </div>
  )
}

export default function ReaderStatsPage() {
  const { user } = useAuth()
  const [paused, setPaused] = useState(false)

  return (
    <div className="relative isolate min-h-[calc(100dvh-8rem)] md:min-h-[calc(100dvh-3rem)]">
      {/* Measure a viewport, not a year of calendar rows. The wall follows
          the root scroller but cannot paint over the navigation rail. */}
      <div aria-hidden="true" className="pointer-events-none absolute -inset-x-3 -top-4 -bottom-28 -z-10 md:-inset-x-4 md:-inset-y-6">
        <div className="sticky top-0 h-dvh">
          {user && <ConnectedAmbientCoverCanvas ownerId={user.id} paused={paused} />}
        </div>
      </div>
      <StatsContent paused={paused} onPause={() => setPaused(value => !value)} />
    </div>
  )
}

function StatsContent({ paused, onPause }: {
  paused: boolean
  onPause: () => void
}) {
  const [days, setDays] = useState<number>(30)
  const { data, isPending, isError, error, refetch, isFetching } = useReaderStats(days)
  return (
    <div className="space-y-6 md:space-y-8 pb-20">
      <header className="flex flex-wrap items-end justify-between gap-3 px-2 rounded-lg bg-[var(--theme-bg-page)]/85">
        <div className="relative pr-12">
          <button
            type="button"
            aria-label="Pause background art"
            aria-pressed={paused}
            onClick={onPause}
            className="absolute right-0 top-0 inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            {paused ? <PlayIcon aria-hidden="true" className="size-5" /> : <PauseIcon aria-hidden="true" className="size-5" />}
          </button>
          <h1 className="text-2xl md:text-4xl font-black text-[var(--theme-text-primary)]">
            Reading Stats
          </h1>
          <p className="mt-2 text-base font-semibold text-[var(--theme-text-dim)]">
            Your reading activity at a glance
          </p>
          <Link
            to="/history"
            className="mt-2 inline-block text-sm font-semibold text-[var(--theme-continuity-accent)] underline decoration-dotted underline-offset-2"
          >
            Back to History
          </Link>
        </div>
        <div className="flex flex-wrap gap-2" role="group" aria-label="Statistics date range">
          {RANGES.map((range) => (
            <button
              key={range.days}
              type="button"
              aria-pressed={days === range.days}
              onClick={() => setDays(range.days)}
              className={`min-h-11 px-3 rounded-lg border text-xs font-bold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] transition-colors ${
                days === range.days
                  ? 'border-[var(--theme-primary-action)] bg-[var(--theme-bg-hover)] text-[var(--theme-text-primary)]'
                  : 'border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)]'
              }`}
            >
              {range.label}
            </button>
          ))}
        </div>
      </header>

      {isPending ? (
        <p role="status" className="bg-[var(--theme-bg-page)] text-sm font-bold text-[var(--theme-text-muted)]">
          Loading your reading stats…
        </p>
      ) : null}

      {isError ? (
        <div className="surface-panel p-4 space-y-2">
          <p role="alert" className="text-sm font-bold text-[var(--theme-error)]">
            Failed to load reading stats
          </p>
          <p className="text-xs text-[var(--theme-text-muted)]">{error.message}</p>
          <RetryButton onRetry={() => void refetch()} />
        </div>
      ) : null}

      {data && !isError ? (
        <>
          {data.total_reads === 0 ? (
            <div className="surface-panel p-4 space-y-2">
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                {data.has_any_history ? 'No recorded reads in this period' : 'No recorded history yet'}
              </p>
              <p className="text-xs text-[var(--theme-text-muted)]">
                {data.has_any_history
                  ? 'Try a longer range, or mark an issue as read to see it here.'
                  : 'Your History is empty. Completed reads appear here after you mark an issue as read.'}
              </p>
              <Link to="/history" className="text-sm font-semibold underline decoration-dotted underline-offset-2">
                View History
              </Link>
            </div>
          ) : null}
          {data.coverage_note ? (
            <p role="status" className="bg-[var(--theme-bg-page)] text-xs text-[var(--theme-warning)]">
              {data.coverage_note}
            </p>
          ) : null}
          {/* An empty period has no meaningful metrics to show: omit the
              zero-value dashboard instead of rendering a wall of empty cards. */}
          {data.total_reads > 0 ? (
            <>
              <div className="grid grid-cols-2 gap-3 sm:gap-4 xl:grid-cols-4" aria-busy={isFetching}>
                <Stat
                  label="Current streak"
                  value={`${data.current_streak} ${data.current_streak === 1 ? 'day' : 'days'}`}
                  note={
                    data.today_read
                      ? 'Read today'
                      : data.current_streak > 0
                        ? 'No read today yet — yesterday still counts'
                        : 'No read today yet'
                  }
                />
                <Stat label="Longest streak" value={`${data.longest_streak} days`} note={`In the last ${days} days`} />
                <Stat label="Completed reads" value={`${data.total_reads}`} note="Reading actions, re-reads included" />
                <Stat label="Distinct issues" value={`${data.distinct_issues}`} note="Unique owned issues read" />
              </div>
              <Calendar stats={data} />
              <StatBreakdowns stats={data} />
            </>
          ) : null}
        </>
      ) : null}
    </div>
  )
}
