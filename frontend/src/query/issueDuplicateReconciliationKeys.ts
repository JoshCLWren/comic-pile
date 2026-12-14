/* issueDuplicateReconciliation query keys (#6897): kept beside queryKeys.ts so issueDuplicateReconciliation changes edit only this file. */

export const issueDuplicateReconciliationKeys = {
  all: ['issue-duplicate-reconciliation'] as const,
  detections: () => ['issue-duplicate-reconciliation', 'detections'] as const,
}