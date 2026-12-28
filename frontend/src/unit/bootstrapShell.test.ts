import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { startBootstrapShellLifecycle } from '../bootstrapShell'
import {
  buildLandingStructuredData,
  LANDING_FEATURES,
  resolveProductionOrigin,
  SITE_DESCRIPTION,
  STRUCTURED_DATA_SCRIPT_ID,
} from '../seo/structuredData'

describe('first-paint shell markup (#6452)', () => {
  it('renders the pre-React shell with inline SVG icons and no emoji', () => {
    const html = readFileSync(resolve(process.cwd(), 'index.html'), 'utf8')
    const shellStart = html.indexOf('<div id="bootstrap-shell"')
    const shellEnd = html.indexOf('<div id="root">')
    expect(shellStart).toBeGreaterThanOrEqual(0)
    expect(shellEnd).toBeGreaterThan(shellStart)
    const shellMarkup = html.slice(shellStart, shellEnd)
    // Emoji render differently per device and never match the app's icon set;
    // first-paint decoration must be inline SVG (React is not loaded yet).
    expect(shellMarkup).not.toMatch(
      /[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{1F1E6}-\u{1F1FF}\u{FE0F}]/u,
    )
    // Assert the structure (parseable inline SVG icons), not a pinned markup
    // string, so legitimate markup edits do not break this guard.
    const shell = new DOMParser().parseFromString(shellMarkup, 'text/html')
    expect(shell.querySelector('#bootstrap-shell svg')).not.toBeNull()
    expect(shell.querySelectorAll('#bootstrap-shell svg').length).toBeGreaterThanOrEqual(5)
  })
})

describe('committed bootstrap metadata (#7834)', () => {
  /**
   * Read the JSON-LD graph committed in the non-JS bootstrap page.
   *
   * @returns The parsed `@graph` nodes the prerendered head ships.
   */
  function committedStructuredDataNodes(): Array<{ '@type': string; featureList?: string[] }> {
    const html = readFileSync(resolve(process.cwd(), 'index.html'), 'utf8')
    const match = new RegExp(
      `<script[^>]*id="${STRUCTURED_DATA_SCRIPT_ID}"[^>]*>([\\s\\S]*?)</script>`,
    ).exec(html)
    expect(match).not.toBeNull()
    // SAFETY: the committed block is JSON.stringify output from
    // buildLandingStructuredData, so it parses to the documented graph shape.
    const parsed = JSON.parse(match?.[1] ?? '{}') as {
      '@graph'?: Array<{ '@type': string; featureList?: string[] }>
    }
    expect(parsed['@graph']).toBeDefined()
    return parsed['@graph'] ?? []
  }

  it('keeps the prerendered feature claims equal to the canonical landing features', () => {
    const application = committedStructuredDataNodes().find(node => node['@type'] === 'SoftwareApplication')
    expect(application).toBeDefined()
    // The static head is what crawlers that never run React see, so a stale
    // copy would claim a feature the landing page no longer shows. Compare it
    // against the single source of truth instead of pinning the strings.
    expect(application?.featureList).toEqual([...LANDING_FEATURES])
  })

  it('keeps the prerendered graph equal to the landing graph the app renders', () => {
    const committed = committedStructuredDataNodes()
    const landing = buildLandingStructuredData(resolveProductionOrigin())['@graph']
    expect(committed).toHaveLength(landing.length)
    expect(committed.map(node => node['@type'])).toEqual(landing.map(node => node['@type']))
    const application = committed.find(node => node['@type'] === 'SoftwareApplication')
    // The landing graph carries the same feature list and description the
    // committed block must show, so one source of truth feeds both.
    expect(application?.featureList).toEqual([...LANDING_FEATURES])
    expect(SITE_DESCRIPTION).toContain('reading-order aware and self-hosted')
  })
})

describe('startBootstrapShellLifecycle', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    document.body.innerHTML = `
      <div id="bootstrap-shell">
        <p data-bootstrap-status data-state="loading">Starting…</p>
      </div>
      <div id="root"></div>
    `
  })

  afterEach(() => {
    vi.useRealTimers()
    document.body.innerHTML = ''
  })

  it('removes the static shell once the React auth-loading state mounts with the app-shell-ready marker', async () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement

    startBootstrapShellLifecycle(root, shell)
    root.innerHTML = '<div class="flex min-h-screen items-center justify-center text-center" data-app-shell-ready>Preparing your reading desk...</div>'
    await Promise.resolve()

    expect(document.getElementById('bootstrap-shell')).toBeNull()
  })

  it('reports a slow start without claiming the backend is reconnecting', () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement

    startBootstrapShellLifecycle(root, shell, 100)
    vi.advanceTimersByTime(100)

    const status = shell.querySelector<HTMLElement>('[data-bootstrap-status]')
    expect(status?.dataset.state).toBe('slow')
    expect(status?.textContent).toContain('taking longer than usual')
    expect(status?.textContent).not.toMatch(/reconnect/i)
    expect(status?.textContent).not.toMatch(/unavailable|outage|down/i)
    expect(document.getElementById('bootstrap-shell')).toBe(shell)
  })

  it('does not treat a presentation class as application readiness', async () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement

    startBootstrapShellLifecycle(root, shell)
    root.innerHTML = '<main class="min-h-screen">Still resolving</main>'
    await Promise.resolve()

    expect(document.getElementById('bootstrap-shell')).toBe(shell)
  })

  it('removes the static shell only after a resolved application layout renders', async () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement

    startBootstrapShellLifecycle(root, shell)
    root.innerHTML = '<main class="min-h-screen" data-app-shell-ready>Ready</main>'
    await Promise.resolve()

    expect(document.getElementById('bootstrap-shell')).toBeNull()
  })

  it('removes the shell immediately when the application is already ready', () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement
    root.innerHTML = '<main data-app-shell-ready>Ready</main>'

    const lifecycle = startBootstrapShellLifecycle(root, shell)

    expect(document.getElementById('bootstrap-shell')).toBeNull()
    expect(() => lifecycle.disconnect()).not.toThrow()
  })

  it('disconnects observation and cancels the delayed-status timer', async () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement
    const lifecycle = startBootstrapShellLifecycle(root, shell, 100)

    lifecycle.disconnect()
    root.innerHTML = '<main data-app-shell-ready>Ready</main>'
    await Promise.resolve()
    vi.advanceTimersByTime(100)

    expect(document.getElementById('bootstrap-shell')).toBe(shell)
    expect(shell.querySelector<HTMLElement>('[data-bootstrap-status]')?.dataset.state).toBe('loading')
  })

  it('is safe when the static shell is absent', () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement

    expect(() => startBootstrapShellLifecycle(root, null).disconnect()).not.toThrow()
  })

  it('removes the loading navigation shell when the app becomes ready (issue #1245)', async () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement
    shell.innerHTML = `
      <main>
        <p data-bootstrap-status data-state="loading">Opening your reading desk and checking your session…</p>
      </main>
      <nav class="bootstrap-shell__nav" aria-label="ComicPile navigation loading"></nav>
    `

    startBootstrapShellLifecycle(root, shell)

    expect(shell.querySelector('.bootstrap-shell__nav')).not.toBeNull()

    root.innerHTML = '<div class="flex min-h-screen items-center justify-center text-center" data-app-shell-ready>Preparing your reading desk...</div>'
    await Promise.resolve()

    expect(document.getElementById('bootstrap-shell')).toBeNull()
    expect(document.querySelector('.bootstrap-shell__nav')).toBeNull()
  })

  it('removes the shell via failsafe timeout when ready marker never appears', () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement

    startBootstrapShellLifecycle(root, shell, 100, 200)
    vi.advanceTimersByTime(200)

    expect(document.getElementById('bootstrap-shell')).toBeNull()
  })

  it('removes the shell via failsafe when rendered content lacks the ready marker', async () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement

    startBootstrapShellLifecycle(root, shell, 100, 200)
    root.innerHTML = '<main class="min-h-screen">Still resolving</main>'
    await Promise.resolve()

    expect(document.getElementById('bootstrap-shell')).toBe(shell)

    vi.advanceTimersByTime(200)

    expect(document.getElementById('bootstrap-shell')).toBeNull()
  })

  it('cancels failsafe when ready marker appears before failsafe timeout', async () => {
    // SAFETY: the queried node is the element the component rendered under test
    const root = document.getElementById('root') as HTMLElement
    // SAFETY: the queried node is the element the component rendered under test
    const shell = document.getElementById('bootstrap-shell') as HTMLElement

    startBootstrapShellLifecycle(root, shell, 100, 200)
    vi.advanceTimersByTime(100)
    root.innerHTML = '<main data-app-shell-ready>Ready</main>'
    await Promise.resolve()
    vi.advanceTimersByTime(200)

    expect(document.getElementById('bootstrap-shell')).toBeNull()
  })
})
