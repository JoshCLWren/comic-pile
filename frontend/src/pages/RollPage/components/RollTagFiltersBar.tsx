import { useMemo, useState } from 'react'
import Modal from '../../../components/Modal'
import { useRollTagFilters, useUpdateRollTagFilters } from '../../../hooks/useRollTagFilters'
import { useTags } from '../../../hooks/useTags'
import { TAG_COLOR_HEX, type Tag } from '../../../services/api-tags'
import { getApiErrorDetail } from '../../../utils/apiError'
import type { RollTagIncludeMode } from '../../../types/rollBootstrap'

interface Draft {
  include: number[]
  exclude: number[]
  mode: RollTagIncludeMode
}

function toggleId(ids: number[], id: number): number[] {
  return ids.includes(id) ? ids.filter((value) => value !== id) : [...ids, id]
}

function FilterChip({
  tag,
  label,
  onRemove,
  disabled,
}: {
  tag: Tag
  label: string
  onRemove: () => void
  disabled: boolean
}) {
  return (
    <span
      className="inline-flex items-center gap-1 rounded-full border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2 py-1 text-[10px] font-bold uppercase tracking-wide text-[var(--theme-text-primary)]"
      data-testid={`roll-tag-filter-chip-${label.toLowerCase()}-${tag.id}`}
    >
      <span
        aria-hidden="true"
        className="h-2 w-2 rounded-full"
        style={{ backgroundColor: tag.color || TAG_COLOR_HEX.red }}
      />
      <span className="text-[var(--theme-text-dim)]">{label}</span>
      <span>{tag.name}</span>
      <button
        type="button"
        onClick={onRemove}
        disabled={disabled}
        aria-label={`Remove ${label} tag ${tag.name}`}
        className="ml-0.5 rounded-full text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] disabled:opacity-50"
      >
        ×
      </button>
    </span>
  )
}

/**
 * The reader-owned persistent Roll tag constraint (#5962).
 *
 * Active include/exclude chips stay visible above the pool, and the editor
 * supports ANY/ALL inclusion plus an explicit clear. The constraint narrows
 * the canonical Reading List pool only; it never blocks a manual read or an
 * already-pending offer.
 */
export function RollTagFiltersBar() {
  const filters = useRollTagFilters()
  const update = useUpdateRollTagFilters()
  const [isOpen, setIsOpen] = useState(false)
  const [draft, setDraft] = useState<Draft>({ include: [], exclude: [], mode: 'any' })
  const [error, setError] = useState('')
  // The catalog is only needed once the editor opens; active chips always
  // come from the persisted filter response.
  const tags = useTags(undefined, isOpen)

  const active = filters.data?.active === true
  const includeTags = filters.data?.include_tags ?? []
  const excludeTags = filters.data?.exclude_tags ?? []
  const mode = filters.data?.include_mode ?? 'any'
  const availableTags = useMemo(
    () => [...(tags.data?.tags ?? [])].sort((left, right) => left.name.localeCompare(right.name)),
    [tags.data?.tags],
  )

  const openEditor = () => {
    setDraft({
      include: includeTags.map((tag) => tag.id),
      exclude: excludeTags.map((tag) => tag.id),
      mode,
    })
    setError('')
    setIsOpen(true)
  }

  const save = async (payload: Draft) => {
    setError('')
    try {
      await update.mutateAsync({
        include_mode: payload.mode,
        include_tag_ids: payload.include,
        exclude_tag_ids: payload.exclude,
      })
      setIsOpen(false)
    } catch (caught) {
      setError(getApiErrorDetail(caught))
    }
  }

  const clear = () => {
    void save({ include: [], exclude: [], mode: 'any' })
  }

  const removeTag = (tag: Tag, side: 'include' | 'exclude') => {
    void save({
      include:
        side === 'include'
          ? includeTags.filter((item) => item.id !== tag.id).map((item) => item.id)
          : includeTags.map((item) => item.id),
      exclude:
        side === 'exclude'
          ? excludeTags.filter((item) => item.id !== tag.id).map((item) => item.id)
          : excludeTags.map((item) => item.id),
      mode,
    })
  }

  const toggle = (tag: Tag, side: 'include' | 'exclude') => {
    setDraft((current) => {
      if (side === 'include') {
        return {
          include: toggleId(current.include, tag.id),
          exclude: current.exclude.filter((id) => id !== tag.id),
          mode: current.mode,
        }
      }
      return {
        include: current.include.filter((id) => id !== tag.id),
        exclude: toggleId(current.exclude, tag.id),
        mode: current.mode,
      }
    })
  }

  return (
    <div className="mb-3 flex flex-wrap items-center gap-2" data-testid="roll-tag-filters">
      {active ? (
        <>
          {includeTags.length > 0 ? (
            <span className="text-[10px] font-black uppercase tracking-widest text-[var(--theme-text-muted)]">
              Include {mode === 'all' ? 'all' : 'any'}
            </span>
          ) : null}
          {includeTags.map((tag) => (
            <FilterChip
              key={`include-${tag.id}`}
              tag={tag}
              label="Include"
              disabled={update.isPending}
              onRemove={() => removeTag(tag, 'include')}
            />
          ))}
          {excludeTags.map((tag) => (
            <FilterChip
              key={`exclude-${tag.id}`}
              tag={tag}
              label="Exclude"
              disabled={update.isPending}
              onRemove={() => removeTag(tag, 'exclude')}
            />
          ))}
          <button
            type="button"
            onClick={openEditor}
            className="action-quiet min-h-9 rounded-lg px-3 text-[10px] font-black uppercase tracking-widest"
          >
            Edit filters
          </button>
          <button
            type="button"
            onClick={clear}
            disabled={update.isPending}
            data-testid="roll-tag-filters-clear"
            className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-[10px] font-black uppercase tracking-widest text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] disabled:opacity-50"
          >
            Clear filters
          </button>
        </>
      ) : (
        <button
          type="button"
          onClick={openEditor}
          className="action-quiet min-h-9 rounded-lg px-3 text-[10px] font-black uppercase tracking-widest"
        >
          Filter by tag
        </button>
      )}
      {filters.isError ? (
        <span className="text-[10px] font-bold text-[var(--theme-error)]" role="alert">
          Roll filters unavailable
        </span>
      ) : null}
      {error ? (
        <span className="text-[10px] font-bold text-[var(--theme-error)]" role="alert">
          {error}
        </span>
      ) : null}

      <Modal isOpen={isOpen} title="Roll tag filters" onClose={() => setIsOpen(false)}>
        <div className="space-y-4" data-testid="roll-tag-filters-editor">
          <p className="text-xs text-[var(--theme-text-dim)]">
            Narrow the automatic Roll pool to issues carrying these tags. Exclusion always wins,
            and manual reads stay unrestricted.
          </p>

          {draft.include.length > 0 ? (
            <fieldset className="space-y-2">
              <legend className="text-[10px] font-black uppercase tracking-widest text-[var(--theme-text-muted)]">
                Include matches
              </legend>
              <div className="flex gap-3">
                {(['any', 'all'] as const).map((option) => (
                  <label
                    key={option}
                    className="inline-flex min-h-9 items-center gap-2 rounded-lg border border-[var(--theme-border)] px-3 text-xs text-[var(--theme-text-primary)]"
                  >
                    <input
                      type="radio"
                      name="roll-tag-include-mode"
                      value={option}
                      checked={draft.mode === option}
                      onChange={() =>
                        setDraft((current) => ({ ...current, mode: option }))
                      }
                    />
                    {option === 'any' ? 'Any tag' : 'All tags'}
                  </label>
                ))}
              </div>
            </fieldset>
          ) : null}

          {tags.isPending ? (
            <p className="text-xs text-[var(--theme-text-dim)]">Loading tags…</p>
          ) : availableTags.length === 0 ? (
            <p className="text-xs text-[var(--theme-text-dim)]">
              No tags are available yet. Add tags to a series or issue, then return here.
            </p>
          ) : (
            <ul className="max-h-72 space-y-2 overflow-y-auto pr-1">
              {availableTags.map((tag) => {
                const included = draft.include.includes(tag.id)
                const excluded = draft.exclude.includes(tag.id)
                return (
                  <li
                    key={tag.id}
                    className="flex items-center justify-between gap-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2"
                  >
                    <span className="flex min-w-0 items-center gap-2 text-xs text-[var(--theme-text-primary)]">
                      <span
                        aria-hidden="true"
                        className="h-2.5 w-2.5 shrink-0 rounded-full"
                        style={{ backgroundColor: tag.color || TAG_COLOR_HEX.red }}
                      />
                      <span className="truncate">{tag.name}</span>
                    </span>
                    <span className="flex shrink-0 gap-1">
                      <button
                        type="button"
                        aria-pressed={included}
                        onClick={() => toggle(tag, 'include')}
                        className={`min-h-9 rounded-lg px-2 text-[10px] font-black uppercase tracking-widest ${
                          included
                            ? 'bg-[var(--theme-comic-accent)] text-[var(--theme-primary-action-text)]'
                            : 'border border-[var(--theme-border)] text-[var(--theme-text-muted)]'
                        }`}
                      >
                        Include
                      </button>
                      <button
                        type="button"
                        aria-pressed={excluded}
                        onClick={() => toggle(tag, 'exclude')}
                        className={`min-h-9 rounded-lg px-2 text-[10px] font-black uppercase tracking-widest ${
                          excluded
                            ? 'bg-[var(--theme-error)] text-[var(--theme-primary-action-text)]'
                            : 'border border-[var(--theme-border)] text-[var(--theme-text-muted)]'
                        }`}
                      >
                        Exclude
                      </button>
                    </span>
                  </li>
                )
              })}
            </ul>
          )}

          {error ? (
            <p className="text-xs font-bold text-[var(--theme-error)]" role="alert">
              {error}
            </p>
          ) : null}

          <div className="flex gap-2">
            <button
              type="button"
              onClick={() => void save(draft)}
              disabled={update.isPending}
              className="min-h-11 flex-1 rounded-xl bg-[var(--theme-comic-accent)] px-4 text-xs font-black uppercase tracking-widest text-[var(--theme-primary-action-text)] disabled:opacity-50"
            >
              {update.isPending ? 'Saving…' : 'Apply filters'}
            </button>
            <button
              type="button"
              onClick={() => {
                setDraft({ include: [], exclude: [], mode: 'any' })
                setError('')
              }}
              disabled={update.isPending}
              className="action-quiet min-h-11 rounded-xl px-4 text-xs font-black uppercase tracking-widest"
            >
              Reset
            </button>
          </div>
        </div>
      </Modal>
    </div>
  )
}
