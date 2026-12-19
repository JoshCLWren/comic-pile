#[test]
fn dependency_closure_computes_transitive_closure_correctly() {
    let mut selected = BTreeSet::new();
    selected.insert(1);
    selected.insert(2);
    
    let prerequisites = vec![
        (1, 3),
        (3, 4),
        (4, 5),
        (2, 6),
    ];
    
    let closure = dependency_closure(&selected, &prerequisites);
    
    // Expected closure: {1, 2, 3, 4, 5, 6}
    assert!(closure.contains(&1));
    assert!(closure.contains(&2));
    assert!(closure.contains(&3));
    assert!(closure.contains(&4));
    assert!(closure.contains(&5));
    assert!(closure.contains(&6));
    assert_eq!(closure.len(), 6);
    
    // Verify that all transitive dependencies are included
    assert!(closure.contains(&3));  // 1 -> 3
    assert!(closure.contains(&4));  // 1 -> 3 -> 4
    assert!(closure.contains(&5));  // 1 -> 3 -> 4 -> 5
    assert!(closure.contains(&6));  // 2 -> 6
}