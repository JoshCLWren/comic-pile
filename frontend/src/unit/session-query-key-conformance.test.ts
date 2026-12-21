import { readdirSync, readFileSync, statSync } from 'fs'
import { join } from 'path'
import { expect, it } from 'vitest'

const SOURCE_ROOT = join(import.meta.dirname, '..')
const THIS_FILE = import.meta.filename

// Every production query key must be built through `queryKeys.*` in
// `frontend/src/query/queryKeys.ts`. The sessions index historically invented
// an inline `['sessions', params]` key (issue #2584) that escaped the `session`
// namespace. The session index/list/cache namespace was retired under
// #4343/#4839/#5886; any inline `['sessions'`, `['session','pages']`, or
// `queryKeys.session` reference is a regression back to the retired namespace.
const FORBIDDEN_PATTERNS = [
  "queryKey: ['sessions'",
  "queryKey: ['session','pages'",
  'queryKeys.session',
]

function collectSourceFiles(dir: string): string[] {
  const files: string[] = []
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry)
    if (statSync(full).isDirectory()) {
      files.push(...collectSourceFiles(full))
    } else if (/\.(js|jsx|ts|tsx)$/.test(entry) && full !== THIS_FILE) {
      files.push(full)
    }
  }
  return files
}

it('production query keys never resurrect the retired session namespace', () => {
  const files = collectSourceFiles(SOURCE_ROOT).filter((file) => !file.includes('/unit/'))
  const violations: string[] = []

  for (const file of files) {
    const content = readFileSync(file, 'utf-8')
    for (const pattern of FORBIDDEN_PATTERNS) {
      if (content.includes(pattern)) {
        violations.push(`${file}: found "${pattern}"`)
      }
    }
  }

  const hint =
    'The retired reading-session query namespace must not reappear as inline ' +
    'or queryKeys.session.* keys.'
  expect(violations, `${hint}\n${violations.join('\n')}`).toHaveLength(0)
})