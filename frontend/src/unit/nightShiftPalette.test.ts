/**
 * Night Shift is the sole visual identity (#5980), resolved in an explicit
 * Light or Dark mode since #6639. These guards keep the one-palette contract
 * in both modes: exact approved Dark colors, exact owner-reference Light
 * colors, legacy aliases that follow the active mode, die pixels unchanged
 * across modes, and WCAG AA contrast for text and status roles.
 */
import { describe, expect, it } from 'vitest'











// Directional border sides (border-t-*, border-r-*, border-b-*, border-l-*, plus x/y)
// must be covered too: `border-t-amber-500` does not match a plain `border-<palette>` guard.
const retiredUtility = /(?:bg|text|border(?:-[trblxy])?|ring|from|to|via|placeholder|divide|outline|shadow|accent|caret|fill|stroke|ring-offset)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d+/


describe('Night Shift boot and storage contract (#5980, modes #6639)', () => {

  it('matches directional retired border utilities in the palette guard', () => {
    for (const utility of [
      'border-amber-500',
      'border-t-amber-500',
      'border-r-rose-400',
      'border-b-blue-600',
      'border-l-stone-200',
      'border-x-red-500',
      'border-y-emerald-500',
    ]) {
      expect(retiredUtility.test(utility), `${utility} must match the guard`).toBe(true)
    }
  })
})
