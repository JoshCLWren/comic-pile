import { useMutation } from '@tanstack/react-query'
import { useLikedPreference } from '../hooks/useLikedThreshold'
import { rollKeys } from '../query/rollKeys'
import { preferencesApi } from '../services/api-preferences'

export function SpecialDicePreference() {
  const { query, client, key } = useLikedPreference()
  const save = useMutation({
    mutationFn: ({ enabled }: { enabled: boolean; key: typeof key }) =>
      preferencesApi.patch({ special_faces_enabled: enabled }),
    onSuccess: async (updated, request) => {
      client.setQueryData(request.key, updated)
      // The die resource owns its size; the eligibility resource owns the
      // actual face plan. Refresh both rather than editing face artwork here.
      await Promise.all([
        client.invalidateQueries({ queryKey: rollKeys.dieState() }),
        client.invalidateQueries({ queryKey: rollKeys.eligibleIssueIdsAll() }),
      ])
    },
  }, client)
  return (
    <section aria-labelledby="special-dice-heading" className="surface-panel rounded-2xl p-4 md:p-5">
      <h2 id="special-dice-heading" className="text-base font-bold">Dice preferences</h2>
      <label className="mt-2 flex min-h-11 items-center gap-2">
        <input type="checkbox" aria-describedby="special-dice-help"
          checked={query.data?.special_faces_enabled ?? false}
          disabled={!query.data || save.isPending}
          onChange={event => save.mutate({ enabled: event.currentTarget.checked, key })} />
        Special dice faces
      </label>
      <p id="special-dice-help" className="text-sm text-[var(--theme-text-muted)]">
        Adds bonus faces like Deep Cut (something from your history) and Finish Him! (a series you're close to finishing).
      </p>
      {query.isError && <p role="alert">Couldn't load your dice preference. <button type="button" onClick={() => void query.refetch()}>Try again</button></p>}
      {save.isError && <p role="alert">Couldn't save your dice preference. Try the switch again.</p>}
    </section>
  )
}
