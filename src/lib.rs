#![forbid(unsafe_code)]

pub fn preview(text: String) -> Result<String, atto_harness::Stop> {
    let mut model = atto_studio_models::Scripted(Some(text));
    let mut budget = 1;
    atto_harness::propose(&mut model, 1, 0, true, &mut budget, 4096)
        .map(|patch| patch.replacement)
}

#[test]
fn rejects_large_input() {
    assert_eq!(preview("x".repeat(4097)), Err(atto_harness::Stop::TooLarge));
}
