import { readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

/**
 * The nightly Playwright lanes load these files as Node ES modules, which
 * refuse a JSON import without `with { type: 'json' }` (#8414). Vite does not
 * care, so nothing else in pull-request CI notices.
 */
describe('JSON imports loaded by Playwright', () => {
  it('declare the json import attribute', () => {
    const root = resolve(__dirname, '../test')
    const bare = readdirSync(root, { recursive: true, encoding: 'utf8' })
      .filter((file) => /\.tsx?$/.test(file))
      .flatMap((file) =>
        readFileSync(join(root, file), 'utf8')
          .split('\n')
          .filter((line) => /^import\b.*\.json['"]/.test(line) && !/with\s*\{\s*type:\s*['"]json['"]/.test(line))
          .map((line) => `${file}: ${line}`),
      )

    expect(bare).toEqual([])
  })
})
