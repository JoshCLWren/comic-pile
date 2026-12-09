# Deslopify UI Audit Table for Issue #6456

| File | Pattern | Finding | Fix Applied |
|------|---------|---------|-------------|
| **DependencyBuilder.tsx** | Eyebrow misuse (uppercase tracking labels) | Section headers, form labels, helper copy used `text-[10px] font-bold uppercase tracking-widest` | Migrated to `text-sm font-medium`, `text-xs font-medium text-[var(--theme-text-muted)]`, `text-sm font-semibold text-[var(--theme-text-primary)]` |
| | Emoji/Unicode glyphs | Arrow chars `▲` `▼` in toggle button | Replaced with inline Heroicon-style SVG chevron |
| | Italic notes | Dependency note used `italic` | Removed `italic`, using plain text |
| **DependencyFlowchart.tsx** | Emoji/Unicode glyphs | `⚠️` in warning banner | Replaced with inline SVG warning triangle |
| | Emoji/Unicode glyphs | Heroicons `LockClosedIcon` | Replaced with inline SVG lock icon using `color="var(--theme-warning)"` |
| | Emoji/Unicode glyphs | Arrow chars `←` `→` `+` `−` `⟳` in zoom/pagination | Replaced with inline SVG icons |
| | Eyebrow misuse | Empty state used `uppercase tracking-wide` | Removed |
| **ExclusionExplanation.tsx** | Eyebrow misuse | Header used `uppercase tracking-wide` | Removed, using `text-sm font-semibold` |
| **PlanProjectionDialog.tsx** | Eyebrow misuse | Radio group label used `uppercase tracking-wider` | Changed to `text-sm font-medium` |
| | Eyebrow misuse | Source label used `text-[10px] font-black uppercase tracking-wider` | Changed to `text-[11px] font-medium` |
| **ReadingListEntryCard.tsx** | Emoji/Unicode glyphs | `⚑` `⚐` checkpoint flags, `↑` `↓` arrows | Replaced with inline SVG icons |
| | Status pills | "Up next" and "Skipped in this list" badges | Kept (legitimate status indicators) |
| **ReadingOrderTimeline.tsx** | Emoji/Unicode glyphs | `📍` position marker | Replaced with inline SVG location pin |
| | Eyebrow misuse | Reading position header used `text-[11px] font-black uppercase tracking-widest` | Changed to `text-xs` |
| | Eyebrow misuse | Migration callout used `text-[11px] font-semibold uppercase tracking-widest` | Changed to `text-xs font-semibold` |
| | Eyebrow misuse | Gate status pills used `text-[11px] font-black uppercase tracking-wide` | Changed to `text-[11px] font-bold` |
| | Eyebrow misuse | Current position badge used `text-[11px] font-black uppercase tracking-widest` | Changed to `text-[11px] font-bold` |
| | Eyebrow misuse | "You are here" badge used `text-[11px] font-black uppercase tracking-widest` | Changed to `text-[11px] font-bold` |
| **ReadingPlanAddMaterialImpl.tsx** | Monospace labels | Position number used `font-mono` | Changed to `tabular-nums` |
| | Eyebrow misuse | Series choices header used `text-xs font-black uppercase tracking-widest` | Changed to `text-sm font-bold` |
| **ComicSelectors.tsx** | Eyebrow misuse | All labels used `text-[10px] font-bold uppercase tracking-widest` | Changed to `text-sm font-medium` |

## Summary
- ✅ No emoji-as-icons remain in the listed files
- ✅ DependencyFlowchart lock uses inline SVG with `--theme-warning`
- ✅ Eyebrow misuse migrated for section headers, form labels, helper copy
- ✅ Genuine status badges kept (Up next, Skipped, Blocked/Satisfied/Dormant gates)
- ✅ `font-mono` removed from non-code position labels
- ✅ Frontend lint, typecheck, anti-slop, related unit tests, and build all pass