import { Link } from 'react-router-dom'
import { AmbientCoverGallery } from '../components/ambient/AmbientCoverGallery'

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
      { to: '/identity-inbox', label: 'Identity Inbox', description: 'Review missing or uncertain comic mappings.' },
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
  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <p className="text-[10px] font-black uppercase tracking-[0.16em] text-[var(--theme-text-dim)]">Navigation</p>
        <h1 className="text-2xl font-black text-[var(--theme-text-primary)]">More</h1>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Discovery, management, account and help destinations.
        </p>
      </header>

      <AmbientCoverGallery composition="strip" />

      <div className="space-y-6">
        {GROUPS.map((group) => (
          <section key={group.title} aria-labelledby={`more-${group.title.toLowerCase().replace(/[^a-z]+/g, '-')}`}>
            <h2
              id={`more-${group.title.toLowerCase().replace(/[^a-z]+/g, '-')}`}
              className="mb-3 text-xs font-bold uppercase tracking-widest text-[var(--theme-text-muted)]"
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
