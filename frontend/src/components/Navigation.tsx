import { Link, useLocation, useNavigate } from 'react-router-dom'
import { useState, useEffect, useRef, useCallback } from 'react'
import BugReportButton from './BugReportButton'
import type { BugReportReceipt, ReportType } from './BugReportModal'
import { useAuth } from '../App'
import { useNavCollapse } from '../contexts/NavCollapseContext'
import api from '../services/api'
import type { DiagnosticData } from '../hooks/useDiagnostics'
import { useResponsive } from '../utils/responsive'
import OverlayPortal from './OverlayPortal'

type BugReportSubmit = (
  reportType: ReportType,
  title: string,
  description: string,
  diagnosticData: DiagnosticData | null,
) => Promise<BugReportReceipt>

interface NavigationProps {
  onBugReportSubmit: BugReportSubmit
}

type NavIconName =
  | 'roll'
  | 'queue'
  | 'history'
  | 'lists'
  | 'creators'
  | 'search'
  | 'settings'
  | 'more'
  | 'new'
  | 'glossary'
  | 'duplicate-reconciliation'
  | 'cbl-sources'
  | 'demo'

interface NavItem {
  path: string
  label: string
  mobileLabel?: string
  icon: NavIconName
  ariaLabel: string
}

interface MoreGroup {
  title: string
  items: NavItem[]
}

const READING_NAV_ITEMS: NavItem[] = [
  { path: '/', label: 'Roll', icon: 'roll', ariaLabel: 'Roll page' },
  { path: '/queue', label: 'Queue', icon: 'queue', ariaLabel: 'Queue page' },
  { path: '/reading-lists', label: 'Reading Lists', mobileLabel: 'Lists', icon: 'lists', ariaLabel: 'Reading Lists page' },
  { path: '/history', label: 'History', icon: 'history', ariaLabel: 'History page' },
]

const EXPLORE_NAV_ITEMS: NavItem[] = [
  { path: '/creators', label: 'Creators', icon: 'creators', ariaLabel: 'Creators page' },
  { path: '/search', label: 'Search', icon: 'search', ariaLabel: 'Search page' },
]

const WHATS_NEW_NAV_ITEM: NavItem = {
  path: '/whats-new',
  label: "What's New",
  icon: 'new',
  ariaLabel: "What's new page",
}

const DESKTOP_DIRECT_PATHS = new Set([
  ...READING_NAV_ITEMS.map((item) => item.path),
  ...EXPLORE_NAV_ITEMS.map((item) => item.path),
  '/settings',
  WHATS_NEW_NAV_ITEM.path,
  '/more',
])

function NavIcon({ name }: { name: NavIconName }) {
  const icons: Record<NavIconName, React.ReactNode> = {
    roll: (
      <>
        <rect x="3" y="3" width="18" height="18" rx="4" />
        <circle cx="8" cy="8" r="1" fill="currentColor" stroke="none" />
        <circle cx="16" cy="8" r="1" fill="currentColor" stroke="none" />
        <circle cx="12" cy="12" r="1" fill="currentColor" stroke="none" />
        <circle cx="8" cy="16" r="1" fill="currentColor" stroke="none" />
        <circle cx="16" cy="16" r="1" fill="currentColor" stroke="none" />
      </>
    ),
    queue: (
      <>
        <circle cx="5" cy="6" r="1" fill="currentColor" stroke="none" />
        <circle cx="5" cy="12" r="1" fill="currentColor" stroke="none" />
        <circle cx="5" cy="18" r="1" fill="currentColor" stroke="none" />
        <path d="M9 6h11" />
        <path d="M9 12h11" />
        <path d="M9 18h11" />
      </>
    ),
    history: (
      <>
        <path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" />
        <path d="M3 3v5h5" />
        <path d="M12 7v5l4 2" />
      </>
    ),
    lists: (
      <>
        <path d="M8 5h13M8 12h13M8 19h13" />
        <path d="M3 5h1M3 12h1M3 19h1" />
      </>
    ),
    creators: (
      <>
        <circle cx="12" cy="7" r="4" />
        <path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2" />
      </>
    ),
    search: (
      <>
        <circle cx="11" cy="11" r="7" />
        <path d="m20 20-3.5-3.5" />
      </>
    ),
    settings: (
      <>
        <circle cx="12" cy="12" r="3" />
        <path d="M19.4 15a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06A1.7 1.7 0 0 0 15 19.4a1.7 1.7 0 0 0-1 .3 1.7 1.7 0 0 0-.82 1.46V21a2 2 0 0 1-4 0v-.09a1.7 1.7 0 0 0-.67-1.31 1.7 1.7 0 0 0-1-.3 1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06A1.7 1.7 0 0 0 4.6 15a1.7 1.7 0 0 0-.3-1 1.7 1.7 0 0 0-1.46-.82H2.75a2 2 0 0 1 0-4h.09a1.7 1.7 0 0 0 1.31-.67 1.7 1.7 0 0 0 .3-1 1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06A1.7 1.7 0 0 0 9 4.6a1.7 1.7 0 0 0 1-.3 1.7 1.7 0 0 0 .82-1.46V2.75a2 2 0 0 1 4 0v.09a1.7 1.7 0 0 0 .67 1.31 1.7 1.7 0 0 0 1 .3 1.7 1.7 0 0 0 1.87-.34l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06A1.7 1.7 0 0 0 19.4 9a1.7 1.7 0 0 0 1.46.82h.09a2 2 0 0 1 0 4h-.09a1.7 1.7 0 0 0-1.31.67 1.7 1.7 0 0 0-.15 1.51Z" />
      </>
    ),
    more: (
      <>
        <circle cx="12" cy="12" r="9" />
        <circle cx="8" cy="12" r="1" fill="currentColor" stroke="none" />
        <circle cx="12" cy="12" r="1" fill="currentColor" stroke="none" />
        <circle cx="16" cy="12" r="1" fill="currentColor" stroke="none" />
      </>
    ),
    new: (
      <>
        <path d="m12 3-1.35 4.15a2 2 0 0 1-1.3 1.3L5.2 9.8l4.15 1.35a2 2 0 0 1 1.3 1.3L12 16.6l1.35-4.15a2 2 0 0 1 1.3-1.3L18.8 9.8l-4.15-1.35a2 2 0 0 1-1.3-1.3L12 3Z" />
        <path d="m19 16-.55 1.45L17 18l1.45.55L19 20l.55-1.45L21 18l-1.45-.55L19 16Z" />
      </>
    ),
    glossary: (
      <>
        <path d="M4 4.5A2.5 2.5 0 0 1 6.5 2H11a3 3 0 0 1 3 3v17a3 3 0 0 0-3-3H6.5A2.5 2.5 0 0 0 4 21.5v-17Z" />
        <path d="M20 4.5A2.5 2.5 0 0 0 17.5 2H14" />
        <path d="M20 4.5v17A2.5 2.5 0 0 0 17.5 19H14" />
      </>
    ),
    'duplicate-reconciliation': (
      <>
        <rect x="8" y="8" width="12" height="12" rx="2" />
        <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
      </>
    ),
    'cbl-sources': (
      <>
        <path d="M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1 0-5H20" />
        <path d="m9 10 2 2 4-4" />
      </>
    ),
    demo: (
      <>
        <circle cx="12" cy="12" r="10" />
        <polygon points="10 8 16 12 10 16 10 8" fill="currentColor" stroke="none" />
      </>
    ),
  }

  return (
    <svg className="h-6 w-6 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" data-nav-icon={name}>
      {icons[name]}
    </svg>
  )
}

export default function Navigation({ onBugReportSubmit }: NavigationProps) {
  const location = useLocation()
  const { authState, logout } = useAuth()
  const { collapsed, toggleCollapsed } = useNavCollapse()
  const navigate = useNavigate()
  const { isTablet } = useResponsive()
  const [isMoreOpen, setIsMoreOpen] = useState(false)
  const moreButtonRef = useRef<HTMLButtonElement>(null)
  const moreMenuRef = useRef<HTMLElement>(null)

  const isActive = useCallback((path: string) =>
    location.pathname === path || (path !== '/' && location.pathname.startsWith(`${path}/`)), [location.pathname])

  const moreGroups: MoreGroup[] = [
    {
      title: 'Explore',
      items: [
        { path: '/creators', label: 'Creators', icon: 'creators', ariaLabel: 'Creators page' },
        { path: '/search', label: 'Search', icon: 'search', ariaLabel: 'Search page' },
      ],
    },
    {
      title: 'Management',
      items: [
        { path: '/duplicate-reconciliation', label: 'Duplicate reconciliation', icon: 'duplicate-reconciliation', ariaLabel: 'Duplicate reconciliation page' },
        { path: '/cbl-sources', label: 'CBL sources', icon: 'cbl-sources', ariaLabel: 'CBL sources page' },
        { path: '/continuity-plans', label: 'Reading Plans', icon: 'lists', ariaLabel: 'Reading Plans page' },
      ],
    },
    {
      title: 'Account & help',
      items: [
        { path: '/settings', label: 'Settings', icon: 'settings', ariaLabel: 'Settings page' },
        WHATS_NEW_NAV_ITEM,
        { path: '/glossary', label: 'Glossary & help', icon: 'glossary', ariaLabel: 'Glossary page' },
        { path: '/demo', label: 'Public demo', icon: 'demo', ariaLabel: 'Public demo page' },
      ],
    },
  ]

  const morePaths = new Set(moreGroups.flatMap((g) => g.items.map((i) => i.path)).concat(['/more']))
  const isMoreRoute = location.pathname === '/more' || [...morePaths].some((p) => isActive(p))
  const isDesktopMoreRoute = location.pathname === '/more'
    || [...morePaths].some((p) => !DESKTOP_DIRECT_PATHS.has(p) && isActive(p))

  useEffect(() => { setIsMoreOpen(false) }, [location.pathname])

  useEffect(() => {
    if (!isMoreOpen) return
    const dismissMoreMenu = (event: PointerEvent) => {
      const target = event.target
      if (!(target instanceof Node)) return
      if (moreButtonRef.current?.contains(target) || moreMenuRef.current?.contains(target)) return
      if (target instanceof Element && target.closest('[data-overlay-layer="dialog"]')) return
      setIsMoreOpen(false)
    }
    const handleEscape = (event: KeyboardEvent) => { if (event.key === 'Escape') setIsMoreOpen(false) }
    document.addEventListener('pointerdown', dismissMoreMenu)
    document.addEventListener('keydown', handleEscape)
    return () => {
      document.removeEventListener('pointerdown', dismissMoreMenu)
      document.removeEventListener('keydown', handleEscape)
    }
  }, [isMoreOpen])

  const handleLogout = useCallback(async () => {
    try { await api.post('/v2/auth/logout', null, { skipAuthRedirect: true }) }
    catch (err: unknown) { console.error('Logout API failed:', err) }
    logout()
    navigate('/login')
  }, [logout, navigate])

  if (!authState || authState.status === 'unauthenticated' || authState.status === 'service_unavailable' || authState.status === 'network_error') return null

  const effectiveCollapsed = isTablet ? true : collapsed

  const navItemClass = (active: boolean) =>
    `nav-item flex min-h-11 min-w-0 flex-1 flex-col items-center justify-center gap-1 py-1 transition-all duration-200 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--theme-focus-ring)] ${
      active ? 'active' : 'hover:bg-[var(--theme-bg-hover)]'
    }`

  const mobileNavLabelClass = 'nav-label max-w-full break-words text-center text-xs font-bold uppercase leading-tight tracking-wide'

  const desktopNavItemClass = (active: boolean) =>
    `desktop-nav-item flex w-full items-center rounded-lg transition-all duration-200 ${
      active ? 'bg-[var(--theme-bg-hover)] text-[var(--theme-comic-accent)]' : 'text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)]'
    } ${effectiveCollapsed ? 'justify-center px-0 py-2' : 'gap-3 px-3 py-2'}`

  const renderDesktopItem = (item: NavItem, active = isActive(item.path)) => (
    <Link
      key={item.path}
      to={item.path}
      className={desktopNavItemClass(active)}
      aria-label={item.ariaLabel}
      aria-current={active ? 'page' : undefined}
      title={effectiveCollapsed ? item.label : undefined}
    >
      <NavIcon name={item.icon} />
      {!effectiveCollapsed && <span className="text-sm font-medium">{item.label}</span>}
    </Link>
  )

  const renderMobileItem = (item: NavItem, active = isActive(item.path)) => (
    <Link
      key={item.path}
      to={item.path}
      className={navItemClass(active)}
      aria-label={item.ariaLabel}
      aria-current={active ? 'page' : undefined}
    >
      <NavIcon name={item.icon} />
      <span className={mobileNavLabelClass}>{item.mobileLabel ?? item.label}</span>
    </Link>
  )

  return (
    <>
      <nav
        className={`sticky top-0 z-40 hidden h-screen flex-col border-r border-[var(--theme-border)] bg-[var(--theme-bg-nav)] transition-[width] duration-200 md:flex ${
          effectiveCollapsed ? 'w-16' : 'w-72'
        }`}
        role="navigation"
        aria-label="Desktop navigation"
        data-nav-collapsed={effectiveCollapsed}
      >
        <div className={`flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto ${effectiveCollapsed ? 'px-3 py-3' : 'px-4 py-4'}`}>
          <div className={`mb-1 flex items-center ${effectiveCollapsed ? 'justify-center' : 'justify-between'}`}>
            {!effectiveCollapsed && (
              <span className="px-1 text-xs font-bold uppercase tracking-widest" style={{ color: 'var(--theme-text-muted)' }}>Comic Pile</span>
            )}
            {!isTablet ? (
              <button
                type="button"
                onClick={toggleCollapsed}
                aria-label={collapsed ? 'Expand navigation' : 'Collapse navigation'}
                aria-expanded={!collapsed}
                className="flex h-8 w-8 items-center justify-center rounded-lg text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                data-nav-toggle
              >
                <svg className={`h-5 w-5 transition-transform duration-200 ${collapsed ? '-scale-x-100' : ''}`} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="m15 18-6-6 6-6" />
                </svg>
              </button>
            ) : null}
          </div>

          {!effectiveCollapsed && <p className="px-1 pt-2 text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">Reading</p>}
          {READING_NAV_ITEMS.map((item) => renderDesktopItem(item))}

          <div className="my-2 border-t border-[var(--theme-border)]" aria-hidden="true" />
          {!effectiveCollapsed && <p className="px-1 text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">Explore</p>}
          {EXPLORE_NAV_ITEMS.map((item) => renderDesktopItem(item))}

          <div className="mt-auto pt-2">
            <div className="my-2 border-t border-[var(--theme-border)]" aria-hidden="true" />
            {!effectiveCollapsed && <p className="px-1 text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">Manage</p>}
            {renderDesktopItem({ path: '/settings', label: 'Settings', icon: 'settings', ariaLabel: 'Settings page' })}
            {renderDesktopItem(WHATS_NEW_NAV_ITEM)}
            {renderDesktopItem({ path: '/more', label: 'More', icon: 'more', ariaLabel: 'More page' }, isDesktopMoreRoute)}
          </div>
        </div>

        <div className={`border-t border-[var(--theme-border)] ${effectiveCollapsed ? 'px-3 py-3' : 'px-4 py-3'}`}>
          {effectiveCollapsed ? (
            <div className="flex flex-col items-center gap-2">
              {authState.isLoading ? (
                <span className="text-xs font-medium text-[var(--theme-text-muted)]" aria-hidden="true">…</span>
              ) : authState.user?.username ? (
                <span
                  className="flex h-8 w-8 items-center justify-center rounded-full bg-[var(--theme-bg-hover)] text-[var(--theme-text-primary)]"
                  role="img"
                  aria-label={`Signed in as ${authState.user.username}`}
                  title={authState.user.username}
                >
                  <svg className="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                    <circle cx="12" cy="8" r="4" />
                    <path d="M20 21v-1a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v1" />
                  </svg>
                </span>
              ) : null}
              {authState.status === 'authenticated' && (
                <div className="flex w-8"><BugReportButton onSubmit={onBugReportSubmit} variant="sidebar" collapsed /></div>
              )}
              <button type="button" onClick={handleLogout} aria-label="Log out" title="Log out" className="flex h-8 w-8 items-center justify-center rounded-lg text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
                <svg className="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" /><polyline points="16 17 21 12 16 7" /><line x1="21" y1="12" x2="9" y2="12" />
                </svg>
              </button>
            </div>
          ) : (
            <>
              {authState.isLoading ? (
                <span className="text-xs font-medium text-[var(--theme-text-muted)]">Loading...</span>
              ) : authState.user?.username ? (
                <span className="block truncate text-xs font-medium text-[var(--theme-text-muted)]">{authState.user.username}</span>
              ) : null}
              {authState.status === 'authenticated' && <div className="mt-2 w-full"><BugReportButton onSubmit={onBugReportSubmit} variant="sidebar" /></div>}
              <button onClick={handleLogout} className="action-quiet mt-2 w-full rounded-lg px-3 py-1.5 text-left text-xs font-medium" aria-label="Log out">Log out</button>
            </>
          )}
        </div>
      </nav>

      <nav className="fixed bottom-0 left-0 right-0 nav-container z-40 md:hidden" role="navigation" aria-label="Mobile navigation">
        <div className="flex min-h-14 items-stretch px-1 md:px-2 max-w-lg md:max-w-2xl lg:max-w-4xl xl:max-w-5xl mx-auto">
          {READING_NAV_ITEMS.map((item) => renderMobileItem(item))}
          <button
            ref={moreButtonRef}
            type="button"
            onClick={() => setIsMoreOpen((v) => !v)}
            aria-expanded={isMoreOpen}
            aria-controls="secondary-navigation"
            className={navItemClass(isMoreOpen || isMoreRoute)}
            aria-label="More pages"
          >
            <NavIcon name="more" />
            <span className={mobileNavLabelClass}>More</span>
          </button>
        </div>
      </nav>

      {isMoreOpen && (
        <OverlayPortal>
          <nav
            ref={moreMenuRef}
            id="secondary-navigation"
            aria-label="More pages"
            className="fixed bottom-[calc(var(--mobile-nav-height)+0.5rem+env(safe-area-inset-bottom))] right-3 max-h-[min(70vh,32rem)] w-[min(22rem,calc(100vw-1.5rem))] overflow-y-auto rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-nav)] p-2 shadow-2xl md:bottom-24 md:right-6"
          >
            {moreGroups.map((group) => (
              <div key={group.title} className="py-1">
                <p className="px-4 pb-1 pt-2 text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">{group.title}</p>
                {group.items.map((item) => (
                  <Link
                    key={item.path}
                    to={item.path}
                    aria-label={item.ariaLabel}
                    className={`flex min-h-12 items-center gap-3 rounded-xl px-4 py-3 font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] hover:bg-[var(--theme-bg-hover)] ${isActive(item.path) ? 'text-[var(--theme-comic-accent)]' : 'text-[var(--theme-text-primary)]'}`}
                  >
                    <NavIcon name={item.icon} />
                    <span>{item.label}</span>
                  </Link>
                ))}
              </div>
            ))}
            <div className="space-y-1 border-t border-[var(--theme-border)] pt-2 md:hidden">
              <BugReportButton onSubmit={onBugReportSubmit} variant="nav" />
              <button type="button" onClick={handleLogout} className="action-quiet flex min-h-12 w-full items-center gap-3 rounded-xl px-4 py-3 text-left text-sm font-medium">
                <svg aria-hidden="true" className="w-5 h-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" /><polyline points="16 17 21 12 16 7" /><line x1="21" y1="12" x2="9" y2="12" />
                </svg>
                <span>Sign out</span>
              </button>
            </div>
          </nav>
        </OverlayPortal>
      )}
    </>
  )
}
