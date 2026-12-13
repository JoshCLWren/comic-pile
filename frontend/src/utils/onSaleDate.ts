/**
 * Validate one reader-entered on-sale day.
 *
 * The native contract accepts only an exact `YYYY-MM-DD` calendar day (or
 * `null` to clear it). An empty input is valid and means "unknown". A browser
 * date input normally prevents anything else, but the value is still checked
 * here because tests, autofill and programmatic callers can supply text.
 */
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']

/**
 * Short human label for one exact on-sale day (`Dec 16`).
 *
 * The canonical value is already an exact `YYYY-MM-DD` day, so this is a pure
 * presentation transform: it never shifts the day through the browser's
 * timezone and returns malformed input unchanged rather than inventing a date.
 */
export function formatOnSaleDate(raw: string | null | undefined): string {
  if (!raw) return ''
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(raw)
  if (!match) return raw
  const month = Number(match[2])
  const day = Number(match[3])
  if (month < 1 || month > 12 || day < 1 || day > 31) return raw
  return `${MONTHS[month - 1]} ${day}`
}

export function onSaleDateInputError(raw: string): string | null {
  const value = raw.trim()
  if (value === '') return null
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value)
  if (!match) {
    return 'Enter the on-sale date as YYYY-MM-DD, or leave it empty.'
  }
  const year = Number(match[1])
  const month = Number(match[2])
  const day = Number(match[3])
  const parsed = new Date(Date.UTC(year, month - 1, day))
  if (
    parsed.getUTCFullYear() !== year ||
    parsed.getUTCMonth() !== month - 1 ||
    parsed.getUTCDate() !== day
  ) {
    return 'That on-sale date does not exist. Choose a real calendar day.'
  }
  return null
}
