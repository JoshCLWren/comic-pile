import { expect } from 'vitest'
import { screen } from '../../test/renderWithQueryClient'

/** #8338: the direct-read editor states its real committed effects instead
 * of the retired "does not change the die or My Comics" claim. */
export function expectDirectRatingEffectCopy() {
  expect(screen.getByTestId('comic-issue-rating-effect')).toHaveTextContent(
    'Saving a rating updates your die, reading order and My Comics.',
  )
  expect(screen.queryByText(/does not change the die/)).not.toBeInTheDocument()
}
