use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OccurrenceComparison {
    pub(crate) classification: &'static str,
    pub(crate) occurrence_status: &'static str,
    pub(crate) common: i32,
    pub(crate) list_only: i32,
    pub(crate) source_only: i32,
    pub(crate) repeated_list: i32,
    pub(crate) repeated_source: i32,
    pub(crate) unresolved_list: i32,
    pub(crate) unresolved_source: i32,
}

pub(super) fn occurrence_equal(left: &Option<String>, right: &Option<String>) -> bool {
    left.is_some() && left == right
}

/// Longest common ordered occurrence subsequence. `None` never matches, so an
/// unresolved identity cannot manufacture order agreement.
pub(super) fn occurrence_lcs_len(left: &[Option<String>], right: &[Option<String>]) -> usize {
    let mut prefix = 0;
    while prefix < left.len()
        && prefix < right.len()
        && occurrence_equal(&left[prefix], &right[prefix])
    {
        prefix += 1;
    }
    let mut left_end = left.len();
    let mut right_end = right.len();
    while left_end > prefix
        && right_end > prefix
        && occurrence_equal(&left[left_end - 1], &right[right_end - 1])
    {
        left_end -= 1;
        right_end -= 1;
    }
    let suffix = left.len() - left_end;
    let a = &left[prefix..left_end];
    let b = &right[prefix..right_end];
    if a.is_empty() || b.is_empty() {
        return prefix + suffix;
    }
    let mut previous = vec![0usize; b.len() + 1];
    let mut current = vec![0usize; b.len() + 1];
    for x in a {
        for (index, y) in b.iter().enumerate() {
            current[index + 1] = if occurrence_equal(x, y) {
                previous[index] + 1
            } else {
                previous[index + 1].max(current[index])
            };
        }
        std::mem::swap(&mut previous, &mut current);
        current.fill(0);
    }
    prefix + previous[b.len()] + suffix
}

pub(super) fn repeated_occurrences(occurrences: &[Option<String>]) -> i32 {
    let resolved: Vec<&String> = occurrences.iter().flatten().collect();
    let distinct: HashSet<&String> = resolved.iter().copied().collect();
    (resolved.len() - distinct.len()) as i32
}

pub(super) fn same_occurrence_multiset(left: &[Option<String>], right: &[Option<String>]) -> bool {
    let mut a: Vec<&String> = left.iter().flatten().collect();
    let mut b: Vec<&String> = right.iter().flatten().collect();
    a.sort();
    b.sort();
    a == b
}

/// Classify a list sequence against one source sequence. Exact requires every
/// occurrence to be resolved and the complete ordered sequences to be equal;
/// equal counts or equal title sets are never enough.
pub(crate) fn compare_occurrences(
    list: &[Option<String>],
    source: &[Option<String>],
) -> OccurrenceComparison {
    let unresolved_list = list.iter().filter(|item| item.is_none()).count() as i32;
    let unresolved_source = source.iter().filter(|item| item.is_none()).count() as i32;
    let common = occurrence_lcs_len(list, source) as i32;
    let exact = unresolved_list == 0 && unresolved_source == 0 && list == source;
    let multiset_equal =
        unresolved_list == 0 && unresolved_source == 0 && same_occurrence_multiset(list, source);
    let (classification, occurrence_status) = if unresolved_list > 0 || unresolved_source > 0 {
        ("incomplete", "incomplete")
    } else if exact {
        ("exact", "exact")
    } else if common == 0 {
        ("unrelated", "disjoint")
    } else if multiset_equal {
        ("adaptation", "reordered")
    } else {
        ("adaptation", "partial")
    };
    OccurrenceComparison {
        classification,
        occurrence_status,
        common,
        list_only: list.len() as i32 - common,
        source_only: source.len() as i32 - common,
        repeated_list: repeated_occurrences(list),
        repeated_source: repeated_occurrences(source),
        unresolved_list,
        unresolved_source,
    }
}
