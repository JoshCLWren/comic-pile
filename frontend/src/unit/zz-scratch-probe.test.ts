import { expect, it } from 'vitest'

it('inspects BroadcastChannel in this environment', () => {
  const ctor = globalThis.BroadcastChannel
  const channel = new ctor('probe')
  const proto = Object.getOwnPropertyNames(Object.getPrototypeOf(channel)).join(',')
  channel.close()
  expect(`CTOR=${ctor.name} PROTO=${proto}`).toBe('show-me')
})
