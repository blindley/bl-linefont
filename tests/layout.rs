mod common;

use common::{approx, default_fixture};

#[test]
fn second_glyph_is_offset_by_the_first_advance() {
    let font = default_fixture();
    let one = font.layout_text("A");
    let two = font.layout_text("AA");
    let n = one.vertices.len();
    assert_eq!(&two.vertices[..n], &one.vertices[..]);
    let advance = font.advance('A').unwrap();
    for (i, (&shifted, &original)) in two.vertices[n..].iter().zip(&one.vertices).enumerate() {
        let expected = if i % 2 == 0 {
            original + advance
        } else {
            original
        };
        assert!(approx(shifted, expected, 1e-6));
    }
    assert!(approx(two.width, 2.0 * advance, 1e-6));
}

#[test]
fn next_line_is_exactly_one_unit_down() {
    let font = default_fixture();
    let first = font.layout_text("A");
    let second = font.layout_text("A\nA");
    let n = first.vertices.len();
    for (i, &v) in first.vertices.iter().enumerate() {
        let expected = if i % 2 == 1 { v + 1.0 } else { v };
        assert!(approx(second.vertices[n + i], expected, 1e-6));
    }
    assert_eq!(second.line_count, 2);
    assert_eq!(second.height, 2.0);
}

#[test]
fn unknown_characters_become_a_gap_when_there_is_no_question_mark() {
    let font = default_fixture(); // has no '?'
    let layout = font.layout_text("A\u{e9}A");
    let a = font.advance('A').unwrap();
    assert!(approx(
        layout.width,
        2.0 * a + font.advance(' ').unwrap(),
        1e-6
    ));
}

#[test]
fn tabs_advance_four_spaces_and_carriage_returns_are_ignored() {
    let font = default_fixture();
    let space = font.advance(' ').unwrap();
    assert!(approx(font.layout_text("\t").width, 4.0 * space, 1e-6));
    assert_eq!(
        font.layout_text("A\r").vertices,
        font.layout_text("A").vertices
    );
}
