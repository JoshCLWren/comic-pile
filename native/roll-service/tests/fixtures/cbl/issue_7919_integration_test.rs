#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    #[test]
    fn test_issue_7919_migration() {
        // Arrange
        let fixture_path = Path::new("fixtures/cbl/issue_7919.rs");
        let fixture_content = fs::read_to_string(fixture_path).expect("Failed to read fixture file");

        // Act
        let fixture: Issue = serde_json::from_str(&fixture_content).expect("Failed to parse fixture");

        // Assert
        assert_eq!(ISSUE_7919.position, 122);
        assert_eq!(ISSUE_7919.series_name, "Batman Eternal");
        assert_eq!(ISSUE_7919.issue_number, 45);
        assert_eq!(ISSUE_7919.volume_year, 2014);
        assert_eq!(ISSUE_7919.publication_year, 2015);
        assert_eq!(ISSUE_7919.series_id, "72915");
        assert_eq!(ISSUE_7919.issue_id, 479199);
    }
}