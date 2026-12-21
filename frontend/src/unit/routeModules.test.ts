import { describe, expect, it, vi } from 'vitest'
import type { RouteModule } from '../routes/routeDeclaration'
import { loadRouteModule } from '../routes/routeModules'

const KEY = 'readingLists'
const RELOAD_MARKER = 'comic-pile:route-chunk-reload'

function memoryStorage(initial: Record<string, string> = {}) {
  const values = new Map(Object.entries(initial))
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key),
    values,
  }
}

const module: RouteModule = { default: () => null }

describe('loadRouteModule', () => {
  it('returns the route module and clears an earlier reload marker', async () => {
    const storage = memoryStorage({ [RELOAD_MARKER]: '1' })
    const reload = vi.fn()

    await expect(loadRouteModule(KEY, {
      modules: { [KEY]: async () => module },
      reload,
      storage,
    })).resolves.toBe(module)

    expect(reload).not.toHaveBeenCalled()
    expect(storage.values.has(RELOAD_MARKER)).toBe(false)
  })

  it('reloads once for a stale chunk and surfaces a second failure', async () => {
    const storage = memoryStorage()
    const reload = vi.fn()
    const failed = { [KEY]: async (): Promise<RouteModule> => { throw new Error('stale chunk') } }

    // The first failure reloads and stays pending while the document is replaced.
    void loadRouteModule(KEY, { modules: failed, reload, storage })
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1))
    expect(storage.values.get(RELOAD_MARKER)).toBe('1')

    // If the reload did not fix it, the same tab must not loop; the boundary
    // gets the real error.
    await expect(loadRouteModule(KEY, { modules: failed, reload, storage })).rejects.toThrow('stale chunk')
    expect(reload).toHaveBeenCalledTimes(1)
  })

  it('does not reload when storage cannot remember the attempt', async () => {
    const reload = vi.fn()

    await expect(loadRouteModule(KEY, {
      modules: { [KEY]: async (): Promise<RouteModule> => { throw new Error('offline chunk') } },
      reload,
      storage: null,
    })).rejects.toThrow('offline chunk')

    expect(reload).not.toHaveBeenCalled()
  })
})
