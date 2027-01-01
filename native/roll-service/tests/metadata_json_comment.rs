#[test]
fn metadata_json_comment_required() {
    let src_dir = std::path::Path::new("native/roll-service/src");
    let mut violations = Vec::new();

    for entry in src_dir.read_dir().expect("Failed to read src dir") {
        let path = entry.path();
        if path.extension().and_then(|s| s.map(|s| s.to_str().unwrap())) != Some("rs") {
            continue;
        }
        let file = std::fs::File::open(&path).expect("Failed to open file");
        let reader = std::io::BufReader::new(file);
        let mut lines = Vec::new();
        for line_res in reader.lines() {
            let line = line_res.expect("Failed to read line");
            lines.push(line);
        }

        for i in 0..lines.len() {
            let line = &lines[i];
            if line.contains("metadata_json") {
                let has_comment = line.contains("// metadata-json-archive-read:") 
                    || (i > 0 && lines[i - 1].contains("// metadata-json-archive-read:"));
                if !has_comment {
                    violations.push(format!("File {}: line {} missing // metadata-json-archive-read comment", path.display(), i + 1));
                }
            }
        }
    }

    assert!(violations.is_empty(), "{violations:#?}");
}