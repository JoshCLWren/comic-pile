import { createContext, useContext, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'
import { render, renderHook } from '../test/renderWithQueryClient'
import { queryClient } from '../query/queryClient'

const Label = createContext('missing')
function Inner({ children }: { children: ReactNode }) {
  return <Label.Provider value="inner">{children}</Label.Provider>
}
const key = ['render-provider-contract']

describe('explicit query rendering', () => {
  it('shares service writes across UI and hook renders while preserving the caller wrapper and rerender props', () => {
    queryClient.setQueryData(key, 'cached')
    function Probe() {
      const client = useQueryClient()
      return <output>{client.getQueryData<string>(key)}:{useContext(Label)}</output>
    }
    const ui = render(<Probe />, { wrapper: Inner })
    expect(ui.getByText('cached:inner')).toBeInTheDocument()
    const hook = renderHook(({ version }: { version: number }) => ({
      client: useQueryClient(), label: useContext(Label), version,
    }), { initialProps: { version: 1 }, wrapper: Inner })
    expect(hook.result.current.client).toBe(queryClient)
    expect(hook.result.current.label).toBe('inner')
    hook.rerender({ version: 2 })
    expect(hook.result.current.version).toBe(2)
  })
  it('starts with a cleared singleton cache', () => {
    const { result } = renderHook(() => useQueryClient())
    expect(result.current).toBe(queryClient)
    expect(result.current.getQueryData(key)).toBeUndefined()
  })
})
