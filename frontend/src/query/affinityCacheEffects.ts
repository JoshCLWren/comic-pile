import type { QueryClient } from '@tanstack/react-query'
import { affinityKeys } from './affinityKeys'

/** Discard pre-edit estimates before refreshing, without holding up a write. */
export async function refreshIssueAffinity(client: QueryClient): Promise<void> {
  await client.cancelQueries({ queryKey: affinityKeys.all })
  await client.invalidateQueries({ queryKey: affinityKeys.all })
}
