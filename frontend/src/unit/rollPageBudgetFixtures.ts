/** Minimal persisted-cycle graph the detailed diagnostic read returns. */
export const rollCycleGraph = {
  status: 'cycle' as const,
  cycles: [{ message: 'Reading constraint cycle: 142 -> 130', edges: [] }],
  cyclic_issue_ids: [],
  affected_lists: [],
  affected_threads: [],
  repairs: [],
  unresolved_reference_count: 0,
  frontier_audit: null,
}
