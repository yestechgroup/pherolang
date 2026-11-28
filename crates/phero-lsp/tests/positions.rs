//! Property tests for the one position layer (RN15): byte offset ↔ LSP
//! `Position` over [`PositionMap`] in both negotiated encodings. Ported from
//! sigil-lsp's `tests/positions.rs`; the alphabet mixes one-, two-, three-
//! and four-byte characters (a surrogate pair in UTF-16) with newlines.

use phero_lsp::position::{PositionEncoding, PositionMap};
use proptest::prelude::*;
use tower_lsp_server::ls_types::Position;

const ENCODINGS: [PositionEncoding; 2] = [PositionEncoding::Utf8, PositionEncoding::Utf16];

fn alphabet() -> impl Strategy<Value = char> {
    prop_oneof![
        Just('a'),
        Just('Z'),
        Just(' '),
        Just('\n'),
        Just('€'),
        Just('日'),
        Just('𐐷'),
        Just('.'),
    ]
}

fn text() -> impl Strategy<Value = String> {
    proptest::collection::vec(alphabet(), 0..40).prop_map(|chars| chars.into_iter().collect())
}

/// The greatest char boundary at or below `offset`, clamped to the text.
fn clamp(text: &str, offset: usize) -> usize {
    let mut clamped = offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    clamped
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|cases| cases.parse().ok())
            .unwrap_or(256),
        ..ProptestConfig::default()
    })]

    /// offset → position → offset is the identity on char boundaries (and
    /// clamps everything else to one), in both encodings.
    #[test]
    fn offset_position_round_trip(text in text(), offset in 0usize..200) {
        for encoding in ENCODINGS {
            let map = PositionMap::with_encoding(&text, encoding);
            let position = map.position_for(offset);
            prop_assert_eq!(
                map.offset_for(position),
                clamp(&text, offset),
                "{:?} {:?} {}", encoding, text, offset
            );
        }
    }

    /// position → offset is a fixpoint of the canonical position, whatever
    /// the (possibly out-of-range) input.
    #[test]
    fn position_offset_round_trip(text in text(), line in 0u32..50, character in 0u32..120) {
        for encoding in ENCODINGS {
            let map = PositionMap::with_encoding(&text, encoding);
            let offset = map.offset_for(Position { line, character });
            let canonical = map.position_for(offset);
            prop_assert_eq!(map.offset_for(canonical), offset, "{:?} {:?}", encoding, text);
            prop_assert!(canonical.line as usize <= text.matches('\n').count());
        }
    }

    /// On ASCII text the two encodings agree exactly.
    #[test]
    fn utf8_and_utf16_agree_on_ascii(text in text()) {
        if text.is_ascii() {
            let utf8 = PositionMap::with_encoding(&text, PositionEncoding::Utf8);
            let utf16 = PositionMap::with_encoding(&text, PositionEncoding::Utf16);
            for offset in 0..=text.len() {
                let position = utf8.position_for(offset);
                prop_assert_eq!(position, utf16.position_for(offset));
                prop_assert_eq!(utf8.offset_for(position), utf16.offset_for(position));
            }
        }
    }
}

#[test]
fn multi_byte_columns_differ_by_encoding() {
    // `é` is two UTF-8 bytes and one UTF-16 unit; `𐐷` is four and two.
    let text = "é𐐷x";
    let offset = text.find('x').unwrap();
    let utf8 = PositionMap::with_encoding(text, PositionEncoding::Utf8);
    let utf16 = PositionMap::with_encoding(text, PositionEncoding::Utf16);
    assert_eq!(
        utf8.position_for(offset),
        Position {
            line: 0,
            character: 6
        }
    );
    assert_eq!(
        utf16.position_for(offset),
        Position {
            line: 0,
            character: 3
        }
    );
    // A column inside a multi-byte character clamps to its start.
    assert_eq!(
        utf8.offset_for(Position {
            line: 0,
            character: 1
        }),
        0
    );
}

#[test]
fn the_end_of_a_terminated_text_is_the_start_of_the_next_line() {
    let map = PositionMap::new("a\n");
    assert_eq!(
        map.position_for(2),
        Position {
            line: 1,
            character: 0
        }
    );
    assert_eq!(
        map.offset_for(Position {
            line: 1,
            character: 0
        }),
        2
    );
}
