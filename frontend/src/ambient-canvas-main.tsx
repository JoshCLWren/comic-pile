import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import AmbientCanvasFixture from './devtools/AmbientCanvasFixture'

const rootElement = document.getElementById('root')

if (!rootElement) {
  throw new Error('Root element not found')
}

createRoot(rootElement).render(
  <StrictMode>
    <AmbientCanvasFixture />
  </StrictMode>,
)
