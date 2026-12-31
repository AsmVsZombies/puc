//! Every embedded doc must stay within the token budget of one LLM resource read.

use std::path::Path;

const BUDGET: usize = 5000;

#[test]
fn docs_fit_token_budget() {
    let bpe = tiktoken_rs::o200k_base().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("doc");
    let mut counts: Vec<(String, usize)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .map(|p| {
            // Count the committed (LF) text regardless of the checkout's line endings.
            let text = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, bpe.encode_with_special_tokens(&text).len())
        })
        .collect();
    counts.sort();
    assert!(!counts.is_empty(), "no docs found in {}", dir.display());
    eprintln!("o200k_base tokens: {counts:?}");
    assert!(
        counts.iter().all(|&(_, n)| n <= BUDGET),
        "o200k_base token counts over {BUDGET}: {counts:?}"
    );
}
