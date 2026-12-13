/**
 * Validate one reader-entered on-sale day.
 *
 * The native contract accepts only an exact `YYYY-MM-DD` calendar day (or
 * `null` to clear it). An empty input is valid and means "unknown". A browser
 * date input normally prevents anything else, but the value is still checked
 * here because tests, autofill and programmatic callers can supply text.
 */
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
