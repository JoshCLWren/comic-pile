# Comic Pile frontend visual grammar

This document is the canonical visual contract for Comic Pile frontend work. It describes the product's visual language and the constraints that keep new work from inventing a fresh dialect on every page.

It is a decision guide, not a mandate to rewrite every historical class. Existing variation should be migrated only through focused issues backed by rendered or static audit evidence.

## Product character

Comic Pile is a dense personal reading cockpit, not a generic SaaS dashboard. The interface should feel dark, tactile, comic-adjacent, and information-rich without becoming visually noisy. Visual identity comes from one semantic token vocabulary shared by the built-in presets, while layout and interaction behavior remain consistent across every surface.

**The application uses one semantic token vocabulary (#5980), rendered in an explicit Light or Dark mode (#6639) with an independent built-in preset (#6647) and optional per-mode custom colors (#6642).** Classic, Ink Gold, and Command Center palettes remain retired, and there is no compatibility palette, feature flag, or `data-theme` attribute. Settings > Appearance offers **System, Light, or Dark** (System follows OS changes; explicit Light/Dark stay stable) and a separately labeled **Palette** choice with the default **Monokai Pro** preset and the alternate **Newsprint** preset; changing one never changes the other. The default preset keeps its stable internal ID `night-shift`, its existing Dark colors and a paper-and-ink Light foundation. The choice is a versioned per-browser preference (`comic-pile-appearance:v1` with `mode`, `palette` and optional per-mode `custom` fields) applied before first paint by the synchronous same-origin `frontend/public/appearance-boot.js` script, which keeps the boot CSP-compatible with the deployed `script-src 'self'`; it is never sent to or synced from the server. A mode-only or corrupt-palette record keeps its mode and resolves the default preset. Resolved mode is exposed as `data-appearance-mode` with the matching `color-scheme`, the selected preset as `data-appearance-palette`, and an active custom variant as `data-appearance-custom`.

**Custom palette editor (#6642).** "Customize from preset" opens an editor inside the Appearance section that starts from the selected preset for the current resolved mode. It exposes four clearly labeled editable roles per variant: **Paper / background**, **Ink / text**, **Accent / action** and **Reading-order accent**. A **Preview variant** choice switches the Dark or Light sample without changing the application mode, and the editor renders two samples with the same fixed cover art and sample actions: the unsaved draft and the last saved variant. Only a validated **Save palette** writes the local record; **Cancel** (or leaving the page) discards the draft, and **Reset to preset** fills the draft from the preset (saving preset values removes that variant's override). Hex parsing, derivation and contrast validation live in `frontend/src/customPalette.ts`: surfaces and secondary text are mixed from paper and ink, the action label is chosen for contrast, and validation names the failing pair (text/background, action label, focus ring, reading-order accent, variant polarity), states the measured and required ratio, suggests a readable replacement, and keeps Save disabled until every pair passes. Custom colors override only the surface/text/action/focus roles for the matching resolved mode; status and die roles stay with the preset, so covers and dice never change. Invalid or malformed stored variants are dropped one at a time and the preset applies.

The approved [Night Shift prototype](../docs/design/comicpile-night-shift.html) defines the default preset's Dark identity. Preview controls and sample comic data in that prototype are design tools, not product features.

## Canonical semantic color and surface roles

`frontend/src/styles.css` owns the canonical default-preset roles in a single `:root` token set. The built-in alternate presets in `frontend/src/appearance-palettes.css` override the same roles per `data-appearance-palette`; no surface introduces a third vocabulary:

| Role | Token | Purpose |
| --- | --- | --- |
| Page | `--theme-bg-page` | Primary application canvas |
| Navigation | `--theme-bg-nav` | Shared desktop sidebar and mobile navigation surfaces |
| Panel | `--theme-bg-panel` | Cards, grouped controls, inset surfaces |
| Hover surface | `--theme-bg-hover` | Interactive hover fill for secondary buttons, list rows, and compact controls |
| Border | `--theme-border` | Ordinary panel/control separation |
| Primary text | `--theme-text-primary` | Main readable text |
| Muted text | `--theme-text-muted` | Secondary labels and context |
| Dim text | `--theme-text-dim` | Tertiary/de-emphasized metadata |
| Comic accent | `--theme-comic-accent` | Comic identity and comic-specific emphasis |
| Continuity accent | `--theme-continuity-accent` | Reading-order, crossover, dependency, continuity information |
| Personal accent | `--theme-personal-accent` | User history, ratings, and personal context |
| Primary action | `--theme-primary-action` | Main affirmative action |
| Primary action hover | `--theme-primary-action-hover` | Interactive state for the main action |
| Primary action text | `--theme-primary-action-text` | High-contrast foreground on primary action backgrounds, including hover |
| Danger | `--theme-danger` | Destructive or cancel semantics |
| Danger hover | `--theme-danger-hover` | Interactive destructive state |
| Warning | `--theme-warning` | Caution and graded-scale middle semantics |
| Success | `--theme-success` | Positive end of the graded scale: a resolved or still-rollable outcome |
| Error | `--theme-error` | Failed-operation feedback that is not a destructive action |
| Focus ring | `--theme-focus-ring` | Keyboard/focus visibility |
| Dice highlight | `--die-light` | Lit faces and primary-action glow on the die |
| Dice shadow | `--die-dark` | Shaded faces of the die |
| Dice edge | `--die-edge` | Charcoal die rim material sampled from the texture margin |

The original owner-approved prototype in `docs/design/comicpile-night-shift.html` remains the historical evidence for the Night Shift identity and is intentionally unchanged. Issue #6042 is the latest owner-approved foundation override: it darkens only the page, navigation, panel, hover, border and die-edge roles below. Accents, text, action foreground and derived status meanings keep their approved values. The table below is the default preset's **Dark** resolved set (the `:root` block); Light mode redefines the same roles under `:root[data-appearance-mode='light']`, and an alternate built-in preset overrides both under `:root[data-appearance-palette='…']` in `appearance-palettes.css`.

| Role | Value |
| --- | --- |
| Page background | `#14171D` |
| Navigation / sidebar surface | `#1B1F27` |
| Panel / surface | `#222832` |
| Hover surface | `#2B3340` |
| Border | `#363E4C` |
| Primary text | `#EEF1F4` |
| Muted text | `#B2BDCB` |
| Primary action / comic emphasis | `#9CDBE9` |
| Reading List / continuity emphasis | `#C1A7F5` |
| Primary action foreground | `#111111` |
| Dice highlight / shadow | `#C2E9F1` / `#658E97` |
| Dice edge | `#161C24` |

Hover, dim, focus, personal, warning, error, danger and success roles are derived from this palette. Text roles must retain WCAG AA contrast (4.5:1 for normal text) on page, navigation and panel surfaces, and status must never be carried by color alone.

Light resolved values (paper-and-ink foundation from #6637/#6647, building on #6639; the remaining roles are derived and verified in the palette and contrast tests): page `#FAF3E6`, navigation `#F0E7D6`, panel `#FFFBF3`, hover `#EADFCB`, border `#C8B99E`, primary text `#2B282C`, muted `#5C574E`, dim `#655F54`, comic accent `#0A6B77`, primary action `#A3234E`, action hover `#861B3F`, action text `#FFFFFF`, continuity `#6A4CA0`, personal `#B02A52`, danger `#A3232E`, danger hover `#871C25`, focus `#A3234E`, warning `#7A4D00`, success `#2E6B1F`, error `#A3232E`. The die roles are intentionally not redefined in Light mode or by any built-in preset, so cover and die pixels are identical across modes and presets; a mode or preset change never refetches art or mutates Roll state.

Mode resolution is deliberately small: a valid versioned record wins; an identified pre-#5980 legacy dark palette (`classic`, `ink-gold`, or `command-center` under the retired key) keeps that browser on explicit Dark; a corrupt versioned record is treated as absent and still falls through to that legacy check; and fresh browsers, browsers left unmarked by the fixed-Night-Shift era (indistinguishable from fresh, so they share this documented fallback), corrupt records with no legacy value, and unavailable storage resolve as **System**. Loads never write storage; only an explicit Settings choice persists, and if saving fails the choice still applies for that visit. Preset resolution is equally small: a valid stored preset ID wins, and a missing, unknown or corrupt palette keeps the stored mode and resolves the default `night-shift` preset. Custom variants are additive: a variant is kept only when all four roles are valid hex colors, malformed variants are dropped individually, and the custom editor's draft never touches storage until Save.

The older `--bg-*`, `--text-*`, `--accent-*`, and `--glass-*` variables are compatibility aliases that resolve to the same Night Shift roles. The `--glass-*` variables are deprecated and new work should prefer the `--theme-*` semantic vocabulary. The short `--theme-text` alias resolves to `--theme-text-primary`. New surface styling should use semantic classes like `.surface-panel`, `.surface-glass`, and `.surface-modal` instead of effect-based approaches.

The state roles form a graded scale. `--theme-danger` carries destructive or cancel semantics, `--theme-warning` carries caution and the middle of the scale, and `--theme-success` carries the positive end: an outcome that resolved cleanly or may keep progressing. `--theme-error` reports a failed operation that is not itself a destructive action, so a failed load does not have to borrow cancel styling. Use the role for the product meaning, and pair it with text so color is never the only carrier of status.

`frontend/src/index.css` imports Tailwind, `styles.css` and the built-in preset overrides in `appearance-palettes.css`; it must not define another palette. A new semantic role belongs in the single `:root` token set in `styles.css`, documented in this file, and covered by the semantic contract tests.

### Raw colors

Raw Tailwind palette utilities, hex values, RGB/RGBA values, or one-off opacity colors are acceptable only when they express a genuinely local visual effect that has no reusable semantic meaning, for example a WebGL effect or a deliberately translucent overlay. Product meaning such as comic, continuity, personal context, danger, focus, page, panel, border, or text hierarchy must use the semantic roles above.

A repeated raw color is evidence that a semantic role may be missing. Retired Tailwind palette utilities (including `stone-*`, `amber-*`, status-color families, and translucent `white/*`) must not remain in runtime source; use the semantic roles above so every surface follows Night Shift.

## Spacing and density

Use Tailwind's standard spacing scale. Prefer the small set already dominant in Comic Pile instead of arbitrary bracketed spacing:

- `1` / `1.5` / `2` for tight icon, inline, and metadata relationships;
- `3` / `4` for ordinary control and card padding/gaps;
- `6` for separation between major regions on larger viewports;
- `8` or larger only for deliberate page-section separation.

Responsive pairs such as `p-3 md:p-4`, `gap-4 md:gap-6`, and `px-4 md:px-6` are established patterns. Prefer them when they fit the semantic relationship.

Do not introduce arbitrary values merely to make one screenshot line up. Bracketed values are appropriate for real constraints that the scale cannot express, such as safe-area calculations, viewport containment, or aspect-ratio-driven sizing.

Spacing communicates grouping. Elements that belong together should be closer to each other than to neighboring groups. Avoid large empty tracks manufactured by grid coordinates or `min-height` values.

## Typography

Comic Pile uses Outfit as its application typeface. Preserve the existing compact, high-contrast hierarchy:

| Role | Typical treatment |
| --- | --- |
| Page/title | `text-xl` through `text-2xl`, heavy/bold, compact leading |
| Section/card heading | `text-base` through `text-xl`, bold/black |
| Body | `text-sm` or `text-base`, normal/semibold |
| Metadata | `text-xs` or `text-[11px]`, muted |
| Eyebrow/status label | about `10px`, uppercase, black/bold, wider tracking |
| Primary numeric readout | intentionally large and heavy, e.g. the rating value |

### Eyebrow typography usage

The small uppercase eyebrow treatment is a deliberate Comic Pile motif for compact status/category/metadata labels. Its usage must be semantically disciplined:

**Appropriate uses:**
- Status badges and indicators (e.g., "COMPLETED", "IN PROGRESS", priority levels)
- Compact category/metadata labels (e.g., "COLLECTOR'S EDITION", "VARIANT", "DIGITAL")
- Selected intentional hero branding (e.g., landing page brand/tagline)
- Navigation labels where space is extremely constrained

**Inappropriate uses:**
- Page subtitles (use section heading styles instead)
- Form labels and fieldset legends (use proper form label hierarchy)
- Ordinary metadata that doesn't carry status/category meaning
- Section headers (use card/section heading styles instead)
- Buttons and action text (use button hierarchy instead)
- Helper copy or descriptive text

**Migration guidance:**
- Replace inappropriate eyebrow usage with existing typography roles:
  - Form labels: Use `text-sm font-medium` with proper spacing
  - Page subtitles: Use `text-base font-semibold` or `text-lg font-semibold`
  - Section headers: Use `text-base font-bold` or `text-lg font-semibold`
  - Ordinary metadata: Use `text-xs` or `text-[11px]` without uppercase/tracking
- Preserve the eyebrow treatment for legitimate status, category, and compact metadata uses
- Do not introduce new arbitrary font-size/tracking combinations to replace the old pattern

Use line height appropriate to content. Titles may be tight; descriptions and explanatory copy must remain comfortably readable. Avoid arbitrary font sizes when an existing role fits.

## Borders, radii, elevation, and surfaces

Use shape to indicate surface hierarchy, not feature ownership.

- `rounded-lg`: controls, compact dialogs, and smaller contained surfaces.
- `rounded-xl`: ordinary cards, controls, and grouped interactive surfaces.
- `rounded-2xl`: prominent panels or hero/selected-state cards.
- Pill/capsule radii are for chips, badges, compact status controls, and intentionally pill-shaped actions, not generic cards.

The legacy `glass-card` class has been retired and is no longer used. Ordinary cards and panels should use the semantic `.surface-panel` class with `--theme-bg-panel` and `--theme-border`. For a bounded surface that needs backdrop blur, use `.surface-glass`. It paints an opaque panel with a border and radius, so never put it on a full-window backdrop: it hides the page (#7798). Modal dialogs use `.surface-modal` for elevated dialog surfaces with stronger shadows.

Borders should normally use `--theme-border`. Stronger colored borders communicate state or domain meaning. Shadows/elevation should be sparse. Ordinary cards do not need unique shadows. Reserve strong shadows for overlays, active dice/effects, selected states, or another clear depth/state cue.

### Semantic surface classes

Use semantic surface classes to ensure consistent styling across the application:

- `.surface-panel`: Ordinary cards and panels with semantic background and border
- `.surface-glass`: Bounded surfaces with backdrop blur. Not for dialog backdrops, which `Modal` draws as a translucent dim layer over a still-visible page
- `.surface-modal`: Elevated dialog surfaces with stronger shadows and opaque backgrounds
- `.surface-floating`: Movable inspection panels with a subtly translucent, blurred surface that keeps the underlying page identifiable while text and controls stay legible

These classes use the semantic Night Shift tokens (`--theme-bg-panel`, `--theme-border`) and ensure proper layering and readability.

## Icons

Icons support recognition; they do not replace labels for unfamiliar or high-consequence actions.

- Keep icons visually subordinate to the action or navigation label.
- Reuse the size of neighboring icons in the same surface rather than inventing a local size.
- Use compact icons for inline metadata/status, medium icons for ordinary controls/navigation, and large decorative icons only for intentional empty/loading/hero states.
- Icon-only interactive controls require an accessible name and a sufficiently large hit target.

Do not mix unrelated icon families or visual weights in the same control group without a product reason.

## Component vocabulary

The repository does not yet have a complete primitive library. That is not permission to invent a new visual treatment at every call site. Think in these semantic primitives even where the current implementation is local markup.

### Actions and buttons

Use one of these roles:

- **Primary:** the next affirmative workflow action. One dominant primary action per local decision area is the default.
- **Secondary:** ordinary supporting action with lower visual emphasis.
- **Destructive/cancel:** uses danger semantics when the consequence warrants it. A benign Back/Close action does not need danger styling merely because it exits something.
- **Icon action:** compact utility action whose icon is recognizable and accessible.

Buttons in the same group should share height, radius, typography, and interaction behavior unless hierarchy intentionally differs. Avoid new one-off button treatments for feature branding.

**Quiet secondary actions (#6043):** supporting controls such as Shuffle, sort, Map Series and sidebar utilities use the shared `.action-quiet` class. It reads as a transparent control with a semantic border (`--theme-border`), a restrained hover fill (`--theme-bg-hover`), muted/primary text and a visible `--theme-focus-ring`; the `.action-quiet-emphasis` modifier adds comic emphasis for the affirmative button in a quiet confirmation. These roles are not danger semantics: reordering the queue is a secondary action, not a destructive outcome. Do not add local filled or red treatments to these controls.

`--theme-bg-hover` is an interactive role. A control may rest transparent, panel-filled or on the surrounding surface, but it must not sit permanently on the hover token as if already hovered; indicate interaction by changing to `--theme-bg-hover` on hover/focus. Shared primitives own their own focus visibility: `Modal`'s close control, navigation rows and dialog actions all expose `--theme-focus-ring` on `:focus-visible` rather than clearing the outline alone.

Decorative glow is not a surface or a status cue. Titles use no ambient text shadow, the Roll workspace has no large colored halo behind the die, and the rating readout is not a light source; its graded status color carries the state. Purposeful die-state lighting, focus rings and status feedback keep their semantic roles.

### Form controls

Inputs, selects, textareas, sliders, and toggles should share the surrounding surface vocabulary and expose visible focus using `--theme-focus-ring`. On mobile, controls must remain inside their container and retain at least the iOS no-zoom text size where editable text is involved.

Validation/error state should add semantic feedback without changing layout unpredictably.

### Cards and panels

A card groups related information. A panel may organize a larger workflow region. Neither should be added merely to put a rounded rectangle around every cluster.

Default properties are semantic panel background, semantic border, an established radius, and content-sized height. Do not stretch cards to equal heights unless the contents genuinely benefit from comparison.

Comic, continuity, and personal-context regions may use their corresponding semantic accent to create domain identity without changing the entire component grammar.

### Badges, chips, and status indicators

Badges and chips are compact state/category markers. Keep them short, content-sized, and visually quieter than primary controls. Color must carry a semantic state or domain role, not merely make a row more colorful.

### Page shell and headers

Pages live inside the shared application shell. Prefer consistent gutters and a bounded readable content region over per-page edge offsets. Headings and nearby actions should wrap/reflow as a unit instead of escaping the viewport.

The fixed navigation and safe-area padding are shell responsibilities. Feature pages should not independently guess navigation heights.

### Shared cover wall

Every signed-in view renders exactly one decorative comic-cover wall from the shared application shell (`app-cover-wall`), at the lowest layer behind all page content. Pages never mount their own ambient cover wall: the shell owns it so it stays mounted across navigation and the reader's cover pool is requested once and cached for every route. A page with artwork of its own, such as Roll's creator showcase, hands those covers to the shell through `useCreatorWall` (#8014): they replace the pool on the same wall, under the same wash, and the pool returns when the page clears them or is left. The wall is pointer-inert and hidden from assistive technology, and it never sits above navigation, menus, dialogs or toasts.

Page roots must stay transparent (or use a bounded translucent surface) so the wall remains visible; a full-page opaque background is a defect. The shared wall paints one even wash at about 25% cover strength with no radial fade, so the art reads the same at the centre and the edges. Text that sits directly on the wall (page titles, subtitles, empty states, toolbars) reuses the single `.cover-wall-backing` class instead of restating a page colour on every page; cards and panels are already opaque. A column of plain text takes one backing for the whole column rather than one per line (`PublicPageFrame` with `textOnWall`, and the Reading List editor's own column), and so do the comic's details over Roll's enlarged cover (#8015). The page-coloured `.cover-wall-backing` is opaque, so a column hides the art's lettering from its words and a control on the wall keeps its own panel colour; a column and the comic details add `.cover-wall-reading-surface`, a heavier page colour that the covers still show faintly through (#8015). Foreground text and controls keep WCAG AA contrast over the art, in Light and Dark, not by assuming the art is dark. Reduced motion stops the wall's rotation, and the shared pause control freezes it without unmounting. Covers are rendered as supplied by their provider; no server-side image processing is introduced for the wall.

### Modal/dialog surfaces

Use the shared `Modal` behavior for modal interactions unless a distinct interaction model is required. Its current behavior establishes the contract: portal layering, focus trapping/restoration, Escape/backdrop ownership for the topmost dialog, root scroll locking, mobile bottom-sheet presentation, desktop centered presentation, safe-area accommodation, and viewport-bounded scrolling.

Dialogs must fit within the dynamic viewport. Their chrome remains reachable while the dialog body scrolls. Do not solve overflow by allowing buttons or titles to disappear beyond the viewport.

The feedback dialog opts into `Modal`'s `floating` presentation (#6874): on desktop it is a compact, subtly translucent inspection panel over a lightly translucent, inert backdrop that does not dismiss on click (Escape and Close still close it, so a stray inspection click cannot discard the draft), movable by its header handle with pointer dragging or arrow keys (Home resets), and clamped to the visible viewport on drag, window resize and panel growth. On phones and short viewports it keeps the bottom-sheet placement with a bounded height and internal scrolling so the page remains partly visible and actions stay reachable. Ordinary dialogs keep the centered opaque presentation.

### Loading, empty, and error states

- **Loading:** preserve enough geometry to avoid disruptive jumps, but do not manufacture a full empty card when the eventual region may not exist.
- **Empty:** say what is absent and, when useful, what the user can do next. If a section has no meaningful content and no action, omitting it is often preferable to rendering an empty decorative box.
- **Error:** distinguish a failed load/action from a legitimate empty state and provide a recovery action when one exists.

## Responsive behavior

Responsive rules describe behavior, not screenshots.

### Viewport ranges

Tailwind's existing breakpoints are the default guardrails. Do not add a new breakpoint for a single feature unless the layout has a demonstrated behavioral transition that the existing breakpoints cannot express.

**Tailwind's breakpoint contract is canonical:** `md = 768px`, `lg = 1024px`, `xl = 1280px`.

**Tablet portrait is an explicit product band.** At `md` through just below `lg`, the desktop/sidebar navigation model remains available but the left navigation is **collapsed by default** to protect content width. Nav collapse persistence represents **user preference**, while viewport constraints determine what can currently be displayed. A viewport transition must not erase the user's stored preference merely because the current band cannot display it. On a first visit with no stored preference, use the band's default.

**Phone/mobile chrome remains determined by the canonical `md` boundary** rather than an independently maintained JS threshold.

### Mobile and narrow layouts

Narrow layouts may stack vertically and scroll naturally. Maintain readable order, touch targets, safe-area spacing, and horizontal containment. Horizontal scrolling is not an acceptable fallback for ordinary application content.

### Desktop and wide layouts

Desktop should use available width and height as a dashboard canvas when the task benefits from simultaneous context. Pack independent regions rather than reserving blank grid coordinates. For workflows such as Roll, primary information and actions should remain above the fold whenever their actual combined content reasonably fits.

Desktop is not automatically a vertically stretched mobile page. Conversely, do not shrink text or controls below comfortable sizes just to force genuinely dense content into one viewport.

### Grids and cards

Use Grid/Flexbox as layout algorithms. Prefer content-aware packing, `minmax`, `auto-fit`/`auto-fill`, wrapping, and `min-w-0` containment over fixed semantic row/column coordinates that create holes when optional content disappears.

Cards should remain content-sized unless equal sizing has a comparison/product purpose.

### Fixed and sticky chrome

Fixed/sticky elements must not cover reachable content. The shared shell owns ordinary bottom-navigation clearance. Any new fixed element must account for safe areas, keyboard/focus reachability, and content clearance at every viewport where it appears.

### Scrolling

Scrolling is correct when information density genuinely exceeds available space, particularly on mobile. Scrolling is a defect signal when controls are below the fold because of blank grid tracks, oversized decorative media, unnecessary fixed heights, or other manufactured whitespace.

### Responsive implementation ownership

All responsive behavior must follow the canonical breakpoint contract defined above:

* **Tailwind's breakpoint contract is canonical:** `md = 768px`, `lg = 1024px`, `xl = 1280px`.
* **CSS/Tailwind owns responsive presentation.** Do not hard-code responsive behavior with direct `window.innerWidth` comparisons.
* **JS responsive behavior** uses the shared `matchMedia` abstraction (`useMatchMedia`, `useResponsive`) from `frontend/src/utils/responsive.ts`.
* **No duplicated breakpoint constants.** All code references the canonical values from the shared module.
* **Tablet portrait** (768 through 1023) is an explicit product band. Nav is collapsed by default when there is no stored user preference.
* **Viewport transitions must not erase persisted user preferences.** A user's stored collapse preference survives crossing the `md` or `lg` boundaries.

## Motion

Motion should explain state or reinforce an intentional playful interaction, such as the dice. Ordinary navigation and CRUD interactions should not accumulate decorative animation. Respect `prefers-reduced-motion`; new nonessential animations require a reduced-motion behavior.

## Accessibility is part of the visual grammar

Visible focus, sufficient contrast, readable type, semantic control labels, touch target size, and viewport reachability are design requirements, not separate polish. Color should not be the sole carrier of status where the distinction matters.

## Variation rule

**Do not introduce a new font size, spacing value, radius, color role, button treatment, card treatment, breakpoint, shadow, or layout convention merely for local convenience.** Reuse this grammar when an existing semantic role can express the product meaning.

A genuinely new visual role is allowed when all of the following are true:

1. the existing vocabulary cannot express a distinct product meaning or interaction requirement;
2. the variation is expected to recur or is important enough to name explicitly;
3. it works across authenticated and unauthenticated shells and supported viewport classes;
4. accessibility and interaction behavior are defined with it;
5. the new role is documented here, or a focused architecture issue explicitly owns that update.

A one-off value that cannot meet those conditions should usually be redesigned using an existing role rather than promoted into a token.

## Audit and review workflow

Use the repository audits as evidence, not as an automatic style judge:

```bash
cd frontend && pnpm run audit:style
```

The static audit inventories arbitrary Tailwind values, palette use, raw controls, inline styles, CSS vocabularies, and high-concentration files. A finding is a review prompt, not proof of a bug.

The rendered UI audit owned by #2043/#2070 provides geometry/screenshots across representative states and viewport classes. Rendered evidence outranks class-string aesthetics when the requirement is reachability, overflow, containment, or responsive packing.

When changing frontend visuals, ask in review:

- Does an existing semantic token express this meaning?
- Is this spacing/type/radius treatment already a named role, or am I creating a new local dialect?
- Does optional content disappear cleanly without leaving geometry behind?
- Does the layout reflow rather than overlap or horizontally escape?
- Are important actions reachable at the supported viewport sizes?
- Does the change use the semantic roles in both resolved modes and the selected built-in palette or validated custom variant (not a new palette, and no palette control beyond the shipped System/Light/Dark mode, built-in preset choice and contrast-checked custom editor) and preserve keyboard/focus behavior?

## Migration policy

This document does not declare all current variation wrong and does not authorize a mass cleanup. Existing drift should be addressed incrementally through focused issues, preferably when a feature is already being changed or when audit evidence identifies a user-visible/systemic problem.

Do not replace Tailwind, introduce a component framework, or perform repository-wide class rewrites solely to conform old code to this document. Shared primitives should be introduced when repeated behavior and presentation make the abstraction pay for itself.
