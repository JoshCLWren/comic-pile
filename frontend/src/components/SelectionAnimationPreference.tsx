import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useSelectionAnimationPreference } from '../hooks/useSelectionAnimationPreference'
import { preferencesApi } from '../services/api-preferences'
import {
  NON_DIE_SELECTION_ANIMATIONS,
  type NonDieSelectionAnimation,
  type SelectionAnimationPreference as Preference,
} from '../pages/RollPage/selectionAnimations'
import { SelectionAnimationPreview } from './SelectionAnimationPreview'

const OPTIONS: Array<{ value: Preference; label: string; note: string }> = [
  { value: 'auto', label: 'Rotate unlocked', note: 'Cycles through unlocked non-die animations.' },
  { value: 'die', label: 'Die roll', note: 'Signature die when the pool matches a die size.' },
  { value: 'wheel', label: 'Prize wheel', note: 'Always unlocked.' },
  { value: 'longbox', label: 'Longbox flip', note: 'Unlocks after 10 completed reads.' },
  { value: 'deck', label: 'Shuffled deck', note: 'Unlocks after 25 reads and 3 series.' },
  { value: 'grid', label: 'Grid highlight', note: 'Unlocks after 50 reads and 7 series.' },
]

function isUnlocked(value: Preference, unlockedIds: string[]): boolean {
  if (value === 'auto') return true
  return unlockedIds.includes(value)
}

function isPreviewable(value: Preference): value is NonDieSelectionAnimation {
  return NON_DIE_SELECTION_ANIMATIONS.some((candidate) => candidate === value)
}

export function SelectionAnimationPreference() {
  const { query, key, client, preference, unlockedIds } = useSelectionAnimationPreference()
  const [preview, setPreview] = useState<{ id: NonDieSelectionAnimation; nonce: number } | null>(null)
  const save = useMutation({
    mutationFn: ({ value }: { value: Preference; key: typeof key }) =>
      preferencesApi.patch({ selection_animation_preference: value }),
    onSuccess: (updated, request) => client.setQueryData(request.key, updated),
  }, client)
  const startPreview = (id: NonDieSelectionAnimation) => {
    setPreview((current) => ({ id, nonce: (current?.nonce ?? 0) + 1 }))
  }
  const previewLabel = preview
    ? OPTIONS.find((option) => option.value === preview.id)?.label ?? preview.id
    : ''

  return (
    <section aria-labelledby="selection-animation-preference" className="surface-panel rounded-2xl p-4 md:p-5">
      <h2 id="selection-animation-preference" className="text-base font-bold">Roll animation</h2>
      <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
        Choose how non-die rolls are revealed. When the roll matches a die size, the die is always used.
      </p>
      <label className="mt-3 block" htmlFor="selection-animation">Animation preference</label>
      <select
        id="selection-animation"
        aria-describedby="selection-animation-help"
        className="min-h-11"
        value={query.data ? preference : ''}
        disabled={!query.data || save.isPending}
        onChange={(event) => {
          // SAFETY: option values come from OPTIONS, which only contains valid Preference values.
          const value = event.target.value as Preference
          save.mutate({ value, key })
        }}
      >
        {!query.data && <option value="">Unavailable</option>}
        {OPTIONS.map((option) => {
          const unlocked = isUnlocked(option.value, unlockedIds)
          return (
            <option key={option.value} value={option.value} disabled={!unlocked}>
              {option.label}{!unlocked ? ' (locked)' : ''}
            </option>
          )
        })}
      </select>
      <p id="selection-animation-help" className="text-sm text-[var(--theme-text-muted)]">
        {OPTIONS.find((o) => o.value === preference)?.note ?? 'Rotate among unlocked non-die animations.'}
      </p>
      <ul className="mt-3 space-y-2 text-sm text-[var(--theme-text-muted)]" aria-label="Animation unlocks">
        {OPTIONS.flatMap((option) => {
          if (option.value === 'auto' || option.value === 'die') return []
          const unlocked = unlockedIds.includes(option.value)
          const previewable = isPreviewable(option.value) ? option.value : null
          return [(
            <li key={option.value} className="flex flex-wrap items-center justify-between gap-2">
              <span>
                <span className="font-medium text-[var(--theme-text-primary)]">{option.label}</span>
                {' — '}
                {unlocked ? 'Unlocked' : option.note}
              </span>
              {unlocked && previewable ? (
                <button
                  type="button"
                  className="action-quiet min-h-11 rounded-lg px-3 text-sm font-bold sm:min-h-9"
                  onClick={() => startPreview(previewable)}
                  aria-label={`Preview ${option.label}`}
                >
                  Preview
                </button>
              ) : null}
            </li>
          )]
        })}
      </ul>
      {preview ? (
        <div className="mt-4 space-y-3 border-t border-[var(--theme-border)] pt-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-sm font-bold">Preview: {previewLabel}</h3>
            <button
              type="button"
              className="action-quiet min-h-11 rounded-lg px-3 text-sm font-bold sm:min-h-9"
              onClick={() => startPreview(preview.id)}
            >
              Replay
            </button>
          </div>
          <div className="rounded-xl border border-[var(--theme-border)] p-3">
            <SelectionAnimationPreview
              key={`${preview.id}-${preview.nonce}`}
              animation={preview.id}
            />
          </div>
        </div>
      ) : null}
      {query.isError && <p role="alert">Couldn&apos;t load your animation preference. <button type="button" onClick={() => void query.refetch()}>Try again</button></p>}
      {save.isError && <p role="alert">Couldn&apos;t save your animation preference. Choose a value to try again.</p>}
    </section>
  )
}
