import Breadcrumbs from '../components/Breadcrumbs'
import { ComicIssueCover } from '../components/ComicIssueCard'
import FollowReleasesAction from '../components/FollowReleasesAction'
import ResumeReadingSeriesAction from '../components/ResumeReadingSeriesAction'
import StopReadingSeriesAction from '../components/StopReadingSeriesAction'
import { formatIssueCount } from '../utils/formatIssueCount'
import DataSourceCredit, { comicVineSource } from '../components/DataSourceCredit'

interface SeriesDetailHeroProps {
  threadId: number
  title: string
  /** Thread lifecycle status; excluded series are stopped and show Resume. */
  status: string
  coverImageUrl: string | null
  comicVineIssueId?: string | number | null
  lastRating: number | null
  /** Read count from the shared progress evaluator, or null when unknown. */
  readCount: number | null
  totalIssues: number | null
  /** Percentage from the shared evaluator; null when counters are inconsistent. */
  percentage: number | null
  progressStatus: 'known' | 'inconsistent' | 'untracked' | 'empty'
  nextIssueNumber: string | null
  issuesRemaining: number
  onEdit: () => void
}

/**
 * Cover-led series header. All numbers come from the thread's existing read
 * model and the shared progress evaluator; an unmapped series has no cover and
 * no invented issue identity. Editing stays in the page's existing modal.
 */
export default function SeriesDetailHero({
  threadId,
  title,
  status,
  coverImageUrl,
  comicVineIssueId = null,
  lastRating,
  readCount,
  totalIssues,
  percentage,
  progressStatus,
  nextIssueNumber,
  issuesRemaining,
  onEdit,
}: SeriesDetailHeroProps) {
  return (
    <header data-testid="series-detail-hero" className="px-2">
      <Breadcrumbs items={[{ label: 'My Comics', to: '/queue' }, { label: 'Thread' }]} />
      <div className="mt-3 flex flex-col gap-4 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4 sm:flex-row sm:items-start sm:gap-6 sm:p-6">
        <ComicIssueCover
          coverImageUrl={coverImageUrl}
          threadTitle={title}
          issueNumber={nextIssueNumber ?? ''}
          variant="standard"
          frameClassName="w-32 self-center sm:w-44 sm:self-start"
          altText={`${title} series cover`}
          testId="series-detail-hero-cover"
          placeholderTestId="series-detail-hero-cover-placeholder"
        />
        <div className="min-w-0 flex-1">
          <p className="text-[10px] font-black uppercase tracking-[1.6px] text-[var(--theme-comic-accent)]">
            Series
          </p>
          <h1 className="mt-1 break-words text-2xl font-black tracking-tighter text-[var(--theme-text-primary)] md:text-4xl">
            {title}
          </h1>
          <p className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-sm font-medium text-[var(--theme-text-dim)]">
            {lastRating != null && (
              <span className="text-[var(--theme-personal-accent)]">
                Last rating {lastRating.toFixed(1)}/5
              </span>
            )}
            <span className="text-[var(--theme-text-muted)]">Series {threadId}</span>
          </p>

          <div className="mt-4 max-w-md">
            <div className="flex items-center justify-between gap-3">
              <span className="text-xs font-black text-[var(--theme-text-dim)]">
                Reading progress
              </span>
              {percentage != null ? (
                <span className="text-sm font-black text-[var(--theme-comic-accent)]">{percentage}% complete</span>
              ) : (
                progressStatus === 'inconsistent' ? (
                  <span className="text-sm font-black text-[var(--theme-warning)]">Inconsistent</span>
                ) : (
                  <span className="text-sm font-medium text-[var(--theme-text-muted)]">{progressStatus === 'empty' ? 'No issues yet' : 'Progress unavailable'}</span>
                )
              )}
            </div>
            <div className="mt-2 h-2 w-full overflow-hidden rounded-full bg-[var(--theme-bg-hover)]" aria-hidden="true">
              <div
                className="h-full rounded-full bg-[var(--theme-comic-accent)] transition-all duration-300"
                style={{ width: `${percentage ?? 0}%` }}
              />
            </div>
            <p className="mt-2 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-[var(--theme-text-muted)]">
              {readCount != null && totalIssues != null ? (
                <span>
                  {formatIssueCount(readCount)} of {formatIssueCount(totalIssues)} read
                </span>
              ) : (
                <span>{progressStatus === 'empty' ? 'No tracked issues' : 'Progress unavailable'}</span>
              )}
              {nextIssueNumber != null ? (
                <span className="font-semibold text-[var(--theme-text-primary)]">
                  Next issue #{nextIssueNumber}
                </span>
              ) : (
                <span>{issuesRemaining} issue{issuesRemaining === 1 ? '' : 's'} remaining</span>
              )}
            </p>
          </div>

          <div className="mt-4 flex flex-wrap gap-2">
            <button
              type="button"
              onClick={onEdit}
              className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Edit
            </button>
            <FollowReleasesAction
              threadId={threadId}
              className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] aria-pressed:border-[var(--theme-comic-accent)] aria-pressed:text-[var(--theme-comic-accent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            />
            {status === 'excluded' ? (
              <ResumeReadingSeriesAction
                threadId={threadId}
                seriesTitle={title}
                className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              />
            ) : (
              <StopReadingSeriesAction
                threadId={threadId}
                seriesTitle={title}
                className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              />
            )}
          </div>
          <DataSourceCredit className="mt-3" sources={[comicVineSource(comicVineIssueId)]} />
        </div>
      </div>
    </header>
  )
}
