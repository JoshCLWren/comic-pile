import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import AppErrorBoundary from './components/AppErrorBoundary'
import { ToastProvider } from './contexts/ToastProvider'
import { startBootstrapShellLifecycle } from './bootstrapShell'
import './index.css'
import App from './App'
import { initializeAppearance } from './appearance'
import { startCreatorVersionFreshness } from './query/creatorVersionFreshness'
import { queryClient } from './query/queryClient'
import { startReaderCachePersistence } from './query/readerCachePersistence'
import { readStoredAccessToken } from './services/api'

// Night Shift is the only visual identity (#5980). The inline pre-paint
// script in index.html has already resolved the per-browser System/Light/Dark
// preference (#6639); initializeAppearance re-applies it idempotently and
// keeps a System preference following OS changes for this session.
initializeAppearance()

// The library version decides when stored creator pages are reloaded (#8410).
// It goes first, so the restored queries get the area defaults.
startCreatorVersionFreshness(queryClient)

// Show the reader their last loaded data before the first network answer (#8406).
startReaderCachePersistence(queryClient, readStoredAccessToken)

const rootElement = document.getElementById('root')

if (!rootElement) {
  throw new Error('Root element not found')
}

const bootstrapShell = document.getElementById('bootstrap-shell')
const bootstrapShellLifecycle = startBootstrapShellLifecycle(rootElement, bootstrapShell)

createRoot(rootElement).render(
  <StrictMode>
    <AppErrorBoundary>
      <ToastProvider>
        <App />
      </ToastProvider>
    </AppErrorBoundary>
  </StrictMode>,
)

rootElement.classList.add('loaded')

if (import.meta.hot) {
  import.meta.hot.dispose(() => bootstrapShellLifecycle.disconnect())
}
