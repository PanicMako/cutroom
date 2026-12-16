use unicode_segmentation::UnicodeSegmentation;

/// Fit a schema's Unicode scalar limit without cutting a grapheme cluster.
pub fn bounded_text(text: &str, limit: usize) -> &str {
    let mut chars = 0;
    for (index, cluster) in text.grapheme_indices(true) {
        chars += cluster.chars().count();
        if chars > limit {
            return &text[..index];
        }
    }
    text
}

/// A short spoken phrase is easier to read during the opening animation.
/// Leave the full wording on the timed caption track.
pub(crate) fn spoken_title(text: &str) -> &str {
    let text = text.trim();
    let phrase = text
        .split([',', '،', '।', '॥', '。', '，', '—'])
        .next()
        .unwrap_or(text)
        .trim();
    let text = if phrase.split_whitespace().count() >= 2 {
        phrase
    } else {
        text
    };
    let trimmed = bounded_text(text, 48);
    let mut end = 0;
    for (i, _) in text.match_indices(char::is_whitespace).take(6) {
        if i > trimmed.len() {
            break;
        }
        end = i;
    }
    if end > 0 && (trimmed.len() < text.len() || text.split_whitespace().nth(6).is_some()) {
        text[..end].trim_end()
    } else {
        trimmed.trim_end()
    }
}

#[test]
fn cluster_safe_limits_and_short_spoken_titles() {
    assert_eq!(bounded_text("एक की बात", 4), "एक ");
    assert_eq!(bounded_text("একটি দিন", 3), "এক");
    assert_eq!(bounded_text("Meet 👩🏽‍💻 today", 7), "Meet ");
    assert_eq!(spoken_title("नमस्ते दोस्तों, आज हम मुंबई जाएंगे।"), "नमस्ते दोस्तों");
    assert_eq!(
        spoken_title("A very long spoken introduction with many more words"),
        "A very long spoken introduction with"
    );
    assert_eq!(spoken_title("Take a look!"), "Take a look!");
}
