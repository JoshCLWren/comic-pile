# Deslopify audit: all views (#6366)

<!-- docs-path-check: historical -->

Closure audit for issue #6366 against the 21 patterns in
[Signs of AI slop in design](https://www.paralect.com/blog/signs-of-ai-slop-in-design).
The per-area slices recorded their own before/after evidence on their child
issues; this document is the parent pass: it re-checks the cross-cutting
patterns (emoji, eyebrow, monospace, italic, contrast, colored shadow) against
every view, fixes the residual hits, and pins the result with a repo-wide guard.

Verdicts per cell: **–** not found, **F** fixed in this pass, **G** enforced by
`frontend/src/unit/deslopifyAllViews.test.ts`, **P** left on purpose (reason in
[Judgment calls](#judgment-calls)).

## How the sweep was run

- Unicode-range emoji search (`\p{Extended_Pictographic}` and
  `\p{Emoji_Presentation}`, not a hand list) over `frontend/src/pages`,
  `frontend/src/components` and the `frontend/index.html` first-paint shell.
  The only non-ASCII glyphs left are the rating readouts `★` and `½`, which are
  text, not emoji presentation (verified in Node: both report `false` for every
  emoji property), and the emoji sweep strips them before matching.
- Every `font-mono` and every whole-word `italic` hit in those trees was opened
  and judged, not counted.
- Every `uppercase`/`tracking-*` hit was opened and classified as a real
  status/category label (keep) or a heading, form label, section label, action
  or ordinary metadata misuse (fix).
- Every colored shadow/glow/drop-shadow hit was opened.
- Contrast is computed from the tokens in `frontend/src/styles.css`, not judged
  by eye.

## Route-level views

| View | #1 | #2 | #3 | #4 | #5 | #6 | #7 | #8 | #9 | #10 | #11 | #12 | #13 | #14 | #15 | #16 | #17 | #18 | #19 | #20 | #21 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `frontend/src/pages/LandingPage.tsx` | – | P2 | – | P4 | – | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/DemoRollPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | F17 | – | – | G | – |
| `frontend/src/pages/LoginPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/RegisterPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/ForgotPasswordPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/ResetPasswordPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/NotFoundPage.tsx` | – | – | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/HelpPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/WhatsNewPage.tsx` | – | P2 | – | P4 | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/MorePage.tsx` | – | P2 | – | – | – | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/SearchPage.tsx` | – | P2 | – | F | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/CrossoversPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/CrossoverDetailPage.tsx` | – | P2 | – | F | – | F | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/HistoryPage.tsx` | – | P2 | – | F | – | – | – | – | G | – | P11 | – | – | – | P15 | P16 | F17 | – | – | G | – |
| `frontend/src/pages/ReaderStatsPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/CreatorsPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | P10 | P11 | – | – | – | P15 | P16 | F17 | – | – | G | – |
| `frontend/src/pages/CreatorDetailPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | P10 | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/CreatorComparisonPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | P10 | P11 | – | – | – | P15 | P16 | F17 | – | – | G | – |
| `frontend/src/pages/CblBrowserPage.tsx` | – | P2 | – | – | P5 | F | – | – | G | – | P11 | – | – | – | P15 | P16 | F17 | – | – | G | – |
| `frontend/src/pages/ReadingListEditorPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/ReadingPlanDetailPage.tsx` | – | P2 | – | P4 | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/ReadingPlanEditRoute.tsx` | – | P2 | – | – | – | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/SettingsPage.tsx` | – | P2 | – | – | – | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/ContinuityPlannerPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/ContinuityPlansIndexPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/DuplicateReconciliationPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/SessionPage.tsx` | – | P2 | – | – | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/ThreadDetailView.tsx` | – | P2 | – | P4 | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | – |
| `frontend/src/pages/QueuePage/QueuePage.tsx` | – | P2 | – | – | P5 | – | – | – | G | – | P11 | – | – | – | P15 | P16 | – | – | – | G | P21 |
| `frontend/src/pages/RollPage/index.tsx` | – | P2 | – | – | P5 | – | – | – | G | – | – | – | – | – | P15 | P16 | – | – | – | G | – |

## View components re-checked in this pass

| View | #3 | #4 | #6 | #9 | #10 | #16 | #17 | #21 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `frontend/src/pages/history/ActivityTimeline.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/pages/HistoryFilters.tsx` | – | – | – | G | – | P16 | – | – |
| `frontend/src/pages/creators/CreatorDetailMetrics.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/pages/creators/CreatorDirectoryCard.tsx` | – | – | – | G | P10 | P16 | – | – |
| `frontend/src/pages/RollPage/components/ThreadPool.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/pages/RollPage/components/ReadingPathPanel.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/pages/RollPage/components/ReadingContextPillar.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/pages/RollPage/components/ReadingOrderGroups.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/pages/RollPage/components/LastReadStrip.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/pages/RollPage/components/RollFooter.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/pages/RollPage/components/RollRecoveryCard.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/pages/SeriesDetailHero.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/pages/QueuePage/QueueMappingHealthIndicator.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/pages/QueuePage/ExcludedThreadsSection.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/components/ComicIssueCard.tsx` | F | P4 | – | G | P10 | P16 | – | – |
| `frontend/src/components/ComicVineMetadataStatus.tsx` | F | – | – | G | – | P16 | – | – |
| `frontend/src/components/PositionSlider.tsx` | F | F | – | G | – | P16 | – | P21 |
| `frontend/src/components/ContinuityCorrectionDialog.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/components/AddToComicPileDialog.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/components/AddSeriesFromComicVineDialog.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/components/ComicVineSearchDialog.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/components/QueueMapSeriesDialog.tsx` | – | F | – | G | – | P16 | – | – |
| `frontend/src/components/DependencyFlowchart.tsx` | – | – | – | G | – | F16 | – | P21 |
| `frontend/src/components/public/PublicPageFrame.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/components/public/PublicAuthShell.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/components/readingLists/ReadingListHero.tsx` | – | P4 | – | G | – | P16 | – | – |
| `frontend/src/components/Navigation.tsx` | – | P4 | – | G | – | P16 | – | – |

Every other module under `frontend/src/pages` and `frontend/src/components` is
still swept by `deslopifyAllViews.test.ts` for patterns 3, 6, 9, 14, 17, 20 and
21. The remaining visual page modules live in `QueuePage/`, `RollPage/components/`,
`continuity-planner/`, `creators/`, `history/` and `thread-detail/`; the same
judgment rules (P2, P4, P5, P10, P11, P15, P16, P21 above) apply to them, and
every sweep hit in those directories is fixed above. Two `border-l-2` hits
remain and are legitimate status cues, not decorative stripes: the current issue
row in `ReadingContextPillar` and each exclusion reason in `ExclusionExplanation`.
The only CSS gradient is the rating slider's two-token progress fill
(`styles.css`), which encodes the selected value rather than decorating a hero.
Modules with no rendered output (hooks, `types.ts`, `*.api.ts`,
`actionClasses.ts`, layout/geometry helpers, `use*.ts`) have no visual surface;
their behavior tests already own them.

## Judgment calls

- **P2 Borders.** Borders carry the documented Night Shift surface hierarchy
  (`docs/FRONTEND_VISUAL_GRAMMAR.md`): `--theme-border` on panels, stronger
  borders only for state or domain meaning. They are not decorative
  box-in-box stripes.
- **P4 Eyebrow.** Kept only where it is real status/category/metadata:
  page brand taglines and auth shells, the `Series` category over a title, the
  `Last read` status, recovery status banners, queue mapping health,
  activity-type labels, excluded-group source kinds, and the `Comic Pile`
  wordmark. The history entry action links, section headers, form labels and
  stat labels were converted to normal case.
- **P5 Badges.** Pills and dots that remain encode real state (read/unread,
  coverage confidence, mapping classification), not `NEW`/`BETA`/`AI` labels.
- **P10 Placeholders.** Creator and issue covers use the real
  `ComicIssueCover` artwork path; when the provider has no image the frame says
  `No cover` and exposes `aria-label="No cover for …"`. There are no initials
  avatars, `LOGO` boxes or `placehold.co` sources anywhere.
- **P11 Overstuffing.** Data views (History, Stats, Creators, reading plans,
  continuity planner) keep only controls that change data or navigate to it.
  Each section has a single dominant action; the quiet `.action-quiet` role
  owns the supporting ones.
- **P15 Radii and elevation.** Governed by the grammar's radius scale and the
  "shadows are sparse" rule; this pass added no shadow and flattened no
  intentional selected state.
- **P16 Contrast.** `--theme-text-dim` (`#aab6c6`) is 8.7:1 on the page
  (`#14171d`), 8.0:1 on navigation (`#1b1f27`) and 7.2:1 on panels
  (`#222832`) — above the 4.5:1 floor without a token change.
  `nightShiftPalette.test.ts` already asserts every text/status role on every
  shared surface, and `deslopifyAllViews.test.ts` now recomputes the dim role
  directly from `styles.css`.
- **P21 Glow.** Only two colored shadows remain, both depth/state cues rather
  than ambient decoration: the floating Queue action's action-colored shadow
  and the rating-slider thumb. `.surface-modal` keeps its dialog elevation
  shadow. `text-glow` is a retired, neutralised alias (`text-shadow: none`).
- **F16 DependencyFlowchart lock.** The blocked-node lock is inline SVG tinted
  `currentColor` from `--theme-warning` (`#f2d08a`). On the 30% `--theme-danger`
  (`#f19999`) blocked fill over the page (`#14171d`) it measures 6.6:1, so the
  lock survives Night Shift; the new test pins both the contrast and the
  inline-SVG contract.
- **F17 Reduced motion.** Every skeleton and spinner in pages/components now
  pairs `animate-spin`/`animate-pulse` with `motion-reduce:animate-none`, and
  the guard fails a future animation that drops it.
- **F3/F6.** The residual italic accents (issue availability advisory,
  ComicVine status line, PositionSlider missing-thread label) and the two
  page monospace labels (crossover member position, CBL position) were opened:
  none was code or a copyable value, so they now use normal text and
  `tabular-nums`.

## Emoji re-sweep result

`frontend/index.html` renders the first-paint shell as inline SVG (book mark
plus four Heroicons-style nav paths) and `bootstrapShell.test.ts` guards it with
a Unicode-range assertion, so the pre-React paint is already emoji-free. The
repo-wide sweep over pages and components now reports zero emoji; the only
symbols that remain are rating glyphs (`★`, `½`), the read/close marks (`✓`,
`○`) and the arrow characters (`←`, `→`), none of which carry emoji
presentation.

## Screenshots

This worker ran headless without the UI-audit stack, so it did not capture a
before/after screenshot pair itself. The exact-head CI run
`48490880429` uploaded `rendered-ui-audit-664c42838c11beec894c46eec17f764a754f9b74`
with 32 rendered scenarios (roll, roll-rating, queue, history, crossover-events,
continuity-plans, continuity-planner and the manual picker at phone, tablet,
desktop and wide-desktop viewports). Those are real "after" captures at this
head. The child slices recorded their per-file audit tables in their issue
comments, not screenshot pairs. The source diff, the computed contrast checks
and the source-sweep assertions below are the remaining evidence for this pass.
No "before" capture exists for this head and no screenshot or proof image was
invented.

## Checklist mapping

- Per-view audit table: this document (route views + re-checked components +
  automated sweep over every remaining module).
- #9 emoji as icons: first-paint shell verified; Unicode-range re-sweep added
  and green.
- #4/#6 eyebrow and monospace: SearchPage, HistoryPage, ActivityTimeline,
  CrossoverDetailPage, ThreadPool, ReadingPathPanel, ReadingContextPillar,
  ReadingOrderGroups, CreatorDetailMetrics, ContinuityCorrectionDialog,
  AddToComicPileDialog, AddSeriesFromComicVineDialog, ComicVineSearchDialog,
  QueueMapSeriesDialog, PositionSlider, CblBrowserPage.
- #16 `--theme-text-dim` contrast: 7.2:1 worst case (panel), locked by
  `nightShiftPalette.test.ts` and `deslopifyAllViews.test.ts`.
- #8/#11/#12/#13/#19 on Landing/DemoRoll: read in full; concrete copy, one
  primary action per section, a real interactive demo, no invented proof.
- #10 creator placeholders: real cover artwork or a labelled `No cover` frame.
- #3/#21 italic and colored shadows: every hit opened and resolved above.
- DependencyFlowchart lock on Night Shift: computed 6.5:1, pinned by test.
- `lint:anti-slop`, eslint, tsc, focused unit tests: run and green.

## Validation

- `pnpm run lint:anti-slop` from the repository root: passes.
- `frontend/node_modules/.bin/eslint` on every changed source file: no errors.
- `tsc -P tsconfig.json --noEmit` and `tsc -P tsconfig.test.json --noEmit`: pass.
- Focused Vitest runs: `deslopifyAllViews`, the public/shared/creator/Roll
  deslopify guards, all `HistoryPage*`, `CrossoversPage*`,
  `CrossoverDetailPage`, `CblBrowserPage*`, `CreatorsPage`,
  `CreatorDetailPage`, `CreatorComparisonPage`, `NightShiftCreators`,
  `PositionSlider*`, `ContinuityCorrectionDialog`, `AddToComicPileDialog`,
  `AddSeriesFromComicVineDialog*`, `ComicVineSearchDialog*`,
  `QueueMapSeriesDialog*`, `ReadingContextPillar*`, `ReadingPathPanel`,
  `ReadingOrderGroups`, `RatingViewReadingOrderGroups`, `YourContextPillar`,
  `ImageWithLoading`, `CreatorMetricDrilldownModal`,
  `NightShiftPresentation.coverage`, `nightShiftPalette` and
  `readingListNightShiftPresentation` — all green.
