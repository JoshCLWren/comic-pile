import type { Tag } from '../../services/api-tags'

/**
 * Tag color dot. Sized to match the tag-color dots used elsewhere in the
 * reading surfaces (h-2.5 w-2.5) so the tag's identity color stays scannable
 * next to the bold name (issue #3393).
 */
function ColorDot({ color, label }: { color: string; label: string }) {
  return (
    <span
      aria-hidden="true"
      title={label}
      className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
      style={{ backgroundColor: color }}
    />
  )
}

/**
 * Tag identity inside a chip: color dot plus name.
 *
 * When the hosting surface offers a details view the identity becomes a real
 * button, while any remove affordance stays a sibling control so the two
 * actions never nest.
 */
export function ChipIdentity({
  tag,
  name,
  onTagClick,
}: {
  tag: Tag
  name: string
  onTagClick?: (tag: Tag) => void
}) {
  const dot = <ColorDot color={tag.color} label={name} />
  const label = <span className="min-w-0 truncate">{name}</span>
  if (!onTagClick) {
    return (
      <>
        {dot}
        {label}
      </>
    )
  }
  return (
    <button
      type="button"
      onClick={() => onTagClick(tag)}
      title={`View details for ${name}`}
      aria-label={`View details for tag ${name}`}
      className="inline-flex min-w-0 items-center gap-1.5 rounded-sm text-left transition-colors hover:text-[var(--theme-comic-accent)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
    >
      {dot}
      {label}
    </button>
  )
}
