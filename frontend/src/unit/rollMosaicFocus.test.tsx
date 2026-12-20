import { describe, expect, it } from 'vitest'
import CreatorExhibitCanvas from '../components/CreatorExhibitCanvas'
import { render, screen } from '../test/renderWithQueryClient'
import styles from '../components/AmbientCoverCanvas.css?raw'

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
    const sheet = document.createElement('style')
    sheet.textContent = styles
    document.head.appendChild(sheet)
    try {
      const focus = Array.from(sheet.sheet?.cssRules ?? []).find(
        (rule): rule is CSSStyleRule =>
          'selectorText' in rule && rule.cssText.includes('backdrop-filter:'),
      )
      expect(focus).toBeDefined()
      if (!focus) throw new Error('No mosaic depth-of-field rule')
      const scrim = screen.getByTestId('ambient-cover-scrim')
      expect(scrim.matches(focus.selectorText)).toBe(true)
      expect(screen.getByRole('button', { name: 'Roll' }).matches(focus.selectorText)).toBe(false)
      expect(focus.style.getPropertyValue('mask-image')).toContain('radial-gradient')
      expect(focus.style.getPropertyValue('backdrop-filter')).toMatch(/blur\([1-9]/)
      scrim.closest('.roll-stage')?.classList.remove('roll-stage')
      expect(scrim.matches(focus.selectorText)).toBe(false)
    } finally {
      sheet.remove()
    }
  })
})
