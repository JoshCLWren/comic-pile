/**
 * Issue #6939: Reset Dice, Pick manually and Shuffle My Comics live in the
 * More Roll actions menu, so tests open the menu before choosing one.
 */
import { fireEvent, screen, waitFor } from '@testing-library/react'
import { expect } from 'vitest'
import type userEvent from '@testing-library/user-event'

export type RollMoreAction = 'Reset Dice' | 'Pick manually' | 'Shuffle My Comics'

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

/** The idle shell can render before its committed candidate window can roll. */
export async function waitForRollReady() {
  return waitFor(() => {
    const die = screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    expect(die).toBeEnabled()
    return die
  })
}
