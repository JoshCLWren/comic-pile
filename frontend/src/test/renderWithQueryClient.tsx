import { render as renderUi, renderHook as renderTestHook, type RenderOptions, type RenderHookOptions } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { queryClient } from '../query/queryClient'

export * from '@testing-library/react'

// Cache writes made by app services and queries made during a render share the
// same client. A caller can still provide a nearer provider for a particular test.
function withQueryClient(Inner: RenderOptions['wrapper']) {
  return function TestQueryProvider({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={queryClient}>{Inner ? <Inner>{children}</Inner> : children}</QueryClientProvider>
  }
}

export function render(ui: ReactNode, options?: RenderOptions) {
  return renderUi(ui, { ...options, wrapper: withQueryClient(options?.wrapper) })
}

export function renderHook<Result, Props>(callback: (props: Props) => Result, options?: RenderHookOptions<Props>) {
  return renderTestHook(callback, { ...options, wrapper: withQueryClient(options?.wrapper) })
}
