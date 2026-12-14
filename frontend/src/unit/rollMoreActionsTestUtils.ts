/**
 * Issue #6939: Reset Dice, Pick manually and Shuffle queue live in the
 * More Roll actions menu, so tests open the menu before choosing one.
 */
import { fireEvent, screen } from '@testing-library/react'
import type userEvent from '@testing-library/user-event'

export type RollMoreAction = 'Reset Dice' | 'Pick manually' | 'Shuffle queue'

export function chooseRollMoreAction(action: RollMoreAction): void {
  fireEvent.click(screen.getByRole('button', { name: 'More Roll actions' }))
  fireEvent.click(screen.getByRole('menuitem', { name: action }))
}

export async function pickRollMoreAction(
  user: ReturnType<typeof userEvent.setup>,
  action: RollMoreAction,
): Promise<void> {
  await user.click(screen.getByRole('button', { name: 'More Roll actions' }))
  await user.click(await screen.findByRole('menuitem', { name: action }))
}
