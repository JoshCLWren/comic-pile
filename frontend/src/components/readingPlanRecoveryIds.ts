/**
 * Recovery steps arrive from the owner-scoped preview with a canonical issue
 * id. A malformed placeholder must not become a card target: the label is split
 * for display only and never turned into an inferred owned issue (issue #5904).
 */
export function canonicalRecoveryIssueId(id: number | null | undefined): number | null {
  return id != null && Number.isInteger(id) && id > 0 ? id : null
}
