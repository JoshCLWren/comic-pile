import { describe, it } from 'vitest'
import { writeFileSync } from 'node:fs'
import { navItemsForGroup } from '../routes/routeDeclarations'

describe('dump', () => {
  it('dumps nav items', () => {
    const out: unknown[] = []
    for (const g of ['reading', 'explore', 'account'] as const) {
      out.push({ group: g })
      for (const item of navItemsForGroup(g)) {
        out.push({ path: item.path, label: item.label, mobileLabel: item.mobileLabel, ariaLabel: item.ariaLabel, icon: item.icon })
      }
    }
    writeFileSync('/tmp/opencode/navdump.json', JSON.stringify(out, null, 1))
  })
})
