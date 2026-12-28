#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub position: u32,
    pub series_name: String,
    pub issue_number: u32,
    pub volume_year: u32,
    pub publication_year: u32,
    pub series_id: String,
    pub issue_id: u32,
}

pub const ISSUE_7919: Issue = Issue {
    position: 122,
    series_name: "Batman Eternal".to_string(),
    issue_number: 45,
    volume_year: 2014,
    publication_year: 2015,
    series_id: "72915".to_string(),
    issue_id: 479199,
};