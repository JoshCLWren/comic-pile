/** Shared affinity transport fixture for suites rendering the Roll identity surface (#7023). */
export function affinityInsufficientHistory(issueId: number) {
  return {
    issue_id: issueId,
    status: 'insufficient_history',
    estimate: null,
    personal_mean: null,
    model: 'fallback_equal_namespaces',
    single_namespace: null,
    history_rows: 0,
    ignored_rows: 0,
    matching_evidence_issues: 0,
    known_feature_count: 0,
    target_feature_count: 0,
    coverage: 0,
    matched_display_labels: [],
    coefficients: [],
    contributions: [],
    backtest: {
      status: 'insufficient_history',
      model: 'fallback_equal_namespaces',
      single_namespace: null,
      validation_mae: null,
      validation_rmse: null,
      test_mae: null,
      test_rmse: null,
      train_rows: 0,
      validation_rows: 0,
      test_rows: 0,
      usable_rows: 0,
    },
  }
}
