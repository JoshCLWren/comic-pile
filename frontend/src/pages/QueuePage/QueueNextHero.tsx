import type { ReactNode } from 'react'
import { Link, useInRouterContext } from 'react-router-dom'
import { ComicIssueCover } from '../../components/ComicIssueCard'
import type { ThreadListItem } from '../../types'

/** SPA navigation in the app, plain anchors in standalone list harnesses. */
function HeroLink({ to, children, className }: { to: string; children: ReactNode; className: string }) {
  return useInRouterContext() ? (
    <Link to={to} className={className}>{children}</Link>
  ) : (
    <a href={to} className={className}>{children}</a>
  )
}

interface QueueNextHeroProps {
  /** First active row in saved queue order; null when the queue is empty. */
  thread: ThreadListItem | null
  /** Total number of active series, used for the compact position readout. */
  activeCount: number
}

/**
 * Cover-led "next in your queue" panel. It reads the same already-loaded
 * active row the gallery renders; it never fetches, so a large queue does not
 * gain a per-cover request. Every value comes from the real thread record —
 * an unmapped series shows no fabricated issue number or cover.
 */
export default function QueueNextHero({ thread, activeCount }: QueueNextHeroProps) {
  if (!thread) return null

  const remaining = thread.issues_remaining
  const nextIssue = thread.next_unread_issue_number
  const position = thread.queue_position ?? 1

  return (
    <section
      aria-label="Next in your queue"
      data-testid="queue-next-hero"
      className="flex flex-col gap-4 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4 sm:flex-row sm:items-center sm:gap-6 sm:p-6"
    >
      <div className="flex shrink-0 justify-center sm:justify-start">
        <ComicIssueCover
          coverImageUrl={thread.series_cover_image_url ?? null}
          threadTitle={thread.title}
          issueNumber={nextIssue ? String(nextIssue) : ''}
          variant="standard"
          frameClassName="w-28 sm:w-36"
          testId="queue-next-hero-cover"
          placeholderTestId="queue-next-hero-cover-placeholder"
        />
      </div>

      <div className="min-w-0 flex-1">
        <p className="text-[10px] font-black uppercase tracking-[1.6px] text-[var(--theme-comic-accent)]">
          Next in your queue
        </p>
        <h2 className="mt-1 truncate text-xl font-black tracking-tight text-[var(--theme-text-primary)] sm:text-2xl">
          {thread.title}
        </h2>
        <p className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-[var(--theme-text-muted)]">
          <span className="font-bold tabular-nums text-[var(--theme-text-dim)]">Position {position}</span>
          <span aria-hidden="true">·</span>
          <span>{activeCount} in play</span>
          {nextIssue != null && (
            <>
              <span aria-hidden="true">·</span>
              <span className="font-semibold text-[var(--theme-text-primary)]">Next issue #{nextIssue}</span>
            </>
          )}
          {remaining != null && (
            <>
              <span aria-hidden="true">·</span>
              <span>
                {remaining} issue{remaining === 1 ? '' : 's'} remaining
              </span>
            </>
          )}
        </p>
        <div className="mt-4 flex flex-wrap gap-2">
          <HeroLink
            to="/"
            className="min-h-11 rounded-lg bg-[var(--theme-primary-action)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--theme-bg-page)]"
          >
            Go to Roll
          </HeroLink>
          <HeroLink
            to={`/thread/${thread.id}`}
            className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            View series
          </HeroLink>
        </div>
      </div>
    </section>
  )
}
