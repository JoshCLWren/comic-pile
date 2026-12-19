import Tooltip from '../components/Tooltip'
import type { DiceRenderGlobalConfig, DiceRenderSideConfig } from '../components/diceTypes'

/**
 * Shared tuning controls for the dice playground (#7364 file-size split).
 * The DOM contract (labels, testids, help tooltips) is unchanged; the main
 * playground page composes these controls around the stage and fixtures.
 */

export const FONT_FAMILIES = [
  'Arial',
  'Helvetica',
  'Verdana',
  'Trebuchet MS',
  'Tahoma',
  'Georgia',
  'Times New Roman',
  'Courier New',
  'Monaco',
]

interface ControlHelpMap extends Record<string, string> {}

const CONTROL_HELP: ControlHelpMap = {
  'UV Inset': 'Shrinks UVs inward to reduce tile bleeding at face edges.',
  'Font Scale': 'Scales numeral size within each atlas tile.',
  'Text Offset X': 'Moves numbers left/right inside each tile.',
  'Text Offset Y': 'Moves numbers up/down inside each tile.',
  'Triangle UV Radius': 'Controls triangle face text footprint for d4/d8/d20.',
  'D12 UV Radius': 'Controls pentagon face text footprint for d12.',
  'D10 UV Padding': 'Adds inner padding for d10 quad mapping before sampling text.',
  'D10 Auto Center': 'Re-centers mapped d10 face bounds to tile center before offsets.',
  'D10 Top X (1-5)': 'Extra horizontal offset for d10 top-number group (1-5).',
  'D10 Top Y (1-5)': 'Extra vertical offset for d10 top-number group (1-5).',
  'D10 Bottom X (6-10)': 'Extra horizontal offset for d10 bottom-number group (6-10).',
  'D10 Bottom Y (6-10)': 'Extra vertical offset for d10 bottom-number group (6-10).',
  'Border Width': 'Atlas tile border thickness.',
  'Text Color': 'Numeral color in the texture atlas.',
  'Border Color': 'Tile border color in the texture atlas.',
  'Background Color': 'Tile background color in the texture atlas.',
  'Font Weight': 'Canvas font weight used when drawing numbers.',
  'Font Family': 'Canvas font family used when drawing numbers.',
}

function ControlLabel({ label }: { label: string }) {
  const help = CONTROL_HELP[label]
  return (
    <div className="flex items-center justify-between text-xs font-bold uppercase tracking-widest text-[var(--theme-text-primary)]">
      <span>{label}</span>
      {help && (
        <Tooltip content={help}>
          <button
            type="button"
            aria-label={`${label} help`}
            className="inline-flex h-4 w-4 items-center justify-center rounded-full border border-[var(--theme-border)] text-[10px] text-[var(--theme-text-primary)] cursor-help"
          >
            ?
          </button>
        </Tooltip>
      )}
    </div>
  )
}

export function SliderControl({
  label,
  value,
  min,
  max,
  step,
  onChange,
  testId,
  onInteractionStart,
  onInteractionEnd,
}: {
  label: string
  value: number
  min: number
  max: number
  step: number
  onChange: (value: number) => void
  testId: string
  onInteractionStart: () => void
  onInteractionEnd: () => void
}) {
  return (
    <label className="grid gap-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]/70 p-3">
      <ControlLabel label={label} />
      <div className="text-right text-xs font-mono text-[var(--theme-text-muted)]">{Number(value).toFixed(3)}</div>
      <input
        data-testid={testId}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
        onPointerDown={onInteractionStart}
        onPointerUp={onInteractionEnd}
        onPointerCancel={onInteractionEnd}
        onFocus={onInteractionStart}
        onBlur={onInteractionEnd}
      />
    </label>
  )
}

export function ToggleControl({
  label,
  checked,
  onChange,
  testId,
  onInteractionStart,
  onInteractionEnd,
}: {
  label: string
  checked: boolean
  onChange: (value: boolean) => void
  testId: string
  onInteractionStart: () => void
  onInteractionEnd: () => void
}) {
  return (
    <label className="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]/70 p-3">
      <div className="flex items-center justify-between">
        <ControlLabel label={label} />
      </div>
      <input
        data-testid={testId}
        type="checkbox"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
        onPointerDown={onInteractionStart}
        onPointerUp={onInteractionEnd}
        onPointerCancel={onInteractionEnd}
        onFocus={onInteractionStart}
        onBlur={onInteractionEnd}
        className="mt-2"
      />
    </label>
  )
}

export function ColorControl({
  label,
  value,
  onChange,
  testId,
  onInteractionStart,
  onInteractionEnd,
}: {
  label: string
  value: string
  onChange: (value: string) => void
  testId: string
  onInteractionStart: () => void
  onInteractionEnd: () => void
}) {
  return (
    <label className="grid gap-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]/70 p-3">
      <ControlLabel label={label} />
      <div className="flex items-center gap-2">
        <input
          data-testid={testId}
          type="color"
          value={value}
          onChange={(event) => onChange(event.target.value)}
          onPointerDown={onInteractionStart}
          onPointerUp={onInteractionEnd}
          onPointerCancel={onInteractionEnd}
          onFocus={onInteractionStart}
          onBlur={onInteractionEnd}
          className="h-9 w-12 rounded border border-[var(--theme-border)] bg-transparent p-0"
        />
        <code className="text-xs text-[var(--theme-text-primary)]">{value}</code>
      </div>
    </label>
  )
}

export function SelectControl({
  label,
  value,
  onChange,
  options,
  testId,
  onInteractionStart,
  onInteractionEnd,
}: {
  label: string
  value: string
  onChange: (value: string) => void
  options: string[]
  testId: string
  onInteractionStart: () => void
  onInteractionEnd: () => void
}) {
  return (
    <label className="grid gap-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]/70 p-3">
      <ControlLabel label={label} />
      <select
        data-testid={testId}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onPointerDown={onInteractionStart}
        onPointerUp={onInteractionEnd}
        onPointerCancel={onInteractionEnd}
        onFocus={onInteractionStart}
        onBlur={onInteractionEnd}
        className="rounded border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-2 py-2 text-sm text-[var(--theme-text-primary)]"
      >
        {options.map((option) => (
          <option key={option} value={option}>
            {option}
          </option>
        ))}
      </select>
    </label>
  )
}
