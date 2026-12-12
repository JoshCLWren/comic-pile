import { Link } from 'react-router-dom'
import { ComicIssueCover } from './ComicIssueCard'
import type { EditorialShelfGroup } from './libraryEditorialShelf'
import type { LibrarySearchResponse } from '../services/api-library-search'

type SearchItem = LibrarySearchResponse['items'][number]

/**
 * One editorial publisher/decade shelf inside the owned Library results
 * (#6691). It reuses the shared issue cover and the existing thread links, so
 * selecting a shelf cover is the same navigation as selecting its ordinary
 * row. It reads only the active theme tokens and never touches Roll state.
 */
export default function LibraryEditorialShelf({
  group,
  onOpenIssue,
}: {
  group: EditorialShelfGroup
  onOpenIssue: (item: SearchItem) => void
}) {
  const label = `${group.publisher} · ${group.decade}s`
  return (
    <section
      aria-label={`Editorial shelf: ${label}`}
      className="min-w-0 border-y border-[var(--theme-border)] py-3"
      data-testid="library-editorial-shelf"
    >
      <div className="flex min-w-0 flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <h3 className="min-w-0 break-words text-base font-bold text-[var(--theme-text-primary)]">
          {group.publisher}
          <span className="text-[var(--theme-comic-accent)]"> · {group.decade}s</span>
        </h3>
        <span className="text-[11px] font-semibold uppercase tracking-wide text-[var(--theme-text-dim)]">
          From your library
        </span>
      </div>
      <ul className="mt-3 grid min-w-0 grid-cols-3 gap-3 sm:grid-cols-6">
        {group.items.map((item) => (
          <li
            key={item.issue_id}
            className="min-w-0"
            data-testid="library-editorial-shelf-item"
            data-issue-id={item.issue_id}
          >
            <Link
              to={`/thread/${item.thread_id}`}
              onClick={() => onOpenIssue(item)}
              className="group block min-w-0 rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              data-testid="library-editorial-shelf-link"
            >
              <ComicIssueCover
                coverImageUrl={item.image_url ?? null}
                issueId={item.issue_id}
                threadTitle={item.thread_title}
                issueNumber={item.issue_number}
                variant="compact"
                frameClassName="w-full"
                // The adjacent title link text already names the issue.
                altText=""
              />
              <span className="mt-1 block min-w-0 break-words text-xs font-bold leading-tight text-[var(--theme-text-primary)] group-hover:underline">
                {item.thread_title}{' '}
                <span className="text-[var(--theme-comic-accent)]">#{item.issue_number}</span>
              </span>
            </Link>
          </li>
        ))}
      </ul>
    </section>
  )
}
