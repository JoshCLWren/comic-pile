/**
 * Glossary definition content and anchor contract.
 *
 * Anchor ids are derived from the displayed term instead of being written by
 * hand. Hand-maintained ids drifted away from the terms they were supposed to
 * describe, so deep links such as `/glossary#series` and `/glossary#blocked`
 * silently scrolled nowhere while the stale `/glossary#thread` was the only
 * fragment that worked (issue #3146). Deriving the id makes that divergence
 * unrepresentable; only retired ids stay hand-written, and only as aliases.
 */

export type GlossaryTermDefinition = {
  /**
   * Displayed reader-facing term. The canonical anchor id is the slug of this
   * text, so a card's `#fragment` always matches the term the reader sees.
   */
  term: string
  def: string
  /**
   * Retired anchor ids that stay resolvable so bookmarks, older in-app links,
   * and external deep links written against the previous ids keep landing on
   * this definition.
   */
  aliases?: string[]
}

/** A glossary definition with its derived canonical anchor id. */
export type GlossaryTerm = GlossaryTermDefinition & { id: string }

const DEFINITIONS: GlossaryTermDefinition[] = [
  {
    term: 'Series',
    def: 'One comic series you are tracking, read issue by issue.',
    aliases: ['thread'],
  },
  {
    term: 'Ready to read',
    def: 'Series that can be rolled right now, because nothing earlier in their reading order is waiting. The Roll page labels this count as "N in play".',
  },
  {
    term: 'Comics in this roll',
    def: 'The in-play series a roll picks from.',
    aliases: ['roll-pool'],
  },
  {
    term: 'Auto-adjust',
    def: 'Lets the die pick its own size to match how many series are in play. After you choose a die size by hand, the next rating or snooze moves the die on the ladder again.',
    aliases: ['ladder-mode'],
  },
  {
    term: 'Die size',
    def: 'Sets how many series the roll can pick from. Sizes run d2 (coin flip) → d4 → d6 → d8 → d10 → d12 → d20, and a larger die includes more of your in-play series. A readout like "d6 → d8" shows the step your die moves after a rating.',
    aliases: ['die-ladder'],
  },
  {
    term: 'Auto',
    def: 'Keeps the die size matched to your in-play series. "Reset Dice" on Roll puts the die back to d6 and clears your temporary snoozes.',
    aliases: ['autoladder'],
  },
  {
    term: 'Offset',
    def: 'Shifts your roll result up or down (e.g. +1 means result+1 is selected).',
  },
  {
    term: 'Snoozed',
    def: 'Temporarily excluded from rolling — won’t appear in this roll.',
  },
  {
    term: 'Pos',
    def: 'My Comics order shortcut. "Pos" sorts your series from first to last in My Comics.',
    aliases: ['position'],
  },
  {
    term: 'Reading mode',
    def: 'How Comic Pile shapes the roll for your mood. Bandwidth sets how demanding comics feel right now (Light, Balanced, Deep); intent sets what kind of pick sounds good (Balanced, Momentum, Familiar, Explore, Random).',
  },
  {
    term: 'Finished series',
    def: 'A series you have read to the end. Finished series stay out of My Comics until you add new issues — use the "Add back to My Comics" action to bring one back.',
  },
  {
    term: 'Read first',
    def: 'A hard “read this first” requirement. The next unread issue stays out of Roll while any unread read-first requirement remains. Source reading order is not a read-first requirement by itself.',
    aliases: ['prerequisite', 'dependency', 'dependency-rule'],
  },
  {
    term: 'Blocked',
    def: 'A comic with an unsatisfied read-first requirement stays out of the roll until that requirement is read. Roll is the authority for what can be selected; the product does not ask a second subsystem whether the selected item is ready.',
    aliases: ['readiness'],
  },
  {
    term: 'Crossover',
    def: 'A named group of comics or issues that share one story. Membership labels the group so its place in the reading order is easy to recognize across ComicPile — it does not create a reading block by itself.',
  },
  {
    term: 'Reading List',
    def: 'Your named reading project: ordered comics, a strict or loose reading mode, optional waits, read-first requirements, and exclusions. Read-first requirements already on the comics still apply. Progress comes from each comic’s read state everywhere it appears.',
    // Retired Reading Plan deep links land on the List that replaced it (#3678).
    aliases: ['reading-plan', 'continuity-plan', 'ordering-mode'],
  },
  {
    term: 'Reading Order',
    def: 'The saved sequence used to pick what you read. Issues join it as soon as everything before them has been read.',
  },
  {
    term: 'Read first builder',
    def: 'The editable surface for creating, viewing, and removing issue-level read-first rules. Access it from any My Comics card (Read first in the series actions menu) or from the read-first dialog inside an issue list.',
    aliases: ['dependency-builder'],
  },
  {
    term: 'Small sample',
    def: 'A confidence/context indicator shown when a creator has fewer than 5 rated comics — distinct comics you have rated, not read items or credited roles. Average ratings based on a small sample may be less representative; it is not a data-quality defect or a new rating-scoring formula.',
  },
]

/**
 * Canonical anchor id for a glossary term: lowercase, hyphen-separated, ASCII.
 */
export function slugifyGlossaryTerm(term: string): string {
  return term
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
}

/** Every glossary definition, keyed by its canonical term-derived anchor id. */
export const GLOSSARY_TERMS: GlossaryTerm[] = DEFINITIONS.map((definition) => ({
  ...definition,
  id: slugifyGlossaryTerm(definition.term),
}))

/**
 * Every anchor id a deep link may target: canonical ids plus the retired ids
 * kept resolvable for older links.
 */
export const GLOSSARY_ANCHORS: string[] = GLOSSARY_TERMS.flatMap((term) => [
  term.id,
  ...(term.aliases ?? []),
])
