import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import { SelectionAnimationPreview } from '../components/SelectionAnimationPreview'
import type { NonDieSelectionAnimation } from '../pages/RollPage/selectionAnimations'

const CASES: Array<[NonDieSelectionAnimation, string]> = [
  ['wheel', 'selection-wheel'],
  ['longbox', 'roll-longbox-animation'],
  ['deck', 'selection-deck-animation'],
  ['grid', 'selection-animation-grid'],
]

describe('SelectionAnimationPreview', () => {
  for (const [animation, testId] of CASES) {
    it(`plays the ${animation} animation with sample data`, () => {
      render(<SelectionAnimationPreview animation={animation} />)

      const preview = screen.getByTestId('selection-animation-preview')
      expect(preview).toHaveAttribute('data-preview-animation', animation)
      expect(screen.getByTestId(testId)).toHaveAttribute('data-selection-animation', animation)
      expect(screen.getByText(/Sample preview/)).toBeInTheDocument()
    })
  }
})
