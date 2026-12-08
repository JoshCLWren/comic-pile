import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import ReadingModeLauncher from './components/ReadingModeLauncher'

// Temporary screenshot harness for #6454 evidence; deleted after capture.
createRoot(document.getElementById('root') as HTMLElement).render(
  <StrictMode>
    <div className="mx-auto max-w-2xl p-6">
      <ReadingModeLauncher />
    </div>
  </StrictMode>,
)
