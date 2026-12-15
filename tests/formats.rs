mod common;

use bl_linefont::{Error, LineFont, FIRST_CHAR, GLYPH_COUNT};
use common::{default_fixture, scratch};
use serde_json::Value;

// ------------------------------------------------------------------------------- JSON

#[test]
fn json_round_trips_exactly() {
    let font = default_fixture();
    let again = LineFont::from_json_str(&font.to_json_string()).unwrap();
    assert_eq!(again, font);
}

#[test]
fn json_is_one_flat_vertex_array_plus_a_glyph_table() {
    let font = default_fixture();
    let json: Value = serde_json::from_str(&font.to_json_string()).unwrap();

    assert_eq!(json["format"], "linefont");
    assert_eq!(json["version"], 2);
    assert_eq!(json["first_char"], FIRST_CHAR);
    assert!(json["description"].is_string());

    // Metadata.
    assert_eq!(json["parameters"]["tolerance"], 0.001);
    assert_eq!(json["parameters"]["source_font"], "TestFont.ttf");
    assert_eq!(json["parameters"]["metrics_source"], "hhea");
    assert_eq!(json["metrics"]["line_height"], 1.0);

    // One big array of floats, not a dictionary.
    let vertices = json["vertices"].as_array().unwrap();
    assert_eq!(vertices.len(), font.vertices.len());
    assert!(vertices.iter().all(Value::is_number));

    // One entry per character: advance, start, end.
    let glyphs = json["glyphs"].as_array().unwrap();
    assert_eq!(glyphs.len(), GLYPH_COUNT);
    let a = &glyphs[usize::from(b'A' - FIRST_CHAR)];
    assert_eq!(a["start"], font.glyph('A').unwrap().start);
    assert_eq!(a["end"], font.glyph('A').unwrap().end);
    assert!(a["advance"].is_number());
}

#[test]
fn json_files_save_and_load() {
    let dir = scratch("json_files");
    let path = dir.join("nested").join("font.json");
    let font = default_fixture();
    font.save_json(&path).unwrap();
    assert_eq!(LineFont::load_json(&path).unwrap(), font);
}

#[test]
fn json_from_the_python_tools_loads() {
    // Written by `linefont-convert` (Python) from the same fixture font.
    let from_python = LineFont::load_json("tests/data/python_sample.json").unwrap();
    let from_rust = default_fixture();

    assert_eq!(from_python.parameters.charset, from_rust.parameters.charset);
    assert_eq!(from_python.glyphs.len(), from_rust.glyphs.len());
    assert_eq!(from_python.vertices.len(), from_rust.vertices.len());
    for (a, b) in from_python.vertices.iter().zip(&from_rust.vertices) {
        assert!((a - b).abs() < 2e-5, "{a} vs {b}");
    }
    assert!((from_python.metrics.baseline - from_rust.metrics.baseline).abs() < 1e-5);
}

#[test]
fn json_that_is_not_ours_is_rejected() {
    let invalid = |text: &str| match LineFont::from_json_str(text).unwrap_err() {
        Error::Invalid(message) => message,
        other => panic!("expected Invalid, got {other}"),
    };
    assert!(invalid(r#"{"format": "something else"}"#).contains("not a linefont"));
    assert!(invalid(r#"{"format": "linefont", "version": 1}"#).contains("version 1"));
    assert!(invalid(r#"{"format": "linefont", "version": 9}"#).contains("unsupported"));
    assert!(matches!(LineFont::from_json_str("{"), Err(Error::Json(_))));
}

#[test]
fn json_with_inconsistent_ranges_is_rejected() {
    let mut json: Value = serde_json::from_str(&default_fixture().to_json_string()).unwrap();
    json["glyphs"][33]["end"] = Value::from(999_999); // 'A' now runs past the vertex array
    let err = LineFont::from_json_str(&json.to_string()).unwrap_err();
    assert!(
        matches!(&err, Error::Invalid(m) if m.contains("invalid range")),
        "{err}"
    );

    let mut json: Value = serde_json::from_str(&default_fixture().to_json_string()).unwrap();
    json["glyphs"].as_array_mut().unwrap().pop();
    let err = LineFont::from_json_str(&json.to_string()).unwrap_err();
    assert!(
        matches!(&err, Error::Invalid(m) if m.contains("glyph entries")),
        "{err}"
    );
}

// ------------------------------------------------------------------------ Rust source

fn section<'a>(source: &'a str, start_marker: &str) -> &'a str {
    let start = source.find(start_marker).expect(start_marker) + start_marker.len();
    let rest = &source[start..];
    &rest[..rest.find("\n];").expect("array end")]
}

#[test]
fn rust_source_matches_the_data() {
    let font = default_fixture();
    let source = font.to_rust_source();

    // Vertices: strip comments, read the floats back.
    let body = section(&source, "pub static VERTICES: [f32; VERTEX_COUNT] = [");
    let vertices: Vec<f32> = body
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(|l| l.split(',').map(str::trim).filter(|v| !v.is_empty()))
        .map(|v| v.parse().unwrap())
        .collect();
    assert_eq!(vertices, font.vertices);

    // Glyph table.
    let body = section(&source, "pub static GLYPHS: [Glyph; GLYPH_COUNT] = [");
    let glyphs: Vec<(f32, usize, usize)> = body
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let inner = l.split('{').nth(1).unwrap().split('}').next().unwrap();
            let field = |name: &str| -> String {
                inner
                    .split(',')
                    .find(|p| p.trim_start().starts_with(name))
                    .unwrap()
                    .split(':')
                    .nth(1)
                    .unwrap()
                    .trim()
                    .to_string()
            };
            (
                field("advance").parse().unwrap(),
                field("start").parse().unwrap(),
                field("end").parse().unwrap(),
            )
        })
        .collect();
    assert_eq!(glyphs.len(), GLYPH_COUNT);
    for (entry, glyph) in glyphs.iter().zip(&font.glyphs) {
        assert_eq!(*entry, (glyph.advance, glyph.start, glyph.end));
    }

    assert!(source.contains(&format!(
        "pub const VERTEX_COUNT: usize = {};",
        font.vertices.len()
    )));
}

#[test]
fn rust_source_includes_the_metadata() {
    let source = default_fixture().to_rust_source();
    assert!(source.contains("pub static PARAMETERS: Parameters"));
    assert!(source.contains("source_font: Some(\"TestFont.ttf\")"));
    assert!(source.contains("family: Some(\"Test Font\")"));
    assert!(source.contains("metrics_source: \"hhea\""));
    assert!(source.contains("line_gap_override_em: None"));
    assert!(source.contains("tolerance: 0.001"));
    assert!(source.contains("charset: \" AB\""));
    assert!(source.contains("pub static METRICS: Metrics"));
    assert!(source.contains("line_height: 1.0"));
    assert!(source.contains("units_per_em: 1000"));
}

#[test]
fn rust_source_compiles_and_agrees_with_the_data() {
    let dir = scratch("rust_source");
    let font = default_fixture();
    font.save_rust(dir.join("test_font.rs")).unwrap();

    let a = font.glyph('A').unwrap();
    std::fs::write(
        dir.join("main.rs"),
        format!(
            r#"mod test_font;
use test_font::*;
fn main() {{
    let a = GLYPHS['A' as usize - FIRST_CHAR as usize];
    assert_eq!((a.start, a.end), ({}, {}));
    assert_eq!(VERTICES.len(), VERTEX_COUNT);
    assert_eq!(VERTICES[a.start], {:?}f32);
    assert_eq!(METRICS.line_height, 1.0);
    assert_eq!(PARAMETERS.family, Some("Test Font"));
    assert_eq!(PARAMETERS.charset, " AB");
}}
"#,
            a.start, a.end, font.vertices[a.start]
        ),
    )
    .unwrap();

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let build = std::process::Command::new(&rustc)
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
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return, // no rustc here
        Err(e) => panic!("could not run rustc: {e}"),
    };
    assert!(
        build.status.success(),
        "generated source failed to compile:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = std::process::Command::new(dir.join("main"))
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}
