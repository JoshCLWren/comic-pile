import { COMICVINE_HOME_URL, comicVineIssueUrl } from '../utils/comicVineIssueLink'

export type DataSource = {
  name: string
  href: string
}

export function comicVineSource(comicVineIssueId?: string | number | null): DataSource {
  const id = comicVineIssueId == null ? null : String(comicVineIssueId)
  return {
    name: 'ComicVine',
    href: comicVineIssueUrl(id) ?? COMICVINE_HOME_URL,
  }
}

/** Metron's publishing facts are CC BY-SA 4.0 except where noted (#7808). */
export const METRON_LICENCE_URL = 'https://creativecommons.org/licenses/by-sa/4.0/'

export function metronSource(): DataSource {
  return {
    name: 'Metron (CC BY-SA 4.0)',
    href: METRON_LICENCE_URL,
  }
}

interface DataSourceCreditProps {
  sources: DataSource[]
  className?: string
}

export default function DataSourceCredit({ sources, className = '' }: DataSourceCreditProps) {
  if (sources.length === 0) return null

  return (
    <p
      className={`inline-block rounded-sm bg-[var(--theme-bg-page)] px-1 text-[11px] text-[var(--theme-text-dim)] ${className}`.trim()}
      data-testid="data-source-credit"
    >
      Data from{' '}
      {sources.map((source, index) => (
        <span key={`${source.name}-${source.href}`}>
          {index > 0 ? (index === sources.length - 1 ? ' and ' : ', ') : ''}
          <a
            href={source.href}
            target="_blank"
            rel="noreferrer noopener"
            className="rounded-sm underline decoration-[color:var(--theme-border)] underline-offset-2 hover:text-[var(--theme-text-muted)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            {source.name}
          </a>
        </span>
      ))}
    </p>
  )
}
