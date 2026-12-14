import { fireEvent, screen, within } from '@testing-library/react'
import { beforeEach, expect, test } from 'vitest'
import { setAccessToken } from '../../services/api'
import { renderAppAtRoute } from './appNetworkHarness'

beforeEach(() => {
  localStorage.clear()
  setAccessToken(null)
})

test.each(['desktop', 'mobile'])('signed-in %s navigation opens a read-only demo, not the real Roll', async surface => {
  const app = renderAppAtRoute('/glossary', { auth: 'authenticated' })
  await app.settle()
  if (surface === 'mobile') {
    await app.perform('open-more', () => screen.getByRole('button', { name: 'More pages' }).click())
  }
  const navigation = screen.getByRole('navigation', {
    name: surface === 'mobile' ? 'More pages' : 'Desktop navigation',
  })
  const base = app.ledger.mark()
  await app.perform('open-demo', () => {
    within(navigation).getByRole('link', { name: 'Public demo page' }).click()
  })

  expect(app.currentPath()).toBe('/demo')
  expect(screen.getByTestId('demo-roll-page')).toBeInTheDocument()
  expect(screen.queryByTestId('demo-signup-cta')).not.toBeInTheDocument()
  expect(screen.queryByTestId('demo-login-cta')).not.toBeInTheDocument()
  await app.perform('rate-demo', () => {
    fireEvent.change(screen.getByTestId('demo-rating-input'), { target: { value: '4.5' } })
  })
  expect(screen.getByTestId('demo-rated')).toHaveTextContent('never saved')
  expect(app.rows(app.ledger.since(base))).toEqual(['GET /api/v2/demo-roll x1'])
  expect(app.ledger.unhandled()).toEqual([])
})
