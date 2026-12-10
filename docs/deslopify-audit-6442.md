# Deslopify audit: issue toggle list (#6442)

<!-- docs-path-check: historical -->

Audit of the 21 AI-slop patterns from
[Signs of AI slop in design](https://www.paralect.com/blog/signs-of-ai-slop-in-design)
against the files named by issue #6442. Every cell uses one of the three
required verdicts: **Fixed**, **Not found**, or **Left on purpose** with the
reason.

Files audited:

- `frontend/src/pages/QueuePage/IssueToggleList.tsx`
- `frontend/src/pages/QueuePage/IssueStatusIndicators.tsx`
- `frontend/src/pages/QueuePage/IssueToggleList.api.ts`
- `frontend/src/pages/QueuePage/useIssueStructurePreview.ts`
- `frontend/src/unit/IssueToggleList*.test.tsx`

## File-by-pattern audit

| # | Pattern | IssueToggleList.tsx | IssueStatusIndicators.tsx | IssueToggleList.api.ts | useIssueStructurePreview.ts | IssueToggleList*.test.tsx |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Colored stripe on rounded cards | Not found | Not found | Not found | Not found | Not found |
| 2 | Borders around every block | Left on purpose: pill and row borders separate the interactive queue entries and carry read state; there is no nested box-in-box decoration | Not found | Not found | Not found | Not found |
| 3 | Colored italic text for accent | Not found | Not found | Not found | Not found | Not found |
| 4 | All caps label above every heading | Fixed: the `Issues` labels are now section headings, the Show all and Reorder/Done controls use the quiet button role, and `Manage dependencies` is normal case | Not found | Not found | Not found | Not found |
| 5 | Badges and dots that mean nothing | Left on purpose: the read/unread marker is real issue status, not a decorative pill | Left on purpose: the marker renders real read state | Not found | Not found | Not found |
| 6 | Monospace labels and inputs | Not found | Not found | Not found | Not found | Not found |
| 7 | Numbers written as words | Not found | Not found | Not found | Not found | Not found |
| 8 | Long titles full of nouns | Not found | Not found | Not found | Not found | Not found |
| 9 | Emoji as icons | Fixed: the check, dot and chain glyphs were replaced by Heroicons with text | Fixed: `CheckCircleIcon`, `BookOpenIcon` and `LinkIcon` plus text replace emoji | Not found | Not found | Not found |
| 10 | Placeholders instead of avatars, logos and images | Not found | Not found | Not found | Not found | Not found |
| 11 | Overstuffed screens | Left on purpose: each control (toggle, reorder, move, delete, dependencies, add) performs a queue action; none is decorative | Not found | Not found | Not found | Not found |
| 12 | Visual metaphors explained with labels | Not found | Not found | Not found | Not found | Not found |
| 13 | Demos made of text | Not found | Not found | Not found | Not found | Not found |
| 14 | Glass cards | Not found | Not found | Not found | Not found | Not found |
| 15 | Same radius and shadow on everything | Left on purpose: radii follow the documented control/card scale and no new shadow was introduced; the design system owns this | Not found | Not found | Not found | Not found |
| 16 | Light gray text on white | Not found: text uses semantic Night Shift roles; the opacity-based de-emphasis on the dependency indicator was removed | Not found: semantic text role, no opacity | Not found | Not found | Not found |
| 17 | Animation and motion with nothing to say | Not found: only short state transitions (`transition-colors`/`transition-all`); no decorative animation | Not found | Not found | Not found | Not found |
| 18 | Heavy appear animations on every block | Not found | Not found | Not found | Not found | Not found |
| 19 | Proof nobody can check | Not found | Not found | Not found | Not found | Not found |
| 20 | Purple gradients | Not found | Not found | Not found | Not found | Not found |
| 21 | Glow, neon and grid lines on dark | Not found | Not found | Not found | Not found | Not found |

The type-only `IssueToggleList.api.ts`, the hook-only
`useIssueStructurePreview.ts` and the test files render no product UI, so no
visual pattern applies there; the tests were left unchanged because they pin
behavior, not the removed decoration.

## What changed

- `frontend/src/pages/QueuePage/IssueStatusIndicators.tsx` is new. It exports
  `IssueReadState` (read/unread icon plus text) and `IssueDependencyIndicator`
  (a dependency button with the Heroicons link icon, the existing
  `View dependencies for issue #N` accessible name and the dependency tooltip).
- `frontend/src/pages/QueuePage/IssueToggleList.tsx`:
  - the read-state emoji and chain glyph are gone; the pill and reorder row use
    the extracted indicators, and the duplicate dependency markup moved out of
    the main file;
  - `Issues` is an `h2` section heading (`text-base font-bold`) instead of a
    10px uppercase tracked eyebrow;
  - the Show all and Reorder/Done controls use the documented `.action-quiet`
    button role (`.action-quiet-emphasis` while reorder mode is active);
  - the `Manage dependencies` label is normal case;
  - the helper line no longer uses italic;
  - the Show all control still appears only when more than 5 issues exist, and
    reorder rows still show the visible issue number.
- The upward and downward arrow controls were kept on purpose: they are
  directional controls with explicit `aria-label` text, not emoji.

Emoji scan by Unicode range (`\p{Extended_Pictographic}`, variation selectors
and joiners) over the four source files reports no matches; the remaining arrow
glyphs (`↑`, `↓`, `←`, `→`) do not carry emoji presentation.

## Validation

- `pnpm run lint:anti-slop` passes.
- `pnpm --dir frontend exec eslint` on both changed source files passes, and
  `IssueToggleList.tsx` stays under the 1200-line eslint `max-lines` budget.
- `pnpm --dir frontend run typecheck` passes.
- `pnpm --dir frontend exec vitest run src/unit/IssueToggleList` passes: 10
  files, 99 tests.
