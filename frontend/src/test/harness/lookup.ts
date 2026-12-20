export function expectDefined<T>(value: T | null | undefined, message?: string): T {
  if (value === null || value === undefined) {
    throw new Error(message ?? 'Expected value to be defined')
  }
  return value
}

export function findByTitle<T extends { title: string }>(items: readonly T[], title: string): T {
  return expectDefined(items.find((item) => item.title === title), `Expected item with title ${title}`)
}

export function findByIssueNumber<T extends { issue_number: string; id: number }>(
  items: readonly T[],
  issueNumber: string,
): T {
  return expectDefined(
    items.find((item) => item.issue_number === issueNumber),
    `Expected item with issue_number ${issueNumber}`,
  )
}
