/**
 * Strip local-mirror filesystem paths from CBL source identity shown to readers.
 *
 * Production historically stored `/mnt/bigdata/CBL-ReadingLists` as the source
 * repository. That path must not appear on `/cbl-sources` or plan pages.
 */

const MIRROR_NAME = 'CBL-ReadingLists'
const PUBLIC_REPOSITORY = 'JoshCLWren/CBL-ReadingLists'
const CUSTOM_SOURCE_REFERENCE = /^custom-cbl:/i

function normalizedPath(value: string): string {
  return value.trim().replace(/\\/g, '/')
}

/** Separate recognized catalog metadata without discarding authored volume or order variants. */
function catalogTitleParts(value: string) {
  const context: string[] = []
  const title = value.replace(/^(?:\[(?:DC|Marvel|Image|Dark Horse|IDW|BOOM!|\d{4}(?:[-–]\d{4})?)\]\s*)+/i, (tags) => {
    for (const tag of tags.trim().split(/\]\s*\[/)) {
      context.push(tag.replace(/^\[|\]$/g, '').replace(/^(\d{4})-(\d{4})$/, '$1–$2'))
    }
    return ''
  }).trim()
  // This subtitle is known. Other underscores are not reliable punctuation.
  return {
    title: title.replace(/^Supergirl_ Woman of Tomorrow\b/, 'Supergirl: Woman of Tomorrow'),
    context: context.join(' · '),
  }
}

/**
 * One display rule for a recognized catalog title: sanitized visible title plus
 * context that belongs to that title.
 *
 * A filesystem location or `custom-cbl:` reference never returns its raw value;
 * it uses the sanitized display or the supplied fallback. A tags-only name has
 * no title of its own, so it keeps the fallback and gets no context.
 */
function catalogTitle(value: string, fallback: string) {
  const supplied = value.trim()
  const readable =
    supplied && !CUSTOM_SOURCE_REFERENCE.test(supplied) && !isFilesystemSourceLocation(supplied)
      ? supplied.replace(/\.cbl$/i, '').trim()
      : ''
  const title = displayCblSourceTitle(value, '') ?? fallback
  if (!readable) return { title, context: '' }
  const parts = catalogTitleParts(readable)
  return {
    title,
    context: parts.title && parts.title === title ? parts.context : '',
  }
}

/** Raw file name of a stored CBL path: directory and `.cbl` removed, no rewrite. */
function sourceFileName(sourcePath: string): string {
  const normalized = normalizedPath(sourcePath).replace(/\.cbl$/i, '')
  const lastSlashIndex = normalized.lastIndexOf('/')
  return lastSlashIndex >= 0 ? normalized.slice(lastSlashIndex + 1) : normalized
}

export function ownedListTitle(list: { name: string; catalog_name?: string | null }) {
  if (list.catalog_name !== list.name) {
    return { title: displayReadingListName(list.name) ?? 'Reading List', context: '' }
  }
  return catalogTitle(list.name, 'Reading List')
}

/**
 * Display title and recognized catalog context for one shared CBL source list.
 *
 * Context is returned only when the supplied catalog name produced the visible
 * title, so a fallback file name never borrows another title's tags.
 */
export function catalogSourceTitle(name: string | null | undefined, sourcePath: string) {
  const supplied = name?.trim()
  const readable =
    supplied && !CUSTOM_SOURCE_REFERENCE.test(supplied) && !isFilesystemSourceLocation(supplied)
      ? supplied.replace(/\.cbl$/i, '').trim()
      : ''
  const title = displayCblSourceTitle(name, sourcePath) ?? ''
  if (!readable) return { title, context: '' }
  const parts = catalogTitleParts(readable)
  return {
    title,
    context: parts.title && parts.title === title ? parts.context : '',
  }
}

/**
 * Display title and recognized catalog context for one shared Reading List
 * definition.
 *
 * A definition is catalog-sourced only while its name still matches the file
 * name of its CBL source. A renamed or personal name is reader-given text and
 * stays verbatim.
 */
export function sharedDefinitionTitle(definition: {
  name: string
  source_path?: string | null
}) {
  const fileName = definition.source_path ? sourceFileName(definition.source_path) : ''
  if (!fileName || fileName !== definition.name) {
    // Renamed and personal names stay verbatim, but stored references and
    // host filesystem locations are not names and never show raw.
    return {
      title: displayReadingListName(definition.name) ?? 'Shared Reading List',
      context: '',
    }
  }
  return catalogTitle(definition.name, 'Shared Reading List')
}

export function readerDescription(description: string | null | undefined) {
  if (!description?.trim() || /^Preserved from existing Reading Plan \d+; owned issue references only(?:[.;,…\s]|$)/.test(description)) return null
  return description
}

/**
 * Extract a reader-friendly source name from the full source path.
 *
 * The source path may include directories and the .cbl extension.
 * This function strips those to show just the name.
 *
 * @param sourcePath - The full CBL source path.
 * @returns A reader-friendly name without the .cbl extension.
 *
 * @example
 * displayCblSourceName('Marvel/Events/CBH/[Marvel] [2024-2026] The New Marvel Ultimate Universe 2.0 (CBH).cbl')
 * // returns 'The New Marvel Ultimate Universe 2.0 (CBH)'
 */
export function displayCblSourceName(sourcePath: string): string | null {
  const normalized = normalizedPath(sourcePath)
  if (!normalized) return null
  if (CUSTOM_SOURCE_REFERENCE.test(normalized)) return 'Custom Reading List'

  // Remove the .cbl extension if present
  let name = normalized.replace(/\.cbl$/, '')

  // If the path starts with a directory and the name is just the filename
  // (after stripping .cbl), extract just the filename
  const lastSlashIndex = name.lastIndexOf('/')
  if (lastSlashIndex >= 0) {
    name = name.slice(lastSlashIndex + 1)
  }

  if (!name || name === MIRROR_NAME) return null

  name = catalogTitleParts(name).title

  if (!name) return null

  return name
}

/**
 * Return the reader-friendly title for a CBL source list.
 *
 * The supplied list title wins whenever it is readable, because it carries the
 * reading-order name the CBL file declares rather than a filename. Leading
 * metadata tags (`[Marvel] [2024-2026]`) and a trailing `.cbl` extension are
 * removed so the default view never shows file-path noise. The stored source
 * path is only a fallback for sources that declare no readable title.
 *
 * @param name - The supplied list title, when the source declares one.
 * @param sourcePath - The stored CBL source path.
 * @returns A reader-friendly title, or null when nothing readable remains.
 *
 * @example
 * displayCblSourceTitle(
 *   '[Marvel] [2024-2026] The New Marvel Ultimate Universe 2.0 (CBH)',
 *   'Marvel/Events/CBH/[Marvel] [2024-2026] The New Marvel Ultimate Universe 2.0 (CBH).cbl',
 * )
 * // returns 'The New Marvel Ultimate Universe 2.0 (CBH)'
 */
export function displayCblSourceTitle(
  name: string | null | undefined,
  sourcePath: string,
): string | null {
  const supplied = name?.trim()
  if (supplied && CUSTOM_SOURCE_REFERENCE.test(supplied)) {
    return displayCblSourceName(sourcePath) ?? 'Custom Reading List'
  }
  if (supplied && isFilesystemSourceLocation(supplied)) {
    return displayCblSourceName(supplied) ?? displayCblSourceName(sourcePath)
  }
  if (supplied) {
    const { title } = catalogTitleParts(supplied.replace(/\.cbl$/i, '').trim())
    if (title) return title
  }
  return displayCblSourceName(sourcePath)
}

/**
 * Return whether a stored source location looks like a local filesystem path.
 *
 * @param value - Repository or source path from the CBL API.
 * @returns True when `value` is an absolute or `/mnt/` path.
 */
export function isFilesystemSourceLocation(value: string): boolean {
  const normalized = normalizedPath(value)
  return (
    /^[a-z]:\//i.test(normalized) ||
    normalized.startsWith('/') ||
    normalized.startsWith('file:') ||
    normalized.startsWith('mnt/') ||
    normalized.includes('/mnt/')
  )
}

/**
 * Return a reader-safe repository name, or null when nothing public remains.
 *
 * @param repository - Stored repository or local mirror path.
 * @returns A GitHub-style repository, the original non-path value, or null.
 */
export function displayCblRepository(repository: string): string | null {
  const trimmed = repository.trim()
  if (!trimmed || CUSTOM_SOURCE_REFERENCE.test(trimmed)) return null
  if (!isFilesystemSourceLocation(trimmed)) return trimmed
  const normalized = normalizedPath(trimmed)
  if (normalized.endsWith(MIRROR_NAME) || normalized.includes(`/${MIRROR_NAME}`)) {
    return PUBLIC_REPOSITORY
  }
  return null
}

/**
 * Return a reader-safe source path without server directory prefixes.
 *
 * @param sourcePath - Stored CBL source path.
 * @returns A relative path or filename, or null when the path would leak a host directory.
 */
export function displayCblSourcePath(sourcePath: string): string | null {
  const normalized = normalizedPath(sourcePath)
  if (!normalized || CUSTOM_SOURCE_REFERENCE.test(normalized)) return null
  // The mirror directory on its own is a server folder name, not a source file.
  if (normalized === MIRROR_NAME) return null
  const marker = `${MIRROR_NAME}/`
  const markerIndex = normalized.indexOf(marker)
  if (markerIndex >= 0) {
    return normalized.slice(markerIndex + marker.length) || null
  }
  if (isFilesystemSourceLocation(normalized)) {
    const fileName = normalized.split('/').pop() ?? ''
    if (!fileName.includes('.')) return null
    return fileName.replace(/\.cbl$/, '') || null
  }
  return normalized
}

/**
 * Return a reader-safe label for an owned Reading List name.
 *
 * Reading List names are chosen by the reader, so bracketed prefixes such as
 * `[DC] Crisis` are part of the name and must not be treated as CBL filename
 * metadata. Stored references and host filesystem locations are not names and
 * are still hidden.
 *
 * @param name - The owned Reading List name, when the reader has one.
 * @param sourcePath - Retained source reference used only as a safe fallback.
 * @returns The reader's name verbatim, a reader-safe fallback, or null.
 *
 * @example
 * displayReadingListName('[DC] Crisis', 'custom-cbl:42')
 * // returns '[DC] Crisis'
 * displayReadingListName('custom-cbl:42', 'custom-cbl:42')
 * // returns 'Custom Reading List'
 */
export function displayReadingListName(
  name: string | null | undefined,
  sourcePath?: string | null,
): string | null {
  const supplied = name?.trim()
  if (
    supplied &&
    !CUSTOM_SOURCE_REFERENCE.test(supplied) &&
    !isFilesystemSourceLocation(supplied)
  ) {
    return supplied
  }
  return displayCblSourceTitle(null, sourcePath ?? supplied ?? '')
}
