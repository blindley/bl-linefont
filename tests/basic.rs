//! A few basic checks. The fixture font `tests/data/TestFont.ttf` has an em of 1000 units,
//! ascent 800, descent 200 and line gap 200, so one line is 1200 font units:
//!
//! * space: advance 300, no outline
//! * `A`: advance 600, a square from (100, 0) to (500, 700)
//! * `B`: advance 600, a closed contour with one quadratic curve

use bl_linefont::{Error, LineFont, Options, GLYPH_COUNT};

const FIXTURE: &str = "tests/data/TestFont.ttf";

fn load() -> LineFont {
    LineFont::from_ttf_file(FIXTURE, &Options::default()).expect("fixture converts")
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn converts_to_a_line_height_of_one() {
    let font = load();
    assert_eq!(font.metrics.line_height, 1.0);
    assert!(close(font.metrics.baseline, 900.0 / 1200.0)); // half the leading + the ascent
    assert!(close(font.advance('A').unwrap(), 600.0 / 1200.0));

    // The square: four edges, scaled, with y flipped so the baseline is the largest y.
    let segments: Vec<[f32; 4]> = font.segments('A').collect();
    assert_eq!(segments.len(), 4);
    let max_y = segments
        .iter()
        .flat_map(|s| [s[1], s[3]])
        .fold(f32::MIN, f32::max);
    assert!(close(max_y, font.metrics.baseline));

    // Curves are flattened into several segments; characters the font lacks are empty.
    assert!(font.glyph('B').unwrap().segment_count() > 3);
    assert_eq!(font.parameters.charset, " AB");
    assert!(font.glyph('Z').unwrap().is_empty());
}

#[test]
fn glyph_table_indexes_the_vertex_array() {
    let font = load();
    assert_eq!(font.glyphs.len(), GLYPH_COUNT);
    let mut cursor = 0;
    for glyph in &font.glyphs {
        assert_eq!(glyph.start, cursor);
        cursor = glyph.end;
    }
    assert_eq!(cursor, font.vertices.len());
    font.validate().unwrap();
}

#[test]
fn json_round_trips() {
    let font = load();
    let again = LineFont::from_json_str(&font.to_json_string()).unwrap();
    assert_eq!(again, font);
    assert!(matches!(
        LineFont::from_json_str(r#"{"format": "other"}"#),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn next_line_is_one_unit_down() {
    let font = load();
    let one = font.layout_text("A");
    let two = font.layout_text("A\nA");
    let n = one.vertices.len();
    for (i, &v) in one.vertices.iter().enumerate() {
        let expected = if i % 2 == 1 { v + 1.0 } else { v };
        assert!(close(two.vertices[n + i], expected));
    }
}

#[test]
fn bad_input_is_an_error() {
    assert!(matches!(
        LineFont::from_ttf_bytes(b"not a font", &Options::default()),
        Err(Error::Font(_))
    ));
    let options = Options {
        tolerance: 0.0,
        ..Options::default()
    };
    assert!(matches!(
        LineFont::from_ttf_file(FIXTURE, &options),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn generated_rust_compiles() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("generated_rust");
    std::fs::create_dir_all(&dir).unwrap();
    load().save_rust(dir.join("test_font.rs")).unwrap();
    std::fs::write(
        dir.join("main.rs"),
        "mod test_font;\n\
         fn main() {\n\
         \x20   assert_eq!(test_font::VERTICES.len(), test_font::VERTEX_COUNT);\n\
         \x20   assert_eq!(test_font::METRICS.line_height, 1.0);\n\
         \x20   assert_eq!(test_font::PARAMETERS.charset, \" AB\");\n\
         }\n",
    )
    .unwrap();

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let build = std::process::Command::new(rustc)
        .args([
            "--edition",
            "2021",
            "-D",
            "warnings",
            "main.rs",
            "-o",
            "main",
        ])
        .current_dir(&dir)
        .output();
    let build = match build {
        Ok(output) => output,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return, // no rustc available
        Err(e) => panic!("could not run rustc: {e}"),
    };
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(std::process::Command::new(dir.join("main"))
        .status()
        .unwrap()
        .success());
}
