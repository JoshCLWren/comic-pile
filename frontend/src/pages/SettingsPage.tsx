import { useNavigate } from 'react-router-dom'
import api from '../services/api'
import { useAuth } from '../contexts/AuthContext'

export default function SettingsPage() {
  const { authState, logout } = useAuth()
  const navigate = useNavigate()
  const user = authState.user

  const handleLogout = async () => {
    try {
      await api.post('/v2/auth/logout', null, { skipAuthRedirect: true })
    } catch (err: unknown) {
      console.error('Logout API failed:', err)
    }
    logout()
    navigate('/login')
  }

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <p className="text-[10px] font-black uppercase tracking-[0.16em] text-[var(--theme-text-dim)]">Account</p>
        <h1 className="text-2xl font-black text-[var(--theme-text-primary)]">Settings</h1>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Manage your account and review the preferences Comic Pile currently supports.
        </p>
      </header>

      <section aria-labelledby="settings-account" className="surface-panel rounded-2xl p-4 md:p-5">
        <h2 id="settings-account" className="text-base font-bold text-[var(--theme-text-primary)]">Account</h2>
        <dl className="mt-4 space-y-3 text-sm">
          <div className="flex items-start justify-between gap-4 border-b border-[var(--theme-border)] pb-3">
            <dt className="text-[var(--theme-text-muted)]">Username</dt>
            <dd className="font-medium text-[var(--theme-text-primary)]">{user?.username ?? '—'}</dd>
          </div>
          {user?.email ? (
            <div className="flex items-start justify-between gap-4 border-b border-[var(--theme-border)] pb-3">
              <dt className="text-[var(--theme-text-muted)]">Email</dt>
              <dd className="font-medium text-[var(--theme-text-primary)] break-all text-right">{user.email}</dd>
            </div>
          ) : null}
          <div className="flex items-center justify-between gap-4 pt-1">
            <div>
              <p className="font-medium text-[var(--theme-text-primary)]">Sign out</p>
              <p className="text-xs text-[var(--theme-text-muted)]">End this session on this device.</p>
            </div>
            <button
              type="button"
              onClick={handleLogout}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Sign out
            </button>
          </div>
        </dl>
      </section>

      <section aria-labelledby="settings-preferences" className="surface-panel rounded-2xl p-4 md:p-5">
        <h2 id="settings-preferences" className="text-base font-bold text-[var(--theme-text-primary)]">Preferences</h2>
        <div className="mt-4 space-y-3 text-sm">
          <div className="flex items-start justify-between gap-4 border-b border-[var(--theme-border)] pb-3">
            <div>
              <p className="font-medium text-[var(--theme-text-primary)]">Reduced motion</p>
              <p className="text-xs text-[var(--theme-text-muted)]">Comic Pile follows your device accessibility setting.</p>
            </div>
            <span className="rounded-full border border-[var(--theme-border)] px-3 py-1 text-xs font-medium text-[var(--theme-text-muted)]">System</span>
          </div>
          <div className="flex items-start justify-between gap-4 pt-1">
            <div>
              <p className="font-medium text-[var(--theme-text-primary)]">Appearance</p>
              <p className="text-xs text-[var(--theme-text-muted)]">Night Shift is the fixed visual identity. There is no theme selector.</p>
            </div>
            <span className="rounded-full border border-[var(--theme-border)] px-3 py-1 text-xs font-medium text-[var(--theme-text-muted)]">Night Shift</span>
          </div>
        </div>
      </section>
    </div>
  )
}
