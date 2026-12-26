import { describe, it } from 'vitest'
import { navItemsForGroup } from '../routes/routeDeclarations'

describe('dump', () => {
  it('dumps nav items', () => {
    for (const g of ['reading', 'explore', 'account'] as const) {
      console.log('GROUP', g)
      for (const item of navItemsForGroup(g)) {
        console.log(JSON.stringify({ path: item.path, label: item.label, mobileLabel: item.mobileLabel, ariaLabel: item.ariaLabel, icon: item.icon }))
      }
    }
  })
})
