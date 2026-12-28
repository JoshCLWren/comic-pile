import { describe, expect, it } from 'vitest'

import { APP_ROUTES } from '../routes/routeDeclarations'


describe('What’s new wiring', () => {
  it('keeps the authenticated route and More-menu link wired to the page', () => {
    const route = APP_ROUTES.find(entry => entry.path === '/whats-new')

    expect(route?.kind).toBe('component')
    if (route?.kind !== 'component') return
    expect(route.layout).toBe('private')
    expect(route.key).toBe('whatsNew')
    expect(route.nav?.group).toBe('account')
    expect(route.nav?.label).toBe("What's New")
  })
})
