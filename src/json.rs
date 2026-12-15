//! Saving and loading the JSON form of a [`LineFont`].
//!
//! The JSON mirrors the generated Rust: one flat `vertices` array and a `glyphs` array of
//! `{advance, start, end}` entries indexed by `character - first_char`.

use std::fmt::Write as _;
use std::path::Path;

use serde::Deserialize;

use crate::error::Error;
use crate::float_literal;
use crate::font::{
    Glyph, LineFont, Metrics, Parameters, DESCRIPTION, FIRST_CHAR, FORMAT_NAME, FORMAT_VERSION,
};

/// Just enough of a file to check it is ours before parsing the rest.
#[derive(Deserialize)]
struct Header {
    format: Option<String>,
    version: Option<u32>,
}

#[derive(Deserialize)]
struct File {
    first_char: u8,
    parameters: Parameters,
    metrics: Metrics,
    vertices: Vec<f32>,
    glyphs: Vec<Glyph>,
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).expect("strings always serialize")
}

/// Pretty-print `value`, indented to sit inside the top-level object.
fn nested<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value)
        .expect("plain data always serializes")
        .replace('\n', "\n  ")
}

impl LineFont {
    /// The font as JSON text. One segment per line in `vertices`, one glyph per line in
    /// `glyphs`, so the file stays readable and diffs well.
    pub fn to_json_string(&self) -> String {
        let mut out = String::with_capacity(self.vertices.len() * 9 + 4096);
        out.push_str("{\n");
        let _ = writeln!(out, "  \"format\": {},", json_string(FORMAT_NAME));
        let _ = writeln!(out, "  \"version\": {FORMAT_VERSION},");
        let _ = writeln!(out, "  \"description\": {},", json_string(DESCRIPTION));
        let _ = writeln!(out, "  \"parameters\": {},", nested(&self.parameters));
        let _ = writeln!(out, "  \"metrics\": {},", nested(&self.metrics));
        let _ = writeln!(out, "  \"first_char\": {FIRST_CHAR},");

        if self.vertices.is_empty() {
            out.push_str("  \"vertices\": [],\n");
        } else {
            out.push_str("  \"vertices\": [\n");
            let lines: Vec<String> = self
                .vertices
                .chunks(4)
                .map(|segment| {
                    let values: Vec<String> = segment.iter().map(|&v| float_literal(v)).collect();
                    format!("    {}", values.join(", "))
                })
                .collect();
            out.push_str(&lines.join(",\n"));
            out.push_str("\n  ],\n");
        }

        out.push_str("  \"glyphs\": [\n");
        let lines: Vec<String> = self
            .glyphs
            .iter()
            .map(|g| {
                format!(
                    "    {{\"advance\": {}, \"start\": {}, \"end\": {}}}",
                    float_literal(g.advance),
                    g.start,
                    g.end
                )
            })
            .collect();
        out.push_str(&lines.join(",\n"));
        out.push_str("\n  ]\n}\n");
        out
    }

    /// Write the JSON form to `path`, creating parent directories as needed.
    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        write_file(path.as_ref(), &self.to_json_string())
    }

    /// Parse and validate JSON text produced by [`to_json_string`](Self::to_json_string).
    pub fn from_json_str(text: &str) -> Result<LineFont, Error> {
        let header: Header = serde_json::from_str(text)?;
        if header.format.as_deref() != Some(FORMAT_NAME) {
            return Err(Error::invalid(
                "not a linefont JSON file (missing format marker)",
            ));
        }
        match header.version {
            Some(FORMAT_VERSION) => {}
            Some(1) => {
                return Err(Error::invalid(
                    "this is a version 1 linefont file (one array per character); \
                     regenerate it from the font to get version 2",
                ))
            }
            other => {
                return Err(Error::invalid(format!(
                    "unsupported linefont version {other:?}; expected {FORMAT_VERSION}"
                )))
            }
        }

        let file: File = serde_json::from_str(text)?;
        if file.first_char != FIRST_CHAR {
            return Err(Error::invalid(format!(
                "first_char must be {FIRST_CHAR}, found {}",
                file.first_char
            )));
        }
        let font = LineFont {
            parameters: file.parameters,
            metrics: file.metrics,
            vertices: file.vertices,
            glyphs: file.glyphs,
        };
        font.validate()?;
        Ok(font)
    }

    /// Read and parse a JSON file. See [`from_json_str`](Self::from_json_str).
    pub fn load_json(path: impl AsRef<Path>) -> Result<LineFont, Error> {
        let text = std::fs::read_to_string(path)?;
        LineFont::from_json_str(&text)
    }
}

pub(crate) fn write_file(path: &Path, contents: &str) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, contents)?;
    Ok(())
}
