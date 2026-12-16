//! # bl-linefont
//!
//! Load a TrueType font directly as **line segments**, then use the data as it is or save it
//! as JSON or Rust source. Handy for stroke-style text rendering with `GL_LINES`, wireframe
//! UIs, plotters and similar.
//!
//! ```no_run
//! use bl_linefont::{LineFont, Options};
//!
//! // Convert a font (the printable ASCII characters).
//! let font = LineFont::from_ttf_file("MyFont.ttf", &Options::default())?;
//!
//! // Use the data directly...
//! for [x0, y0, x1, y1] in font.segments('A') {
//!     // draw a line from (x0, y0) to (x1, y1)
//! #   let _ = (x0, y0, x1, y1);
//! }
//! let text = font.layout_text("Hello\nWorld"); // second line is just y + 1.0
//! # let _ = text;
//!
//! // ...or save it.
//! font.save_json("my_font.json")?;
//! font.save_rust("my_font.rs")?;
//!
//! // JSON files load straight back.
//! let again = LineFont::load_json("my_font.json")?;
//! # let _ = again;
//! # Ok::<(), bl_linefont::Error>(())
//! ```
//!
//! ## Coordinates
//!
//! Everything is in **line heights**: one line of text, leading included, is exactly `1.0`
//! tall, so the next line is drawn by adding `1.0` to y. x grows right and y grows **down**.
//! The line box spans `y = 0` to `y = 1`, with the leading split evenly above and below the
//! text; the baseline is at [`Metrics::baseline`]. x = 0 is the glyph's pen origin and you
//! advance to the next character with [`Glyph::advance`].
//!
//! ## Layout of the data
//!
//! A [`LineFont`] holds one flat [`vertices`](LineFont::vertices) array (four floats per
//! segment: `x0, y0, x1, y1`) with every character stored one after another in ASCII order,
//! and a [`glyphs`](LineFont::glyphs) array with one [`Glyph`] per printable ASCII character
//! (`advance`, plus the `start` and exclusive `end` index of its floats), indexed by
//! `character - FIRST_CHAR`. JSON files and generated Rust source have exactly the same
//! shape, along with the metadata ([`Parameters`] and [`Metrics`]).

mod centerline;
mod convert;
mod error;
mod font;
mod json;
mod layout;
mod rust_source;

pub use convert::{Options, MAX_PRECISION};
pub use error::Error;
pub use font::{
    Centerline, Glyph, LineFont, Metrics, MetricsSource, Parameters, DESCRIPTION, FIRST_CHAR,
    FORMAT_NAME, FORMAT_VERSION, GLYPH_COUNT, LAST_CHAR,
};
pub use layout::{TextLayout, FALLBACK_CHAR, TAB_WIDTH_IN_SPACES};

/// Format a float as a literal valid in both Rust and JSON, never `-0.0`. Rust's `Debug`
/// output is the shortest text that reads back as the same `f32`, and always has a `.` or an
/// exponent, so it is valid Rust as well.
pub(crate) fn float_literal(value: f32) -> String {
    if value == 0.0 {
        return "0.0".to_string();
    }
    format!("{value:?}")
}
