import { Link } from 'react-router-dom'
import { useContext, useState } from 'react'
import { PauseIcon, PlayIcon } from '@heroicons/react/24/outline'
import ConnectedAmbientCoverCanvas from '../components/ConnectedAmbientCoverCanvas'
import { AuthContext } from '../contexts/AuthContext'

interface MoreItem {
  to: string
  label: string
  description: string
}

interface MoreGroup {
  title: string
  items: MoreItem[]
}

const GROUPS: MoreGroup[] = [
  {
    title: 'Explore',
    items: [
      { to: '/creators', label: 'Creators', description: 'Explore creators behind your collection.' },
      { to: '/search', label: 'Search', description: 'Find comics, series, Reading Lists and creators.' },
    ],
  },
  {
    title: 'Management',
    items: [
      { to: '/duplicate-reconciliation', label: 'Duplicate reconciliation', description: 'Review and resolve possible duplicates.' },
      { to: '/cbl-sources', label: 'CBL sources', description: 'Browse and adopt community reading orders.' },
    ],
  },
  {
    title: 'Account & help',
    items: [
      { to: '/settings', label: 'Settings', description: 'Account, preferences and sign-out.' },
      { to: '/whats-new', label: "What's New", description: 'Recent improvements and release notes.' },
      { to: '/glossary', label: 'Glossary & help', description: 'Reading terminology and controls.' },
      { to: '/demo', label: 'Public demo', description: 'Try ComicPile before signing in.' },
    ],
  },
]

export default function MorePage() {
  const ownerId = useContext(AuthContext)?.user?.id ?? 0
  const [paused, setPaused] = useState(false)
  const Icon = paused ? PlayIcon : PauseIcon

  return (
    <div className="relative isolate -mx-3 -mt-4 min-h-[calc(100dvh-7rem)] px-3 pt-4 md:-mx-4 md:-mt-6 md:min-h-[calc(100dvh-1.5rem)] md:px-4 md:pt-6">
      <ConnectedAmbientCoverCanvas ownerId={ownerId} paused={paused} className="-z-10" />
      <header className="relative w-fit max-w-full space-y-1 rounded-lg bg-[var(--theme-bg-page)]/90 pr-14">
        {ownerId > 0 && (
          <button
            type="button"
            aria-label="Pause background art"
            aria-pressed={paused}
            title={paused ? 'Resume background art' : 'Pause background art'}
            className="action-quiet absolute right-0 top-0 inline-flex size-11 items-center justify-center rounded-lg"
            onClick={() => setPaused(value => !value)}
          >
            <Icon aria-hidden="true" className="size-5" />
          </button>
        )}
        <h1 className="text-2xl font-black text-[var(--theme-text-primary)]">More</h1>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Discovery, management, account and help destinations.
        </p>
      </header>

      <div className="mt-6 space-y-6">
        {GROUPS.map((group) => (
          <section key={group.title} aria-labelledby={`more-${group.title.toLowerCase().replace(/[^a-z]+/g, '-')}`}>
            <h2
              id={`more-${group.title.toLowerCase().replace(/[^a-z]+/g, '-')}`}
              className="mb-3 w-fit rounded-lg bg-[var(--theme-bg-page)]/90 pr-2 text-xl font-bold text-[var(--theme-text-primary)]"
            >
              {group.title}
            </h2>
            <div className="grid gap-3 sm:grid-cols-2">
              {group.items.map((item) => (
                <Link
                  key={item.to}
                  to={item.to}
                  className="surface-panel group block rounded-2xl p-4 transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                >
                  <span className="block text-sm font-bold text-[var(--theme-text-primary)]">{item.label}</span>
                  <span className="mt-1 block text-sm text-[var(--theme-text-muted)]">{item.description}</span>
                </Link>
              ))}
            </div>
          </section>
        ))}
      </div>
    </div>
  )
}
