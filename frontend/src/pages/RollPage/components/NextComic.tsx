import type { ReactNode } from 'react'
import { ComicIssueCover, ComicIssueIdentity } from '../../../components/ComicIssueCard'
import { useComicVineIssueIntelligence } from '../../../hooks/useComicVineIssueIntelligence'
import { useRollResultView } from '../../../hooks/useRollResultView'
import type { RatingThread } from '../types'

/** The winning offer, before the reader chooses to read, rate or move on. */
export function NextComic({ thread, coverUrl, children }: {
  thread: RatingThread
  coverUrl?: string | null
  children: ReactNode
}) {
  const issueId = thread.issue_id ?? thread.next_issue_id
  const view = useRollResultView(issueId)
  const { metadata, isLoading: metadataLoading } = useComicVineIssueIntelligence(issueId)
  const number = thread.issue_number ?? thread.next_issue_number
  const story = view?.story_title ?? metadata?.name
  const date = view?.cover_date ?? metadata?.cover_date
  const credits = view?.credits.length ? view.credits
    : metadata?.creators.flatMap(creator => creator.roles.map(role => ({ name: creator.name, role }))) ?? []
  const writers = [...new Set(credits.filter(c => /^(writer|script)$/i.test(c.role)).map(c => c.name))]
  const artists = [...new Set(credits.filter(c => /^(artist|pencill?er|pencils)$/i.test(c.role)).map(c => c.name))]
  const reason = thread.explanation ?? view?.reason
  /** No credit line to show and its metadata read is still in flight. */
  const awaitingCredits = writers.length === 0 && artists.length === 0 && !date && metadataLoading
  /** #7546: inline credits stay on the 20px line the #7545 slot reserves. */
  const creditLeading = '[&>p]:leading-5 [&>time]:leading-5'
  const rolled = thread.last_rolled_result != null && thread.last_rolled_die_size != null
    ? `Rolled ${thread.last_rolled_result} of d${thread.last_rolled_die_size}` : null
  return (
    <section aria-label="Your next comic" className="mx-auto grid max-w-4xl items-center gap-4 rounded-2xl bg-[var(--theme-bg-panel)] p-4 md:grid-cols-[minmax(12rem,22rem)_minmax(0,1fr)] md:gap-8 md:p-6">
      <ComicIssueCover variant="featured" issueId={issueId} coverImageUrl={view?.cover_url ?? coverUrl ?? metadata?.image_url ?? null}
        threadTitle={thread.title} issueNumber={number ?? ''} frameClassName="mx-auto w-[min(58vw,25vh)] md:w-full md:max-w-[36vh]" />
      <div className="min-w-0 space-y-3">
        <p className="text-base font-bold text-[var(--theme-text-muted)]">Your next comic</p>
        <div className="[&_h2]:text-3xl">
          <ComicIssueIdentity threadTitle={thread.title} issueNumber={number ?? '?'} issueNumberAlias={thread.issue_number_alias}
            status="unread" rating={null} heading headingTestId="comic-header-title" variant="featured" showStatus={false} />
        </div>
        {/* #7545: fixed slots for the story title and credits while the
            issue's own metadata read is in flight. Heights match the
            loaded one-line treatments (text-xl = h-7, text-base = h-5) so
            the actions below do not move when metadata lands. The credits
            slot keeps its h-5 box and every inline credit keeps leading-5
            (#7546), because the inherited text-base line-height would
            otherwise grow the slot from 20px to 24px and push the actions
            down when the read lands. */}
        {story ? <p data-testid="comic-story-title" className="text-xl font-semibold">{story}</p>
          : metadataLoading && <div data-testid="roll-result-story-skeleton" aria-hidden="true" className="h-7 w-3/5 max-w-72 rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />}
        <div data-testid="roll-result-credits" className={`flex flex-wrap items-baseline gap-x-3 gap-y-1 text-base ${creditLeading}${awaitingCredits ? ' h-5' : ''}`}>
          {writers.length > 0 && <p>Writer: {writers.join(', ')}</p>}
          {artists.length > 0 && <p>Artist: {artists.join(', ')}</p>}
          {date && <time dateTime={date} title={date}>{date.slice(0, 4)}</time>}
          {awaitingCredits && (
            <span data-testid="roll-result-credits-skeleton" aria-hidden="true" className="block h-5 w-56 max-w-full self-center rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
          )}
        </div>
        {rolled && <p className="text-base text-[var(--theme-text-muted)]" data-testid="comic-roll-result">{rolled}</p>}
        {reason && <p data-testid="roll-result-reason" className="text-base">{reason}</p>}
        {children}
      </div>
    </section>
  )
}
