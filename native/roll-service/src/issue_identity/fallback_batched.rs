let canonical = {
    let mut all_issues = issues.clone();
    all_issues.sort_by(|a, b| a.0.cmp(&b.0));
    all_issues.first().map(|row| row.id).unwrap_or(issues[0].id)
};