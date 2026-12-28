#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_issue_7919_fixture() {
        assert_eq!(ISSUE_7919.position, 122);
        assert_eq!(ISSUE_7919.series_name, "Batman Eternal");
        assert_eq!(ISSUE_7919.issue_number, 45);
        assert_eq!(ISSUE_7919.volume_year, 2014);
        assert_eq!(ISSUE_7919.publication_year, 2015);
        assert_eq!(ISSUE_7919.series_id, "72915");
        assert_eq!(ISSUE_7919.issue_id, 479199);
    }
}