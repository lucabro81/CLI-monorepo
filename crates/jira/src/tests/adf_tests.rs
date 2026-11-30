#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::markdown_to_adf_content;
use serde_json::json;

#[test]
fn plain_single_line_text_becomes_one_paragraph_one_text_node() {
    assert_eq!(
        markdown_to_adf_content("just plain text"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "just plain text"}]
        })]
    );
}

#[test]
fn empty_input_returns_empty_vec() {
    // Jira rejects an empty comment/description body regardless of the exact
    // empty-ish ADF shape sent (verified live: `content: []`, a single empty
    // paragraph, and a paragraph with one empty-string text node are all
    // rejected with "Comment body can not be empty!") — so there is no shape
    // markdown_to_adf_content could produce that would make an empty input
    // acceptable to Jira. It returns the natural empty result instead of
    // manufacturing a placeholder block.
    assert_eq!(markdown_to_adf_content(""), Vec::<serde_json::Value>::new());
}

#[test]
fn whitespace_only_input_returns_empty_vec() {
    assert_eq!(markdown_to_adf_content("   \n\n  "), Vec::<serde_json::Value>::new());
}

#[test]
fn blank_line_separates_two_paragraphs() {
    assert_eq!(
        markdown_to_adf_content("first paragraph\n\nsecond paragraph"),
        vec![
            json!({"type": "paragraph", "content": [{"type": "text", "text": "first paragraph"}]}),
            json!({"type": "paragraph", "content": [{"type": "text", "text": "second paragraph"}]}),
        ]
    );
}

#[test]
fn single_newline_inside_paragraph_becomes_hard_break() {
    assert_eq!(
        markdown_to_adf_content("line one\nline two"),
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "line one"},
                {"type": "hardBreak"},
                {"type": "text", "text": "line two"}
            ]
        })]
    );
}

#[test]
fn explicit_hard_break_two_trailing_spaces_also_becomes_hard_break() {
    assert_eq!(
        markdown_to_adf_content("line one  \nline two"),
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "line one"},
                {"type": "hardBreak"},
                {"type": "text", "text": "line two"}
            ]
        })]
    );
}

#[test]
fn heading_level_1() {
    assert_eq!(
        markdown_to_adf_content("# Title"),
        vec![json!({
            "type": "heading",
            "attrs": {"level": 1},
            "content": [{"type": "text", "text": "Title"}]
        })]
    );
}

#[test]
fn heading_level_6_boundary() {
    assert_eq!(
        markdown_to_adf_content("###### Deepest"),
        vec![json!({
            "type": "heading",
            "attrs": {"level": 6},
            "content": [{"type": "text", "text": "Deepest"}]
        })]
    );
}

#[test]
fn bullet_list_two_items() {
    assert_eq!(
        markdown_to_adf_content("- item1\n- item2"),
        vec![json!({
            "type": "bulletList",
            "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "item1"}]}]},
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "item2"}]}]}
            ]
        })]
    );
}

#[test]
fn bullet_list_with_star_marker() {
    assert_eq!(
        markdown_to_adf_content("* item1\n* item2"),
        vec![json!({
            "type": "bulletList",
            "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "item1"}]}]},
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "item2"}]}]}
            ]
        })]
    );
}

#[test]
fn ordered_list_two_items() {
    assert_eq!(
        markdown_to_adf_content("1. first\n2. second"),
        vec![json!({
            "type": "orderedList",
            "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "first"}]}]},
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "second"}]}]}
            ]
        })]
    );
}

#[test]
fn back_to_back_lists_stay_separate() {
    assert_eq!(
        markdown_to_adf_content("- a\n\n1. b"),
        vec![
            json!({"type": "bulletList", "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "a"}]}]}
            ]}),
            json!({"type": "orderedList", "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "b"}]}]}
            ]}),
        ]
    );
}

#[test]
fn inline_code_span_gets_code_mark() {
    assert_eq!(
        markdown_to_adf_content("run `cargo test` now"),
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "run "},
                {"type": "text", "text": "cargo test", "marks": [{"type": "code"}]},
                {"type": "text", "text": " now"}
            ]
        })]
    );
}

#[test]
fn fenced_code_block_with_language() {
    assert_eq!(
        markdown_to_adf_content("```rust\nfn main() {}\n```"),
        vec![json!({
            "type": "codeBlock",
            "attrs": {"language": "rust"},
            "content": [{"type": "text", "text": "fn main() {}\n"}]
        })]
    );
}

#[test]
fn fenced_code_block_without_language_has_no_language_attr() {
    assert_eq!(
        markdown_to_adf_content("```\nplain block\n```"),
        vec![json!({
            "type": "codeBlock",
            "content": [{"type": "text", "text": "plain block\n"}]
        })]
    );
}

#[test]
fn empty_fenced_code_block() {
    assert_eq!(
        markdown_to_adf_content("```\n```"),
        vec![json!({"type": "codeBlock", "content": []})]
    );
}

#[test]
fn bold_text_gets_strong_mark() {
    assert_eq!(
        markdown_to_adf_content("**bold**"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "bold", "marks": [{"type": "strong"}]}]
        })]
    );
}

#[test]
fn underscore_italic_gets_em_mark() {
    assert_eq!(
        markdown_to_adf_content("_italic_"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "italic", "marks": [{"type": "em"}]}]
        })]
    );
}

#[test]
fn asterisk_italic_gets_em_mark() {
    assert_eq!(
        markdown_to_adf_content("*italic*"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "italic", "marks": [{"type": "em"}]}]
        })]
    );
}

#[test]
fn bold_and_italic_combine_into_two_marks_on_one_text_node() {
    assert_eq!(
        markdown_to_adf_content("**_both_**"),
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "both", "marks": [{"type": "strong"}, {"type": "em"}]}
            ]
        })]
    );
}

#[test]
fn link_gets_link_mark_with_href() {
    assert_eq!(
        markdown_to_adf_content("[docs](https://example.com/path?a=1&b=2)"),
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "docs", "marks": [{"type": "link", "attrs": {"href": "https://example.com/path?a=1&b=2"}}]}
            ]
        })]
    );
}

#[test]
fn mention_placeholder_passes_through_as_literal_text() {
    // adf.rs is Markdown-only and mention-agnostic; expanding
    // {{mention:ACCOUNT_ID}} into a real ADF mention node is a separate
    // post-processing pass (commands::issue::expand_mentions_in_content),
    // not this module's concern.
    assert_eq!(
        markdown_to_adf_content("hi {{mention:5b10ac8d}} there"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "hi {{mention:5b10ac8d}} there"}]
        })]
    );
}

#[test]
fn heading_paragraph_and_list_together() {
    assert_eq!(
        markdown_to_adf_content("## Title\n\nSome text\n\n- one\n- two"),
        vec![
            json!({"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Title"}]}),
            json!({"type": "paragraph", "content": [{"type": "text", "text": "Some text"}]}),
            json!({"type": "bulletList", "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "one"}]}]},
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "two"}]}]}
            ]}),
        ]
    );
}

// Regression tests for #278: ADF allows the `code` mark only alone or with
// `link`. `code` used to be stacked on every active mark, so `**`x`**`
// produced `[strong, code]` and Jira refused the whole description with 400.

#[test]
fn inline_code_inside_bold_drops_strong() {
    assert_eq!(
        markdown_to_adf_content("**`scripts/deploy.ts`**"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "scripts/deploy.ts", "marks": [{"type": "code"}]}]
        })]
    );
}

#[test]
fn inline_code_inside_italic_drops_em() {
    assert_eq!(
        markdown_to_adf_content("*`x`*"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "x", "marks": [{"type": "code"}]}]
        })]
    );
}

#[test]
fn inline_code_inside_bold_italic_drops_both() {
    assert_eq!(
        markdown_to_adf_content("***`x`***"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "x", "marks": [{"type": "code"}]}]
        })]
    );
}

#[test]
fn inline_code_inside_link_keeps_link() {
    assert_eq!(
        markdown_to_adf_content("[`c`](https://example.com)"),
        vec![json!({
            "type": "paragraph",
            "content": [{"type": "text", "text": "c", "marks": [
                {"type": "link", "attrs": {"href": "https://example.com"}},
                {"type": "code"}
            ]}]
        })]
    );
}

#[test]
fn inline_code_inside_bold_text_drops_strong_only_on_the_code_node() {
    assert_eq!(
        markdown_to_adf_content("**a `b` c**"),
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "a ", "marks": [{"type": "strong"}]},
                {"type": "text", "text": "b", "marks": [{"type": "code"}]},
                {"type": "text", "text": " c", "marks": [{"type": "strong"}]}
            ]
        })]
    );
}

// Regression tests for #278: in a tight list item the item's text opens an
// implicit paragraph frame; a block starting after it (nested list, code
// block) used to see that paragraph on top of the stack and was emitted at
// top level, before the outer list, instead of inside its `listItem`.

fn item(content: serde_json::Value) -> serde_json::Value {
    let mut node = json!({"type": "listItem"});
    node["content"] = content;
    node
}

fn para(text: &str) -> serde_json::Value {
    json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
}

#[test]
fn nested_bullet_list_in_tight_ordered_item_stays_inside_the_item() {
    assert_eq!(
        markdown_to_adf_content("1. first\n   - nested\n2. second"),
        vec![json!({"type": "orderedList", "content": [
            item(json!([para("first"), {"type": "bulletList", "content": [item(json!([para("nested")]))]}])),
            item(json!([para("second")])),
        ]})]
    );
}

#[test]
fn two_levels_of_nesting_in_tight_items() {
    assert_eq!(
        markdown_to_adf_content("- a\n  - b\n    - c"),
        vec![json!({"type": "bulletList", "content": [
            item(json!([para("a"), {"type": "bulletList", "content": [
                item(json!([para("b"), {"type": "bulletList", "content": [item(json!([para("c")]))]}])),
            ]}])),
        ]})]
    );
}

#[test]
fn code_block_in_tight_item_stays_inside_the_item() {
    assert_eq!(
        markdown_to_adf_content("- item\n  ```\n  code\n  ```\n- two"),
        vec![json!({"type": "bulletList", "content": [
            item(json!([para("item"), {"type": "codeBlock", "content": [{"type": "text", "text": "code\n"}]}])),
            item(json!([para("two")])),
        ]})]
    );
}

#[test]
fn paragraph_after_nested_list_in_item_keeps_its_order() {
    assert_eq!(
        markdown_to_adf_content("- a\n  - b\n\n  after\n- c"),
        vec![json!({"type": "bulletList", "content": [
            item(json!([para("a"), {"type": "bulletList", "content": [item(json!([para("b")]))]}, para("after")])),
            item(json!([para("c")])),
        ]})]
    );
}

#[test]
fn nested_list_in_loose_item_is_unchanged() {
    assert_eq!(
        markdown_to_adf_content("- a\n\n  - b\n\n- c"),
        vec![json!({"type": "bulletList", "content": [
            item(json!([para("a"), {"type": "bulletList", "content": [item(json!([para("b")]))]}])),
            item(json!([para("c")])),
        ]})]
    );
}

// Regression tests for #278: tables were not parsed at all (no
// `ENABLE_TABLES`), so a Markdown table reached Jira as one paragraph of
// `| a | b |` lines. They now map to ADF `table` nodes.

fn cell(kind: &str, content: serde_json::Value) -> serde_json::Value {
    let mut node = json!({"type": kind, "attrs": {}});
    let mut paragraph = json!({"type": "paragraph"});
    paragraph["content"] = content;
    node["content"] = json!([paragraph]);
    node
}

fn row(cells: Vec<serde_json::Value>) -> serde_json::Value {
    let mut node = json!({"type": "tableRow"});
    node["content"] = serde_json::Value::Array(cells);
    node
}

fn text(t: &str) -> serde_json::Value {
    json!([{"type": "text", "text": t}])
}

#[test]
fn table_with_header_and_two_rows() {
    assert_eq!(
        markdown_to_adf_content("| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |"),
        vec![json!({"type": "table", "content": [
            row(vec![cell("tableHeader", text("a")), cell("tableHeader", text("b"))]),
            row(vec![cell("tableCell", text("1")), cell("tableCell", text("2"))]),
            row(vec![cell("tableCell", text("3")), cell("tableCell", text("4"))]),
        ]})]
    );
}

#[test]
fn table_cell_keeps_inline_marks_and_code_rule() {
    assert_eq!(
        markdown_to_adf_content("| h |\n|:-:|\n| **x `y`** |"),
        vec![json!({"type": "table", "content": [
            row(vec![cell("tableHeader", text("h"))]),
            row(vec![cell("tableCell", json!([
                {"type": "text", "text": "x ", "marks": [{"type": "strong"}]},
                {"type": "text", "text": "y", "marks": [{"type": "code"}]}
            ]))]),
        ]})]
    );
}

#[test]
fn empty_table_cell_becomes_empty_paragraph() {
    assert_eq!(
        markdown_to_adf_content("| a | b |\n|---|---|\n|   | 2 |"),
        vec![json!({"type": "table", "content": [
            row(vec![cell("tableHeader", text("a")), cell("tableHeader", text("b"))]),
            row(vec![cell("tableCell", json!([])), cell("tableCell", text("2"))]),
        ]})]
    );
}

#[test]
fn paragraph_before_and_after_table() {
    assert_eq!(
        markdown_to_adf_content("before\n\n| a |\n|---|\n| 1 |\n\nafter"),
        vec![
            para("before"),
            json!({"type": "table", "content": [
                row(vec![cell("tableHeader", text("a"))]),
                row(vec![cell("tableCell", text("1"))]),
            ]}),
            para("after"),
        ]
    );
}

// Regression tests for #278: ADF's `listItem` accepts only paragraphs,
// lists and code blocks, so a heading or a table inside a list item made
// the document invalid. They are degraded to paragraphs inside the item.

#[test]
fn heading_in_list_item_becomes_bold_paragraph() {
    assert_eq!(
        markdown_to_adf_content("- # Title\n- two"),
        vec![json!({"type": "bulletList", "content": [
            item(json!([{"type": "paragraph", "content": [
                {"type": "text", "text": "Title", "marks": [{"type": "strong"}]}
            ]}])),
            item(json!([para("two")])),
        ]})]
    );
}

#[test]
fn heading_in_list_item_keeps_code_without_strong() {
    assert_eq!(
        markdown_to_adf_content("- ## run `make`"),
        vec![json!({"type": "bulletList", "content": [
            item(json!([{"type": "paragraph", "content": [
                {"type": "text", "text": "run ", "marks": [{"type": "strong"}]},
                {"type": "text", "text": "make", "marks": [{"type": "code"}]}
            ]}])),
        ]})]
    );
}

#[test]
fn table_in_list_item_becomes_one_paragraph_per_row() {
    assert_eq!(
        markdown_to_adf_content("- x\n\n  | a | b |\n  |---|---|\n  | **1** |  |"),
        vec![json!({"type": "bulletList", "content": [
            item(json!([
                para("x"),
                {"type": "paragraph", "content": [
                    {"type": "text", "text": "a"},
                    {"type": "text", "text": " | "},
                    {"type": "text", "text": "b"}
                ]},
                {"type": "paragraph", "content": [
                    {"type": "text", "text": "1", "marks": [{"type": "strong"}]},
                    {"type": "text", "text": " | "}
                ]}
            ])),
        ]})]
    );
}

#[test]
fn heading_and_table_outside_lists_are_unchanged() {
    let out = markdown_to_adf_content("# T\n\n| a |\n|---|\n| 1 |");
    assert_eq!(out[0]["type"], "heading");
    assert_eq!(out[1]["type"], "table");
}

// Guards #278's table mapping: GFM pads a short row with empty cells and
// drops cells beyond the header, so every ADF row has the header's width.
#[test]
fn ragged_table_rows_take_the_header_width() {
    assert_eq!(
        markdown_to_adf_content("| a | b |\n|---|---|\n| 1 |\n| 2 | 3 | 4 |"),
        vec![json!({"type": "table", "content": [
            row(vec![cell("tableHeader", text("a")), cell("tableHeader", text("b"))]),
            row(vec![cell("tableCell", text("1")), cell("tableCell", json!([]))]),
            row(vec![cell("tableCell", text("2")), cell("tableCell", text("3"))]),
        ]})]
    );
}
