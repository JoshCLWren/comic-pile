import { Link, useLocation, useNavigate } from 'react-router-dom'
import { useState, useEffect, useRef, useCallback } from 'react'
import BugReportButton from './BugReportButton'
import type { BugReportReceipt, ReportType } from './BugReportModal'
import { useAuth } from '../App'
import { useApi } from '../services/api-auth'
import { useNavCollapse } from '../contexts/NavCollapseContext'
import { authApi } from '../services/api-auth'
import type { DiagnosticData } from '../hooks/useDiagnostics'
import { useResponsive } from '../utils/responsive'
import OverlayPortal from './OverlayPortal'
import { navItemsForGroup } from '../routes/routeDeclarations'
import type { DerivedNavItem } from '../routes/routeDeclarations'
import type { NavIconName } from '../routes/routeDeclaration'

type BugReportSubmit = (
  reportType: ReportType,
  title: string,
  description: string,
  diagnosticData: DiagnosticData | null,
) => Promise<BugReportReceipt>

interface NavigationProps {
  onBugReportSubmit: BugReportSubmit
  preserveDegradedShell?: boolean
}

type NavItem = DerivedNavItem

interface MoreGroup {
  title: string
  items: NavItem[]
}

const READING_NAV_ITEMS: NavItem[] = navItemsForGroup('reading')
const EXPLORE_NAV_ITEMS: NavItem[] = navItemsForGroup('explore')
const ACCOUNT_NAV_ITEMS: NavItem[] = navItemsForGroup('account')

const MORE_GROUPS: MoreGroup[] = [
  { title: 'Explore', items: EXPLORE_NAV_ITEMS },
  { title: 'Account & help', items: ACCOUNT_NAV_ITEMS },
]

/** Declared extra paths that highlight a nav item (e.g. /cbl-sources → Reading Lists). */
const NAV_ALSO_ACTIVE_FOR: Readonly<Record<string, readonly string[]>> = Object.fromEntries(
  [...READING_NAV_ITEMS, ...EXPLORE_NAV_ITEMS, ...ACCOUNT_NAV_ITEMS].flatMap(item =>
    item.alsoActiveFor?.length ? [[item.path, item.alsoActiveFor] as const] : [],
  ),
)

const MORE_PATHS = MORE_GROUPS.flatMap((group) => group.items.map((item) => item.path)).concat(['/more'])

function NavIcon({ name }: { name: NavIconName }) {
  const icons: Record<NavIconName, React.ReactNode> = {
    roll: (
      <>
        <rect x="3" y="3" width="18" height="18" rx="4" />
        <circle cx="8" cy="8" r="1" fill="currentColor" stroke="none" />
        <circle cx="14" cy="8" r="1" fill="currentColor" stroke="none" />
      </>
    ),
    browse: (
      <>
        <path d="M3 3h18v18H3z" fill="currentColor" />
        <path d="M3 15h18v3H3z" fill="currentColor" />
      </>
    ),
    explore: (
      <>
        <path d="M3 3l12 12 12-12" fill="none" stroke="currentColor" />
        <path d="M15 3l-12 12-12-12" fill="none" stroke="currentColor" />
      </>
    ),
    library: (
      <>
        <rect x="3" y="3" width="18" height="18" rx="4" />
        <path d="M7 7h4v4H7z" fill="currentColor" />
      </>
    ),
    more: (
      <>
        <path d="M3 3l12 12 12-12" fill="none" stroke="currentColor" />
        <path d="M15 3l-12 12-12-12" fill="none" stroke="currentColor" />
      </>
    ),
    account: (
      <>
        <path d="M3 3l12 12 12-12" fill="none" stroke="currentColor" />
        <path d="M15 3l-12 12-12-12" fill="none" stroke="currentColor" />
        <circle cx="8" cy="8" r="1" fill="currentColor" />
        <circle cx="14" cy="8" r="1" fill="currentColor" />
      </>
    ),
  }

  return (
    <svg
      focusable="false"
      width="18"
      height="18"
      viewBox="0 0 18 18"
      aria-hidden="true"
      role="img"
    >
      {icons[name]}
    </svg>
  )
}

export default function Navigation({
  onBugReportSubmit,
  preserveDegradedShell = false,
}: NavigationProps) {
  const location = useLocation()
  const { authState, logout } = useAuth()
  const { collapsed, toggleCollapsed } = useNavCollapse()
  const navigate = useNavigate()
  const { isTablet } = useResponsive()
  const [isMoreOpen, setIsMoreOpen] = useState(false)
  const moreButtonRef = useRef<HTMLButtonElement>(null)
  const moreMenuRef = useRef<HTMLElement>(null)

  const isActive = useCallback((path: string) =>
    (NAV_ALSO_ACTIVE_FOR[path]?.includes(location.pathname) ?? false) ||
    location.pathname === path || (path !== '/' && location.pathname.startsWith(`${path}/`)), [location.pathname])

  const isMoreRoute = location.pathname === '/more' || MORE_PATHS.some((p) => isActive(p))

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
    try { await authApi.logout() }
    catch (err: unknown) { console.error('Logout API failed:', err) }
    logout()
    navigate('/login')
  }, [logout, navigate])

  if (!authState || authState.status === 'unauthenticated') return null
  const degraded = authState.status === 'service_unavailable' || authState.status === 'network_error'
  // Preserve layout by rendering a hidden placeholder instead of null
  if (degraded && !authState.user && !preserveDegradedShell) {
    return (
      <div style={{ visibility: 'hidden' }} />
    )
  }

  const handleLogout = useCallback(async () => {
    try { await authApi.logout() }
    catch (err: unknown) { console.error('Logout API failed:', err) }
    logout()
    navigate('/login')
  }, [logout, navigate])

  if (degraded && authState.user && !preserveDegradedShell) {
    // Still hide protected content when user is signed in but auth is degraded
    return (
      <div style={{ visibility: 'hidden' }}>
        {authState.user && (
          <div style={{ display: 'none' }}>
            {authState.user.username}
          </div>
        )}
      </div>
    )
  }

  return (
    <nav
      aria-label="main navigation"
      data-testid="main-navigation"
      className="w-full"
    >
      <div className="flex flex-col sm:flex-row">
        <div className="flex-1">
          <div className="flex sm:flex-row">
            <Link to="/" className="flex-1">
              <a href="/" className="flex items-center justify-center h-8 w-8 rounded-full bg-gray-50">
                <svg
                  focusable="false"
                  width="18"
                  height="18"
                  viewBox="0 0 18 18"
                  aria-hidden="true"
                  role="img"
                >
                  <circle cx="9" cy="9" r="8" stroke="currentColor" fill="none" />
                  <path d="M9 1a1 1 0 0 1 1 1v7a1 1 0 0 1-2 0V2a1 1 0 0 1 1-1z" fill="currentColor" />
                </svg>
              </a>
            </Link>
            <Link to="/queue" className="flex-1">
              <a href="/queue" className="flex items-center justify-center h-8 w-8 rounded-full bg-gray-50">
                <svg
                  focusable="false"
                  width="18"
                  height="18"
                  viewBox="0 0 18 18"
                  aria-hidden="true"
                  role="img"
                >
                  <path d="M9 3v12a1 1 0 0 1-2 0V3a1 1 0 0 1 2 0z" fill="currentColor" />
                </svg>
              </a>
            </Link>
            <Link to="/history" className="flex-1">
              <a href="/history" className="flex items-center justify-center h-8 w-8 rounded-full bg-gray-50">
                <svg
                  focusable="false"
                  width="18"
                  height="18"
                  viewBox="0 0 18 18"
                  aria-hidden="true"
                  role="img"
                >
                  <path d="M3 3l12 12 12-12" fill="none" stroke="currentColor" />
                  <path d="M15 3l-12 12-12-12" fill="none" stroke="currentColor" />
                </svg>
              </a>
            </Link>
            <Link to="/reading-lists" className="flex-1">
              <a href="/reading-lists" className="flex items-center justify-center h-8 w-8 rounded-full bg-gray-50">
                <svg
                  focusable="false"
                  width="18"
                  height="18"
                  viewBox="0 0 18 18"
                  aria-hidden="true"
                  role="img"
                >
                  <path d="M3 3l12 12 12-12" fill="none" stroke="currentColor" />
                  <path d="M15 3l-12 12-12-12" fill="none" stroke="currentColor" />
                </svg>
              </a>
            </Link>
          </div>
          <div className="mt-4 sm:mt-0">
            <Link to="/queue" className="block w-full sm:w-auto text-sm font-medium text-gray-700 hover:text-gray-900">
              My Comics
            </Link>
            <Link to="/history" className="block w-full sm:w-auto text-sm font-medium text-gray-700 hover:text-gray-900">
              History
            </Link>
            <Link to="/reading-lists" className="block w-full sm:w-auto text-sm font-medium text-gray-700 hover:text-gray-900">
              Reading Lists
            </Link>
          </div>
        </div>
        <div className="flex-1 sm:flex-row sm:ml-4 sm:mt-0">
          <Link to="/more" className="flex items-center">
            <button
              ref={moreButtonRef}
              className="flex items-center gap-1 px-2 py-1 text-sm font-medium text-gray-700 hover:text-gray-900 focus:outline-none focus:ring-2 focus:ring-offset-2 focus:ring-indigo-500"
              onClick={() => setIsMoreOpen(prev => !prev)}
              aria-expanded={isMoreOpen}
              aria-controls="more-menu"
            >
              More
            </button>
            <div
              ref={moreMenuRef}
              className="absolute hidden w-full sm:w-auto rounded-md bg-white shadow-lg mt-1 sm:mt-0 z-50"
              id="more-menu"
            >
              <div className="py-2">
                <div className="px-4">
                  <h3 className="text-sm font-medium text-gray-900">Explore</h3>
                  <ul className="mt-1 space-y-1">
                    <li>
                      <a
                        href="/explore"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        Browse
                      </a>
                    </li>
                    <li>
                      <a
                        href="/discover"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        Discover
                      </a>
                    </li>
                    <li>
                      <a
                        href="/recommendations"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        Recommendations
                      </a>
                    </li>
                  </ul>
                </div>
              </div>
              <div className="py-2">
                <div className="px-4">
                  <h3 className="text-sm font-medium text-gray-900">Account & help</h3>
                  <ul className="mt-1 space-y-1">
                    <li>
                      <a
                        href="/account"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        My Account
                      </a>
                    </li>
                    <li>
                      <a
                        href="/settings"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        Settings
                      </a>
                    </li>
                    <li>
                      <a
                        href="/help"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        Help
                      </a>
                    </li>
                  </ul>
                </div>
              </div>
              <div className="py-2">
                <div className="px-4">
                  <h3 className="text-sm font-medium text-gray-900">More</h3>
                  <ul className="mt-1 space-y-1">
                    <li>
                      <a
                        href="/whats-new"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        What's New
                      </a>
                    </li>
                    <li>
                      <a
                        href="/glossary"
                        className="block w-full text-sm text-gray-700 hover:text-gray-900"
                      >
                        Glossary
                      </a>
                    </li>
                  </ul>
                </div>
              </div>
            </div>
          </Link>
        </div>
      </div>
    </nav>
  )
}