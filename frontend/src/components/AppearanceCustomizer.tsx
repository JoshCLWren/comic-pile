import { useId, useMemo, useRef, useState, type CSSProperties } from 'react'
import {
  CUSTOM_PALETTE_ROLES,
  CUSTOM_PALETTE_ROLE_META,
  deriveCustomPaletteTokens,
  normalizeCustomPaletteColors,
  parseHexColor,
  presetBaseColors,
  validateCustomPalette,
  type CustomPaletteColors,
  type CustomPaletteVariants,
} from '../customPalette'
import type { AppearancePalette, ResolvedAppearanceMode } from '../appearance'
import { cast } from '../utils/cast'
import AppearanceChoices from './AppearanceChoices'

const VARIANT_OPTIONS = [
  { value: 'dark', label: 'Dark preview' },
  { value: 'light', label: 'Light preview' },
] as const

/** Fixed sample art: identical in every preview so only the palette changes. */
export const PREVIEW_COVER_DATA_URI =
  'data:image/svg+xml;charset=utf-8,' +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="240" viewBox="0 0 160 240">' +
      '<rect width="160" height="240" fill="#3a6ea5"/>' +
      '<rect x="10" y="10" width="140" height="220" fill="none" stroke="#f2e8d5" stroke-width="3"/>' +
      '<circle cx="80" cy="88" r="34" fill="#f2e8d5"/>' +
      '<path d="M80 62 L92 84 L116 88 L98 104 L103 128 L80 116 L57 128 L62 104 L44 88 L68 84 Z" fill="#3a6ea5"/>' +
      '<text x="80" y="166" text-anchor="middle" font-family="sans-serif" font-size="15" font-weight="700" fill="#f2e8d5">STAGE COMIC</text>' +
      '<text x="80" y="186" text-anchor="middle" font-family="sans-serif" font-size="10" fill="#f2e8d5">ISSUE 1</text>' +
      '</svg>',
  )

function previewStyle(colors: CustomPaletteColors): CSSProperties {
  return cast<CSSProperties>(deriveCustomPaletteTokens(colors))
}

function PaletteSample({ label, colors }: { label: string; colors: CustomPaletteColors }) {
  return (
    <figure className="min-w-0">
      <div
        style={previewStyle(colors)}
        className="rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-page)] p-3 text-[var(--theme-text-primary)]"
      >
        <div className="flex min-w-0 gap-3">
          <img
            src={PREVIEW_COVER_DATA_URI}
            alt=""
            width={64}
            height={96}
            data-testid="palette-preview-cover"
            className="h-24 w-16 shrink-0 rounded-md object-cover"
          />
          <div className="min-w-0 space-y-1">
            <p className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">Stage Comic 1</p>
            <p className="text-xs text-[var(--theme-text-muted)]">Issue 1 · Unread</p>
            <p className="text-xs text-[var(--theme-text-dim)]">2 issues remaining</p>
            <p className="text-xs font-medium text-[var(--theme-continuity-accent)]">Reading order · 3</p>
          </div>
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <span className="inline-flex min-h-9 items-center rounded-lg bg-[var(--theme-primary-action)] px-3 text-sm font-medium text-[var(--theme-primary-action-text)]">
            Rate issue
          </span>
          <span className="inline-flex min-h-9 items-center rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm font-medium text-[var(--theme-text-primary)]">
            Skip
          </span>
        </div>
        <p className="mt-2 rounded-lg bg-[var(--theme-bg-panel)] p-2 text-xs text-[var(--theme-text-muted)]">
          Panel surface with <span className="text-[var(--theme-comic-accent)]">comic</span> and{' '}
          <span className="text-[var(--theme-personal-accent)]">personal</span> accents.
        </p>
      </div>
      <figcaption className="mt-1 text-xs font-medium text-[var(--theme-text-muted)]">{label}</figcaption>
    </figure>
  )
}

export interface AppearanceCustomizerProps {
  initialVariant: ResolvedAppearanceMode
  palette: AppearancePalette
  paletteLabel: string
  custom: CustomPaletteVariants | undefined
  onSave: (variant: ResolvedAppearanceMode, colors: CustomPaletteColors) => boolean
  onClose: () => void
}

/**
 * Per-mode custom palette editor (#6642). The draft is local and only the
 * scoped preview samples render it, so nothing touches the document until a
 * validated Save; Cancel discards the draft and Reset fills the draft from the
 * selected preset. The preview variant is independent of the application mode.
 */
export default function AppearanceCustomizer({
  initialVariant,
  palette,
  paletteLabel,
  custom,
  onSave,
  onClose,
}: AppearanceCustomizerProps) {
  const id = useId()
  const [variant, setVariant] = useState<ResolvedAppearanceMode>(initialVariant)
  const [draft, setDraft] = useState<CustomPaletteColors>(
    () => custom?.[initialVariant] ?? presetBaseColors(palette, initialVariant),
  )
  const [message, setMessage] = useState<string | null>(null)
  const variantRefs = useRef<Array<HTMLButtonElement | null>>([])

  const validation = useMemo(() => validateCustomPalette(draft, variant), [draft, variant])
  const savedColors = custom?.[variant] ?? presetBaseColors(palette, variant)
  const previewColors = useMemo(() => {
    const base = presetBaseColors(palette, variant)
    return {
      paper: parseHexColor(draft.paper) ?? base.paper,
      ink: parseHexColor(draft.ink) ?? base.ink,
      action: parseHexColor(draft.action) ?? base.action,
      order: parseHexColor(draft.order) ?? base.order,
    }
  }, [draft, palette, variant])

  const chooseVariant = (next: ResolvedAppearanceMode) => {
    setVariant(next)
    setDraft(custom?.[next] ?? presetBaseColors(palette, next))
    setMessage(null)
  }

  const updateRole = (role: keyof CustomPaletteColors, value: string) => {
    setDraft((current) => ({ ...current, [role]: value }))
    setMessage(null)
  }

  const resetDraft = () => {
    setDraft(presetBaseColors(palette, variant))
    setMessage(`Filled the ${variant} variant from the ${paletteLabel} preset. Save to keep it.`)
  }

  const saveDraft = () => {
    if (!validation.valid) return
    const normalized = normalizeCustomPaletteColors(draft)
    const persisted = onSave(variant, normalized)
    setDraft(normalized)
    setMessage(
      persisted
        ? `Saved the ${variant} custom palette to this browser.`
        : `The ${variant} custom palette applies for this visit but could not be saved to this browser.`,
    )
  }

  return (
    <div className="mt-4 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3 md:p-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 id={`${id}-heading`} className="text-sm font-bold text-[var(--theme-text-primary)]">
            Customize from preset
          </h3>
          <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
            {`Start from ${paletteLabel}. Each variant is stored separately for this browser.`}
          </p>
        </div>
        <button
          type="button"
          onClick={onClose}
          className="min-h-11 shrink-0 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-3 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          Close
        </button>
      </div>

      <p id={`${id}-variant`} className="mt-4 text-sm font-medium text-[var(--theme-text-primary)]">
        Preview variant
      </p>
      <AppearanceChoices
        labelId={`${id}-variant`}
        options={VARIANT_OPTIONS}
        selected={variant}
        optionRefs={variantRefs}
        onSelect={chooseVariant}
      />
      <p className="mt-2 text-xs text-[var(--theme-text-muted)]">
        Switching the preview variant does not change the application mode.
      </p>

      <div className="mt-4 grid grid-cols-1 gap-3 sm:grid-cols-2">
        {CUSTOM_PALETTE_ROLES.map((role) => {
          const meta = CUSTOM_PALETTE_ROLE_META[role]
          const inputId = `${id}-${role}`
          const parsed = parseHexColor(draft[role])
          const invalidIssue = validation.issues.find((issue) => issue.id === `invalid-${role}`)
          return (
            <div key={role} className="min-w-0">
              <label htmlFor={inputId} className="text-sm font-medium text-[var(--theme-text-primary)]">
                {meta.label}
              </label>
              <p id={`${inputId}-description`} className="text-xs text-[var(--theme-text-muted)]">
                {meta.description}
              </p>
              <div className="mt-1 flex min-w-0 items-center gap-2">
                <span
                  aria-hidden="true"
                  className="h-9 w-9 shrink-0 rounded-lg border border-[var(--theme-border)]"
                  style={{ backgroundColor: parsed ?? 'transparent' }}
                />
                <input
                  id={inputId}
                  type="text"
                  inputMode="text"
                  autoComplete="off"
                  spellCheck={false}
                  value={draft[role]}
                  onChange={(event) => updateRole(role, event.target.value)}
                  aria-invalid={parsed === null}
                  aria-describedby={
                    invalidIssue
                      ? `${inputId}-description ${inputId}-status`
                      : `${inputId}-description`
                  }
                  className="min-h-11 w-full min-w-0 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-3 font-mono text-sm text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                />
              </div>
              <p id={`${inputId}-status`} className="mt-1 text-xs text-[var(--theme-text-muted)]">
                {parsed ? `Color ${parsed}` : 'Needs a hex color, for example #182521.'}
              </p>
            </div>
          )
        })}
      </div>

      <div className="mt-4 grid grid-cols-1 gap-3 md:grid-cols-2">
        <PaletteSample label="Preview (unsaved)" colors={previewColors} />
        <PaletteSample label="Saved on this browser" colors={savedColors} />
      </div>

      <div aria-live="polite" className="mt-3 text-xs">
        {validation.valid ? (
          <p className="text-[var(--theme-success)]">
            All checked pairs are readable: text on background, action label, focus ring and reading-order accent.
          </p>
        ) : (
          <ul className="space-y-1">
            {validation.issues.map((issue) => (
              <li key={issue.id} className="text-[var(--theme-error)]">
                <span className="font-semibold">{issue.pair}</span>
                {issue.required > 0
                  ? ` is ${issue.ratio.toFixed(2)}:1 and needs ${issue.required}:1. `
                  : ' is not a valid color. '}
                {issue.suggestion}
              </li>
            ))}
          </ul>
        )}
        {message ? <p className="mt-1 text-[var(--theme-text-muted)]">{message}</p> : null}
      </div>

      <div className="mt-3 flex flex-wrap gap-2">
        <button
          type="button"
          onClick={saveDraft}
          disabled={!validation.valid}
          className="min-h-11 rounded-xl bg-[var(--theme-primary-action)] px-4 text-sm font-medium text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:cursor-not-allowed disabled:opacity-50"
        >
          Save palette
        </button>
        <button
          type="button"
          onClick={resetDraft}
          className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          Reset to preset
        </button>
        <button
          type="button"
          onClick={onClose}
          className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          Cancel
        </button>
      </div>
    </div>
  )
}
