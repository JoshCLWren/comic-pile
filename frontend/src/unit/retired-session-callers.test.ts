import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { queryKeys } from '../query/queryKeys'

const srcRoot = resolve(__dirname, '..')

// Only shipped source is scanned, recursively: nested page/component folders
// are where most callers live. Unit tests and E2E specs intentionally name
// retired paths to assert their absence; generated artifacts are validated by
// generated-v1-only-paths.test.ts.
const LIVE_SOURCE_DIRS = [
  'services',
  'hooks',
  'pages',
  'components',
  'query',
  'contexts',
  'routes',
  'types',
]
const LIVE_SOURCE_FILES = ['App.tsx']

const RETIRED_CALLS: ReadonlyArray<{ label: string; pattern: RegExp }> = [
  { label: 'retired session list/single reads', pattern: /\/v1\/sessions|\/api\/v1\/sessions|\/api\/sessions/ },
  { label: 'retired current-session read', pattern: /sessions\/current/ },
  { label: 'retired restore-session-start action', pattern: /restore-session-start/ },
  { label: 'retired v1/unversioned undo reads', pattern: /\/v1\/undo|\/api\/undo/ },
  { label: 'retired v2 read-only session reads (#5886)', pattern: /\/v2\/readingSessions\b|\b(?:listReadingSessions|getReadingSession|getSessionDetails|listSessionSnapshots)\(/ },
  { label: 'retired v2 undo snapshot listing (#5886)', pattern: /\/v2\/undo\/[^'"`\s]+\/snapshots(?:['"`?]|$)|`[^`\n]*\/snapshots`|\b(?:listUndoSnapshots|listSnapshots)\b/ },
  { label: 'retired session page route (#5886)', pattern: /\/sessions\// },
]

const RETIRED_SESSION_WIRE_TYPES = /\b(?:SessionCurrent|SessionSummary|SessionListResponse)\b/

function liveSourceFiles(): string[] {
  const files: string[] = []
  const collect = (directory: string): void => {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = resolve(directory, entry.name)
      if (entry.isDirectory()) {
        collect(path)
      } else if (entry.isFile() && /\.(ts|tsx)$/.test(entry.name)) {
        files.push(path)
      }
    }
  }
  for (const dir of LIVE_SOURCE_DIRS) {
    const absolute = resolve(srcRoot, dir)
    if (existsSync(absolute)) collect(absolute)
  }
  for (const file of LIVE_SOURCE_FILES) {
    const path = resolve(srcRoot, file)
    if (existsSync(path)) files.push(path)
  }
  return files
}

describe('retired session/undo callers (#4839)', () => {
  it('has no shipped caller of a retired v1 session or undo path', () => {
    const violations = liveSourceFiles().flatMap((path) => {
      const source = readFileSync(path, 'utf-8')
      return RETIRED_CALLS.flatMap(({ label, pattern }) =>
        pattern.test(source) ? [`${path.replace(`${srcRoot}/`, '')}: ${label}`] : [],
      )
    })

    expect(violations).toEqual([])
  })

  it('scans nested shipped source, not just the top level of each folder', () => {
    const nested = liveSourceFiles().some((path) =>
      path.includes('/pages/RollPage/components/'),
    )

    expect(nested).toBe(true)
  })

  it('no longer ships the retired session index/current wire types', () => {
    // The types barrel re-exports one file per area (#7424), so scan every file.
    const typeFiles = readdirSync(resolve(srcRoot, 'types')).filter((name) => name.endsWith('.ts'))
    expect(typeFiles).toContain('index.ts')
    for (const name of typeFiles) {
      const typeSource = readFileSync(resolve(srcRoot, 'types', name), 'utf-8')
      expect(RETIRED_SESSION_WIRE_TYPES.test(typeSource), name).toBe(false)
    }
  })

  it('no longer ships the read-only session client, hooks or page (#5886)', () => {
    for (const retired of [
      'hooks/useSession.ts',
      'hooks/useUndo.ts',
      'services/api-sessions.ts',
      'pages/SessionPage.tsx',
    ]) {
      expect(existsSync(resolve(srcRoot, retired)), retired).toBe(false)
    }
    const barrelSource = readFileSync(resolve(srcRoot, 'hooks/index.ts'), 'utf-8')
    expect(barrelSource).not.toMatch(/useSession|useSnapshots|useUndo/)
  })

  it('keeps only the issue-create undo restore on its sessionless v2 path', () => {
    const undoSource = readFileSync(resolve(srcRoot, 'services/api-undo.ts'), 'utf-8')

    expect(undoSource).toContain('/v2/undo/snapshots/${snapshotId}/restore')
    expect(undoSource).not.toContain('/v2/undo/${sessionId}')
    expect(undoSource).not.toMatch(/client\.get\b/)
  })

  it('does not rebuild the retired session current/index cache namespace (#4839)', () => {
    // `session.current` and `session.pages` described the retired v1 session
    // reads with server lifetime/pending state. The canonical AIP-122 list key
    // below is an event-derived history view, not a resurrection of that index.
    expect(queryKeys.session).not.toHaveProperty('current')
    expect(queryKeys.session).not.toHaveProperty('pages')
    expect(queryKeys.session.list).toBeTypeOf('function')

    const retiredKeyPattern = /queryKeys\.session\.(?:current|pages)\b/
    const violations = liveSourceFiles().flatMap((path) =>
      retiredKeyPattern.test(readFileSync(path, 'utf-8')) ? [path.replace(`${srcRoot}/`, '')] : [],
    )

    expect(violations).toEqual([])
  })
})
