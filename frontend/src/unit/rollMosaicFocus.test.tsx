import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { parse } from 'postcss'
import { describe, expect, it } from 'vitest'
import CreatorExhibitCanvas from '../components/CreatorExhibitCanvas'
import { render, screen } from '../test/renderWithQueryClient'

describe('Roll mosaic focus', () => {
  it('targets the decorative scrim behind the die, not the die or another gallery', () => {
    const covers = Array.from({ length: 6 }, (_, index) => ({
      id: String(index),
      coverUrl: `/covers/${index}.jpg`,
    }))
    render(
      <div className="roll-stage">
        <CreatorExhibitCanvas covers={covers} width={390} height={400} />
        <button type="button">Roll</button>
      </div>,
    )
    // jsdom does not serialize every CSS property used by Chromium. Read the
    // actual declarations, then test their selector against the rendered DOM.
    const css = readFileSync(resolve(__dirname, '../components/AmbientCoverCanvas.css'), 'utf8')
    const rules = parse(css).nodes.filter((node) => node.type === 'rule')
    const focus = rules.find((rule) => rule.selector === '.roll-stage .ambient-cover-canvas__scrim')
    if (!focus) throw new Error('No Roll-specific mosaic focus rule')
    expect(focus.nodes).toEqual(expect.arrayContaining([
      expect.objectContaining({ type: 'decl', prop: 'mask-image', value: expect.stringContaining('radial-gradient') }),
      expect.objectContaining({ type: 'decl', prop: 'backdrop-filter', value: expect.stringMatching(/blur\([1-9]/) }),
    ]))
    const scrim = screen.getByTestId('ambient-cover-scrim')
    expect(scrim.matches(focus.selector)).toBe(true)
    expect(screen.getByRole('button', { name: 'Roll' }).matches(focus.selector)).toBe(false)
    scrim.closest('.roll-stage')?.classList.remove('roll-stage')
    expect(scrim.matches(focus.selector)).toBe(false)
  })
})
