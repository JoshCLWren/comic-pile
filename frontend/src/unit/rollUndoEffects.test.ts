import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'
import { applyUndoneRollRating } from '../query/rollUndoEffects'
import { queryKeys } from '../query/queryKeys'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'

describe('applyUndoneRollRating (#6026)', () => {
  it('clears the cached last-read record named by the undone rating', () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.roll.lastRead(), { id: 42 })

    applyUndoneRollRating(client, 42)

    expect(client.getQueryData(queryKeys.roll.lastRead())).toBeNull()
  })

  it('leaves the browser snooze cookie to the undo handler (shelf derives from it)', () => {
    const client = new QueryClient()
    writeRollSnoozes([99])

    applyUndoneRollRating(client, 42)

    expect(readRollSnoozes()).toEqual([99])
  })

  it('is safe when no last-read record is cached', () => {
    const client = new QueryClient()

    expect(() => applyUndoneRollRating(client, 42)).not.toThrow()
    expect(client.getQueryData(queryKeys.roll.lastRead())).toBeNull()
  })
})
