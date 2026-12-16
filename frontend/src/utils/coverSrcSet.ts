import { isSafeCoverUrl } from './coverImageSource'

const ASCII_SPACE = /[\t\n\f\r ]/

/** Filter URL tokens without treating commas inside a URL as separators.
 * srcset consumes a non-space URL token, strips trailing delimiter commas,
 * then reads descriptors through the next top-level comma.
 */
export function safeCoverSrcSet(input: string | undefined): string | undefined {
  if (!input) return input
  const candidates: string[] = []
  let cursor = 0
  while (cursor < input.length) {
    while (cursor < input.length && (input[cursor] === ',' || ASCII_SPACE.test(input.charAt(cursor)))) cursor++
    if (cursor === input.length) break

    const start = cursor
    while (cursor < input.length && !ASCII_SPACE.test(input.charAt(cursor))) cursor++
    const urlToken = input.slice(start, cursor)
    let urlEnd = urlToken.length
    while (urlToken.charAt(urlEnd - 1) === ',') urlEnd--
    const url = urlToken.slice(0, urlEnd)
    if (urlEnd !== urlToken.length) {
      if (isSafeCoverUrl(url)) candidates.push(url)
      continue
    }

    let depth = 0
    while (cursor < input.length) {
      const next = input[cursor]
      if (next === ',' && depth === 0) break
      if (next === '(') depth++
      if (next === ')' && depth > 0) depth--
      cursor++
    }
    if (isSafeCoverUrl(url)) candidates.push(input.slice(start, cursor).trimEnd())
  }
  return candidates.length > 0 ? candidates.join(', ') : undefined
}
