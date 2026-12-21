use crate::releases::decode_release_escapes;

#[test]
fn escape_decoding_matches_python() {
    assert_eq!(
        decode_release_escapes(r"GitHub links added to What\u0027s New page"),
        "GitHub links added to What's New page"
    );
    assert_eq!(
        decode_release_escapes(r"The Roll page\'s rating view"),
        "The Roll page's rating view"
    );
}
