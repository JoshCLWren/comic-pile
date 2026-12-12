/**
 * Editable custom palettes (#6642): four reader-chosen colors per resolved
 * mode (paper, ink, action and reading-order accent) expand into the existing
 * semantic roles, so a custom variant changes no die/cover pixels and adds no
 * new visual vocabulary.
 *
 * Raw hex parsing, derivation and contrast validation live here. The Settings
 * editor, the persisted preference and the pre-paint boot script all reason
 * about this same bounded model; `appearance-boot.js` mirrors the derivation
 * and `customPalette.test.ts` compares their output.
 */
import type { AppearancePalette, ResolvedAppearanceMode } from './appearance'

export const CUSTOM_PALETTE_ROLES = ['paper', 'ink', 'action', 'order'] as const
export type CustomPaletteRole = (typeof CUSTOM_PALETTE_ROLES)[number]
export type CustomPaletteColors = Record<CustomPaletteRole, string>
export type CustomPaletteVariants = Partial<Record<ResolvedAppearanceMode, CustomPaletteColors>>

export interface CustomPaletteRoleMeta {
  label: string
  description: string
}

export const CUSTOM_PALETTE_ROLE_META: Record<CustomPaletteRole, CustomPaletteRoleMeta> = {
  paper: {
    label: 'Paper / background',
    description: 'Page, navigation, panel and hover surfaces.',
  },
  ink: {
    label: 'Ink / text',
    description: 'Primary text; muted and dim text are derived from it.',
  },
  action: {
    label: 'Accent / action',
    description: 'Primary action, focus ring and comic emphasis.',
  },
  order: {
    label: 'Reading-order accent',
    description: 'Continuity, dependencies and reading-order emphasis.',
  },
}

const HEX_COLOR = /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i

/** Normalize a 3- or 6-digit hex color to lowercase `#rrggbb`, or null. */
export function parseHexColor(value: string): string | null {
  const trimmed = value.trim()
  if (!HEX_COLOR.test(trimmed)) return null
  const hex = trimmed.slice(1).toLowerCase()
  const expanded = hex.length === 3
    ? hex.split('').map((character) => character + character).join('')
    : hex
  return `#${expanded}`
}

export function isCustomPaletteColors(value: unknown): value is CustomPaletteColors {
  if (!(value instanceof Object) || Array.isArray(value)) return false
  // SAFETY: `value` is a non-array object; only the four known role keys are read,
  // and String() plus the hex pattern rejects every non-color representation.
  const candidate = value as Partial<Record<CustomPaletteRole, string>>
  return CUSTOM_PALETTE_ROLES.every((role) => parseHexColor(String(candidate[role] ?? '')) !== null)
}

/** Lowercase every role; callers validate first. */
export function normalizeCustomPaletteColors(colors: CustomPaletteColors): CustomPaletteColors {
  return {
    paper: parseHexColor(colors.paper) ?? colors.paper,
    ink: parseHexColor(colors.ink) ?? colors.ink,
    action: parseHexColor(colors.action) ?? colors.action,
    order: parseHexColor(colors.order) ?? colors.order,
  }
}

function channels(hex: string): [number, number, number] {
  const normalized = parseHexColor(hex) ?? '#000000'
  return [
    parseInt(normalized.slice(1, 3), 16),
    parseInt(normalized.slice(3, 5), 16),
    parseInt(normalized.slice(5, 7), 16),
  ]
}

/** Interpolate two hex colors in sRGB; `secondWeight` is clamped to 0..1. */
export function mixHexColors(first: string, second: string, secondWeight: number): string {
  const weight = Math.min(1, Math.max(0, secondWeight))
  const left = channels(first)
  const right = channels(second)
  const mixed = left.map((channel, index) => Math.round(channel * (1 - weight) + right[index] * weight))
  return `#${mixed.map((channel) => channel.toString(16).padStart(2, '0')).join('')}`
}

export function relativeLuminance(hex: string): number {
  const linear = channels(hex).map((channel) => {
    const value = channel / 255
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

export function contrastRatio(first: string, second: string): number {
  const [high, low] = [relativeLuminance(first), relativeLuminance(second)].sort((a, b) => b - a)
  return (high + 0.05) / (low + 0.05)
}

const ACTION_TEXT_CANDIDATES = ['#111111', '#ffffff'] as const

/** Pick the label color with the best worst-case contrast on action states. */
export function readableActionText(action: string, actionHover: string): string {
  let best: string = ACTION_TEXT_CANDIDATES[0]
  let bestScore = -1
  for (const candidate of ACTION_TEXT_CANDIDATES) {
    const score = Math.min(contrastRatio(candidate, action), contrastRatio(candidate, actionHover))
    if (score > bestScore) {
      best = candidate
      bestScore = score
    }
  }
  return best
}

/** Semantic roles a custom variant owns; status and die roles stay preset. */
export const CUSTOM_PALETTE_TOKEN_NAMES = [
  '--theme-bg-page',
  '--theme-bg-nav',
  '--theme-bg-panel',
  '--theme-bg-hover',
  '--theme-border',
  '--theme-text-primary',
  '--theme-text-muted',
  '--theme-text-dim',
  '--theme-comic-accent',
  '--theme-continuity-accent',
  '--theme-personal-accent',
  '--theme-primary-action',
  '--theme-primary-action-hover',
  '--theme-primary-action-text',
  '--theme-focus-ring',
] as const

export type CustomPaletteToken = (typeof CUSTOM_PALETTE_TOKEN_NAMES)[number]
export type CustomPaletteTokenMap = Record<CustomPaletteToken, string>

/**
 * Expand the four editable colors into semantic roles. Surfaces and secondary
 * text are mixes of paper and ink; the action label is chosen for contrast.
 * Status and die roles are deliberately absent so the selected preset keeps
 * them and cover/die pixels never change.
 */
export function deriveCustomPaletteTokens(colors: CustomPaletteColors): CustomPaletteTokenMap {
  const paper = parseHexColor(colors.paper) ?? '#000000'
  const ink = parseHexColor(colors.ink) ?? '#ffffff'
  const action = parseHexColor(colors.action) ?? '#ffffff'
  const order = parseHexColor(colors.order) ?? '#ffffff'
  const actionHover = mixHexColors(action, ink, 0.12)
  return {
    '--theme-bg-page': paper,
    '--theme-bg-nav': mixHexColors(paper, ink, 0.06),
    '--theme-bg-panel': mixHexColors(paper, ink, 0.1),
    '--theme-bg-hover': mixHexColors(paper, ink, 0.17),
    '--theme-border': mixHexColors(paper, ink, 0.3),
    '--theme-text-primary': ink,
    '--theme-text-muted': mixHexColors(ink, paper, 0.28),
    '--theme-text-dim': mixHexColors(ink, paper, 0.4),
    '--theme-comic-accent': action,
    '--theme-continuity-accent': order,
    '--theme-personal-accent': mixHexColors(order, action, 0.5),
    '--theme-primary-action': action,
    '--theme-primary-action-hover': actionHover,
    '--theme-primary-action-text': readableActionText(action, actionHover),
    '--theme-focus-ring': action,
  }
}

/**
 * The four editable base roles of each shipped preset, used to seed
 * "Customize from preset" and "Reset". `customPalette.test.ts` cross-checks
 * these against styles.css and appearance-palettes.css so a preset edit cannot
 * silently desynchronize the editor.
 */
export const PRESET_BASE_COLORS: Record<
  AppearancePalette,
  Record<ResolvedAppearanceMode, CustomPaletteColors>
> = {
  'night-shift': {
    dark: { paper: '#14171d', ink: '#eef1f4', action: '#9cdbe9', order: '#c1a7f5' },
    light: { paper: '#faf3e6', ink: '#2b282c', action: '#a3234e', order: '#6a4ca0' },
  },
  newsprint: {
    dark: { paper: '#1c1a17', ink: '#f3ede2', action: '#e8c987', order: '#c9b0f0' },
    light: { paper: '#eceee8', ink: '#1f2620', action: '#1a5c52', order: '#564a80' },
  },
}

export function presetBaseColors(
  palette: AppearancePalette,
  variant: ResolvedAppearanceMode,
): CustomPaletteColors {
  return PRESET_BASE_COLORS[palette][variant]
}

/**
 * Move `color` toward white or black until it reaches `required` contrast on
 * `background`. Used only for human-readable suggestions.
 */
export function suggestReadableColor(color: string, background: string, required: number): string {
  if (contrastRatio(color, background) >= required) return color
  for (const anchor of ['#ffffff', '#000000']) {
    for (let step = 1; step <= 10; step += 1) {
      const candidate = mixHexColors(color, anchor, step / 10)
      if (contrastRatio(candidate, background) >= required) return candidate
    }
  }
  return contrastRatio('#ffffff', background) >= contrastRatio('#000000', background)
    ? '#ffffff'
    : '#000000'
}

export interface CustomPaletteIssue {
  id: string
  /** Human pair or field name, e.g. "Ink / text on Paper / background". */
  pair: string
  ratio: number
  required: number
  suggestion: string
}

export interface CustomPaletteValidation {
  valid: boolean
  issues: CustomPaletteIssue[]
}

const TEXT_CONTRAST = 4.5
const FOCUS_CONTRAST = 3

/**
 * Validate every pair a custom variant can affect: text on the derived
 * surfaces, the auto-selected action label, focus against its surroundings,
 * the reading-order accent, and the variant's own light/dark polarity.
 * Invalid hex values are reported per role before any contrast math runs.
 */
export function validateCustomPalette(
  colors: CustomPaletteColors,
  variant: ResolvedAppearanceMode,
): CustomPaletteValidation {
  const issues: CustomPaletteIssue[] = []
  const parsed: Partial<Record<CustomPaletteRole, string>> = {}
  for (const role of CUSTOM_PALETTE_ROLES) {
    const color = parseHexColor(colors[role])
    if (color) {
      parsed[role] = color
    } else {
      issues.push({
        id: `invalid-${role}`,
        pair: CUSTOM_PALETTE_ROLE_META[role].label,
        ratio: 0,
        required: 0,
        suggestion: `Enter a hex color such as #182521 for ${CUSTOM_PALETTE_ROLE_META[role].label.toLowerCase()}.`,
      })
    }
  }
  const paper = parsed.paper
  const ink = parsed.ink
  const action = parsed.action
  const order = parsed.order
  if (!paper || !ink || !action || !order) {
    return { valid: false, issues }
  }

  const tokens = deriveCustomPaletteTokens({ paper, ink, action, order })
  const panel = tokens['--theme-bg-panel']
  const actionHover = tokens['--theme-primary-action-hover']
  const actionText = tokens['--theme-primary-action-text']

  const addPairIssue = (
    id: string,
    pair: string,
    foreground: string,
    background: string,
    required: number,
    suggestion: string,
  ) => {
    const ratio = contrastRatio(foreground, background)
    if (ratio >= required) return
    issues.push({ id, pair, ratio, required, suggestion })
  }

  const paperIsLighter = relativeLuminance(paper) > relativeLuminance(ink)
  if (paperIsLighter !== (variant === 'light')) {
    issues.push({
      id: 'variant-polarity',
      pair: `${variant === 'dark' ? 'Dark' : 'Light'} variant polarity`,
      ratio: contrastRatio(ink, paper),
      required: TEXT_CONTRAST,
      suggestion: variant === 'dark'
        ? 'The Dark variant needs a dark paper and light ink; darken the paper or lighten the ink.'
        : 'The Light variant needs a light paper and dark ink; lighten the paper or darken the ink.',
    })
  }

  addPairIssue(
    'ink-paper',
    'Ink / text on Paper / background',
    ink,
    paper,
    TEXT_CONTRAST,
    `Try ink ${suggestReadableColor(ink, paper, TEXT_CONTRAST)} or a different paper color.`,
  )
  addPairIssue(
    'ink-panel',
    'Ink / text on Panel surface',
    ink,
    panel,
    TEXT_CONTRAST,
    `Try ink ${suggestReadableColor(ink, panel, TEXT_CONTRAST)} or a lighter/darker paper.`,
  )
  addPairIssue(
    'muted-paper',
    'Muted text on Paper / background',
    tokens['--theme-text-muted'],
    paper,
    TEXT_CONTRAST,
    'Muted text is derived from ink; increase the ink/paper contrast.',
  )
  addPairIssue(
    'action-text',
    'Action label on Accent / action',
    actionText,
    action,
    TEXT_CONTRAST,
    'Choose a lighter or darker accent so its automatic label can stay readable.',
  )
  addPairIssue(
    'action-text-hover',
    'Action label on Accent hover',
    actionText,
    actionHover,
    TEXT_CONTRAST,
    'Choose a lighter or darker accent so its hover label can stay readable.',
  )
  addPairIssue(
    'focus-paper',
    'Focus ring on Paper / background',
    action,
    paper,
    FOCUS_CONTRAST,
    `Try accent ${suggestReadableColor(action, paper, FOCUS_CONTRAST)}.`,
  )
  addPairIssue(
    'focus-panel',
    'Focus ring on Panel surface',
    action,
    panel,
    FOCUS_CONTRAST,
    `Try accent ${suggestReadableColor(action, panel, FOCUS_CONTRAST)}.`,
  )
  addPairIssue(
    'order-paper',
    'Reading-order accent on Paper / background',
    order,
    paper,
    TEXT_CONTRAST,
    `Try reading-order accent ${suggestReadableColor(order, paper, TEXT_CONTRAST)}.`,
  )
  addPairIssue(
    'order-panel',
    'Reading-order accent on Panel surface',
    order,
    panel,
    TEXT_CONTRAST,
    `Try reading-order accent ${suggestReadableColor(order, panel, TEXT_CONTRAST)}.`,
  )

  return { valid: issues.length === 0, issues }
}
