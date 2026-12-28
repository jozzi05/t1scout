//! HTML-sanitise markup-bearing string leaves (ADR 0006 §3 step 2, v1-query-102, v3-common-013).
//!
//! Nightscout (`lib/server/purifier.js`) passes a string to the sanitiser only when it matches
//! `/<[!/?A-Za-z]/`, then keeps the original when HTML-decoded texts are equal. `settings` and
//! migration skip this step. The markup budget is 65 536 UTF-16 units **per request body**.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ammonia::{Builder, UrlRelative};
use serde_json::Value;

use super::caps::CapError;

/// Markup-bearing text charged per request body, in UTF-16 code units (JavaScript `.length`).
pub(crate) const MAX_MARKUP_UTF16: usize = 64 * 1024;

/// Remaining markup budget for one request body. Create with [`MarkupBudget::per_request`] and pass
/// the same value through every [`purify_document`] of that body.
#[derive(Debug)]
pub(crate) struct MarkupBudget {
    remaining: usize,
}

impl MarkupBudget {
    pub(crate) fn per_request() -> Self {
        Self {
            remaining: MAX_MARKUP_UTF16,
        }
    }

    fn charge(&mut self, units: usize) -> Result<(), CapError> {
        if units > self.remaining {
            return Err(CapError::MarkupTooLong);
        }
        self.remaining -= units;
        Ok(())
    }
}

/// sanitize-html 2.17.5 default allow-list plus Nightscout's `img`.
const ALLOWED_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "footer",
    "header",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hgroup",
    "main",
    "nav",
    "section",
    "blockquote",
    "dd",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "hr",
    "li",
    "menu",
    "ol",
    "p",
    "pre",
    "ul",
    "a",
    "abbr",
    "b",
    "bdi",
    "bdo",
    "br",
    "cite",
    "code",
    "data",
    "dfn",
    "em",
    "i",
    "kbd",
    "mark",
    "q",
    "rb",
    "rp",
    "rt",
    "rtc",
    "ruby",
    "s",
    "samp",
    "small",
    "span",
    "strong",
    "sub",
    "sup",
    "time",
    "u",
    "var",
    "wbr",
    "caption",
    "col",
    "colgroup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "img",
];

static SANITISER: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let mut tag_attributes = HashMap::new();
    tag_attributes.insert("a", HashSet::from(["href", "name", "target"]));
    tag_attributes.insert(
        "img",
        HashSet::from([
            "src", "srcset", "alt", "title", "width", "height", "loading",
        ]),
    );
    let mut builder = Builder::empty();
    builder
        .tags(ALLOWED_TAGS.iter().copied().collect())
        .tag_attributes(tag_attributes)
        .generic_attributes(HashSet::new())
        .url_schemes(HashSet::from(["http", "https", "ftp", "mailto", "tel"]))
        .url_relative(UrlRelative::PassThrough)
        .link_rel(None)
        .clean_content_tags(HashSet::from([
            "script", "style", "textarea", "option", "xmp",
        ]))
        .strip_comments(true);
    builder
});

/// Nightscout `POSSIBLE_HTML_MARKUP`: `<` followed by an ASCII letter, `!`, `/` or `?`.
fn has_markup(s: &str) -> bool {
    s.as_bytes()
        .windows(2)
        .any(|w| matches!(w, [b'<', b'!' | b'/' | b'?' | b'A'..=b'Z' | b'a'..=b'z']))
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Sanitise one markup-bearing string and apply Nightscout's keep-rule.
fn clean_keep(s: &str) -> String {
    let clean = SANITISER.clean(s).to_string();
    if htmlize::unescape(&clean) != htmlize::unescape(s) {
        clean
    } else {
        s.to_owned()
    }
}

fn purify_markup(s: &str, budget: &mut MarkupBudget) -> Result<String, CapError> {
    budget.charge(utf16_len(s))?;
    Ok(clean_keep(s))
}

/// Walk string leaves of `doc` and sanitise those that look like markup. Root scalars have no
/// string leaves. Caps (`check_document`) must already have passed on write paths.
pub(crate) fn purify_document(doc: &mut Value, budget: &mut MarkupBudget) -> Result<(), CapError> {
    if !doc.is_object() && !doc.is_array() {
        return Ok(());
    }
    let mut stack = vec![doc];
    while let Some(value) = stack.pop() {
        match value {
            Value::String(text) => {
                if has_markup(text) {
                    *text = purify_markup(text, budget)?;
                }
            }
            Value::Object(map) => stack.extend(map.values_mut()),
            Value::Array(items) => stack.extend(items.iter_mut()),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn purified(input: &str) -> String {
        let mut doc = json!({ "v": input });
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("purify");
        doc.get("v")
            .and_then(Value::as_str)
            .expect("string leaf")
            .to_owned()
    }

    fn markup_of_utf16(units: usize) -> String {
        // `<b>` is 3 UTF-16 units; the rest are ASCII `x`.
        assert!(units >= 3);
        format!("<b>{}", "x".repeat(units - 3))
    }

    fn tag_span_has_on_handler(html: &str) -> bool {
        html.split('<').skip(1).any(|after_lt| {
            let span = after_lt
                .split('>')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            span.split_ascii_whitespace().skip(1).any(|token| {
                token
                    .strip_prefix("on")
                    .and_then(|rest| rest.split_once('='))
                    .is_some_and(|(name, _)| {
                        !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase())
                    })
            })
        })
    }

    fn assert_hostile_safe(output: &str) {
        let lower = output.to_ascii_lowercase();
        for needle in ["<script", "<style", "<iframe", "<svg", "<math"] {
            assert!(!lower.contains(needle), "{output} contains {needle}");
        }
        for scheme in ["javascript:", "data:"] {
            assert!(!lower.contains(scheme), "{output} contains {scheme}");
        }
        assert!(
            !tag_span_has_on_handler(output),
            "{output} has an on* handler"
        );
    }

    #[test]
    fn plain_ampersand_unchanged() {
        assert_eq!(purified("a & b"), "a & b");
    }

    #[test]
    fn plain_less_than_unchanged() {
        assert_eq!(purified("5 < 7"), "5 < 7");
    }

    #[test]
    fn heart_unchanged() {
        assert_eq!(purified("<3"), "<3");
    }

    #[test]
    fn lone_lt_unchanged() {
        assert_eq!(purified("<"), "<");
    }

    #[test]
    fn entity_without_markup_unchanged() {
        assert_eq!(purified("&amp;"), "&amp;");
    }

    #[test]
    fn quoted_number_unchanged() {
        assert_eq!(purified("\"120\""), "\"120\"");
    }

    #[test]
    fn bold_kept_when_decoded_equal() {
        assert_eq!(purified("<b>x</b>"), "<b>x</b>");
    }

    #[test]
    fn amp_inside_markup_keeps_original_when_decoded_equal() {
        assert_eq!(purified("A&B <b>bold</b>"), "A&B <b>bold</b>");
    }

    #[test]
    fn legacy_entity_kept_as_sent() {
        assert_eq!(purified("<b>&amp</b>"), "<b>&amp</b>");
    }

    #[test]
    fn unclosed_bold_rewritten() {
        assert_eq!(purified("<b>x"), "<b>x</b>");
    }

    #[test]
    fn img_onerror_stripped() {
        // KD-80: ammonia serialises the void tag without ` />`.
        let got = purified("<img src=x onerror=alert(1)>");
        assert_eq!(got, "<img src=\"x\">");
        assert!(!got.contains("onerror"));
    }

    #[test]
    fn script_content_dropped() {
        assert_eq!(purified("<script>alert(1)</script>safe"), "safe");
    }

    #[test]
    fn javascript_href_stripped() {
        assert_eq!(
            purified("<a href=\"javascript:alert(1)\">open</a>"),
            "<a>open</a>"
        );
    }

    #[test]
    fn disallowed_tag_keeps_text() {
        assert_eq!(purified("<foo>text</foo>"), "text");
    }

    #[test]
    fn nested_disallowed_tags_keep_text() {
        assert_eq!(purified("<foo><bar>text</bar></foo>"), "text");
    }

    #[test]
    fn textarea_content_dropped() {
        assert_eq!(purified("<textarea>x</textarea>"), "");
    }

    #[test]
    fn comment_dropped() {
        assert_eq!(purified("<!-- c -->"), "");
    }

    #[test]
    fn comment_inside_allowed_tag_dropped() {
        assert_eq!(purified("<b><!-- c -->x</b>"), "<b>x</b>");
    }

    #[test]
    fn title_on_p_dropped() {
        assert_eq!(purified("<p title=\"q\">x</p>"), "<p>x</p>");
    }

    #[test]
    fn keys_unchanged() {
        let mut doc = json!({ "A&B": "Fish & Chips" });
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("purify");
        assert_eq!(doc, json!({ "A&B": "Fish & Chips" }));
    }

    #[test]
    fn nested_object_and_array_leaves() {
        let mut doc = json!({
            "nested": { "html": "<script>x</script>safe" },
            "list": ["<foo>text</foo>", 5]
        });
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("purify");
        assert_eq!(
            doc,
            json!({
                "nested": { "html": "safe" },
                "list": ["text", 5]
            })
        );
    }

    #[test]
    fn plain_1mib_ampersand_passes() {
        let input = "&".repeat(1 << 20);
        let mut doc = json!({ "v": input });
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("plain");
        assert_eq!(doc["v"], json!("&".repeat(1 << 20)));
    }

    #[test]
    fn markup_budget_exactly_65536_passes() {
        let input = markup_of_utf16(65_536);
        assert_eq!(utf16_len(&input), 65_536);
        let mut doc = json!({ "v": input });
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("exactly 65536");
    }

    #[test]
    fn markup_budget_65537_fails() {
        let input = markup_of_utf16(65_537);
        let mut doc = json!({ "v": input });
        assert_eq!(
            purify_document(&mut doc, &mut MarkupBudget::per_request()),
            Err(CapError::MarkupTooLong)
        );
    }

    #[test]
    fn markup_budget_utf16_counts_surrogate_pair() {
        // U+1F600 is one `char` and two UTF-16 units. `<b>` + 32 767 emoji = 65 537 UTF-16 units.
        let input = format!("<b>{}", "😀".repeat(32_767));
        assert_eq!(utf16_len(&input), 65_537);
        assert!(input.chars().count() < 65_537);
        let mut doc = json!({ "v": input });
        assert_eq!(
            purify_document(&mut doc, &mut MarkupBudget::per_request()),
            Err(CapError::MarkupTooLong)
        );
    }

    #[test]
    fn two_32kib_markup_strings_fail() {
        let field = format!("<b>{}", "x".repeat(32 * 1024));
        let mut doc = json!({ "a": field, "b": field });
        assert_eq!(
            purify_document(&mut doc, &mut MarkupBudget::per_request()),
            Err(CapError::MarkupTooLong)
        );
    }

    #[test]
    fn plain_long_string_does_not_charge_budget() {
        let mut doc = json!({ "plain": "&".repeat(1 << 20), "html": "<b>x</b>" });
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("plain skipped");
        assert_eq!(doc["html"], json!("<b>x</b>"));
    }

    #[test]
    fn markup_budget_per_request_spans_documents() {
        let field = format!("<b>{}", "x".repeat(40 * 1024));
        let mut budget = MarkupBudget::per_request();
        let mut first = json!({ "v": field });
        purify_document(&mut first, &mut budget).expect("first document");
        let mut second = json!({ "v": field });
        assert_eq!(
            purify_document(&mut second, &mut budget),
            Err(CapError::MarkupTooLong)
        );
    }

    #[test]
    fn markup_budget_exactly_65536_across_documents_passes() {
        let mut budget = MarkupBudget::per_request();
        let mut first = json!({ "v": markup_of_utf16(32_768) });
        let mut second = json!({ "v": markup_of_utf16(32_768) });
        purify_document(&mut first, &mut budget).expect("first");
        purify_document(&mut second, &mut budget).expect("sum 65536");
    }

    #[test]
    fn purify_twice_equals_once() {
        let mut doc = json!({ "v": "<b>x<script>alert(1)</script>" });
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("once");
        let once = doc.clone();
        purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("twice");
        assert_eq!(doc, once);
    }

    #[test]
    fn markup_too_long_message_omits_value() {
        let secret = format!("<b>{}", "secret-markup-xyz".repeat(4_000));
        let mut doc = json!({ "v": secret });
        let err = purify_document(&mut doc, &mut MarkupBudget::per_request()).expect_err("over");
        assert_eq!(
            err.to_string(),
            "has more than 65536 markup-bearing text units"
        );
        assert!(!err.to_string().contains("secret-markup-xyz"));
    }

    #[test]
    fn root_scalar_ok() {
        let mut text = json!("<script>x</script>");
        purify_document(&mut text, &mut MarkupBudget::per_request()).expect("string");
        assert_eq!(text, json!("<script>x</script>"));
        let mut number = json!(5);
        purify_document(&mut number, &mut MarkupBudget::per_request()).expect("number");
        assert_eq!(number, json!(5));
    }

    #[test]
    fn builder_defaults_do_not_leak() {
        assert_eq!(purified("<del>x</del>"), "x");
        assert_eq!(purified("<p lang=\"en\">x</p>"), "<p>x</p>");
        let link = purified("<a href=\"https://example.invalid/\">open</a>");
        assert_eq!(link, "<a href=\"https://example.invalid/\">open</a>");
        assert!(!link.contains("rel"));
    }

    #[test]
    fn hostile_corpus() {
        let rows = [
            (
                "<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\">",
                "&lt;p title=\"<img src=\"x\">\"&gt;",
            ),
            (
                "<title><img src=x onerror=alert(1)></title>",
                "&lt;img src=x onerror=alert(1)&gt;",
            ),
            (
                "<iframe><img src=x onerror=alert(1)></iframe>safe",
                "&lt;img src=x onerror=alert(1)&gt;safe",
            ),
            (
                "<noembed><img src=x onerror=alert(1)></noembed>safe",
                "&lt;img src=x onerror=alert(1)&gt;safe",
            ),
            (
                "<plaintext><img src=x onerror=alert(1)>",
                "&lt;img src=x onerror=alert(1)&gt;",
            ),
            (
                "<svg><style><img src=x onerror=alert(1)></style></svg>",
                "<img src=\"x\">",
            ),
            (
                "<math><mtext><table><mglyph><style><img src=x onerror=alert(1)>",
                "",
            ),
            (
                "<a href=\"&#106;avascript:alert(1)\">open</a>",
                "<a>open</a>",
            ),
            ("<a href=\"java\tscript:alert(1)\">open</a>", "<a>open</a>"),
            ("<a href=\" javascript:alert(1)\">open</a>", "<a>open</a>"),
            ("<img src=\"data:text/html,alert(1)\">", "<img>"),
            (
                "<img srcset=\"javascript:alert(1) 1x, https://example.invalid/a.png 2x\">",
                "<img>",
            ),
            ("<img src=x onerror=alert(1)>", "<img src=\"x\">"),
        ];
        for (input, expected) in rows {
            let got = purified(input);
            assert_eq!(got, expected, "input {input}");
            assert_eq!(purified(&got), got, "idempotent {input}");
            assert_hostile_safe(&got);
        }
    }

    #[test]
    fn orphan_td_matches_kd() {
        // KD-81: HTML5 tree construction unwraps an orphan `<td>`.
        assert_eq!(purified("<td>x</td>"), "x");
    }

    #[test]
    fn void_tag_serialisation_matches_kd() {
        // KD-80: ammonia serialises `<br>` without a trailing slash.
        assert_eq!(purified("<br>"), "<br>");
    }

    #[test]
    fn nbsp_serialisation_matches_kd() {
        // KD-80: ammonia keeps `&nbsp;` where Nightscout emits U+00A0.
        assert_eq!(
            purified("<b>a&nbsp;b</b><script>x</script>"),
            "<b>a&nbsp;b</b>"
        );
    }

    #[test]
    fn srcset_dropped_whole_matches_kd() {
        // KD-82: a disallowed candidate drops the whole `srcset`.
        assert_eq!(
            purified("<img srcset=\"javascript:alert(1) 1x, https://example.invalid/a.png 2x\">"),
            "<img>"
        );
    }

    #[test]
    fn math_content_dropped_matches_kd() {
        // KD-81: math content is dropped.
        assert_eq!(purified("<math><mi>x</mi></math>"), "");
    }

    #[test]
    fn max_depth_markup_within_budget_runs_on_2mib_stack() {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(|| {
                let input = "<b>".repeat(21_845);
                assert_eq!(utf16_len(&input), 65_535);
                let mut doc = json!({ "v": input });
                purify_document(&mut doc, &mut MarkupBudget::per_request()).expect("within budget");
                let once = doc.clone();
                let out = once.get("v").and_then(Value::as_str).expect("string");
                // Closers can expand the output past 65 536, so a second request budget cannot
                // be charged. Idempotence is the sanitiser keep-rule on that output.
                assert_eq!(clean_keep(out), out);
                assert_eq!(doc, once);
            })
            .expect("thread")
            .join()
            .expect("join");
    }
}
