import userEvent from '@testing-library/user-event'
import { screen } from '../../test/renderWithQueryClient'

type User = ReturnType<typeof userEvent.setup>

/**
 * Walk the Queue's one add entry point: ComicVine search opens first, and the
 * typed form is its in-dialog fallback (#7837).
 */
export async function openCreateDialog(user: User): Promise<void> {
  await user.click(await screen.findByTestId('queue-add-series-desktop'))
  await user.click(await screen.findByTestId('add-series-type-in'))
}
