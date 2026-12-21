import { useMutation } from '@tanstack/react-query'
import { useLikedPreference } from '../hooks/useLikedThreshold'
import { preferencesApi } from '../services/api-preferences'

export function LikedPreference() {
  const { query, key, client } = useLikedPreference()
  const save = useMutation({
    mutationFn: ({ value }: { value: number; key: typeof key }) =>
      preferencesApi.patch({ liked_threshold: value }),
    onSuccess: (updated, request) => client.setQueryData(request.key, updated),
  }, client)
  return (
    <section aria-labelledby="liked-preference" className="surface-panel rounded-2xl p-4 md:p-5">
      <h2 id="liked-preference" className="text-base font-bold">Rating preferences</h2>
      <label className="mt-3 block" htmlFor="liked-line">Liked it</label>
      <select id="liked-line" aria-describedby="liked-line-help" className="min-h-11"
        value={query.data?.liked_threshold ?? ''} disabled={!query.data || save.isPending}
        onChange={(event) => save.mutate({ value: Number(event.target.value), key })}>
        {!query.data && <option value="">Unavailable</option>}
        {Array.from({ length: 10 }, (_, i) => (i + 1) / 2).map((value) =>
          <option key={value} value={value}>{value.toFixed(1)}</option>)}
      </select>
      <p id="liked-line-help" className="text-sm text-[var(--theme-text-muted)]">
        Ratings at or above this move a series up your queue and make the die smaller.
      </p>
      {query.isError && <p role="alert">Couldn't load your rating preference. <button type="button" onClick={() => void query.refetch()}>Try again</button></p>}
      {save.isError && <p role="alert">Couldn't save your rating preference. Choose a value to try again.</p>}
    </section>
  )
}
