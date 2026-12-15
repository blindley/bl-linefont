# bl_linefont

Load a TrueType font directly as **line segments**. Use the data as it is, or save it as JSON
or Rust source. Handy for stroke-style text with `GL_LINES`, wireframe UIs, plotters and the like.

```rust
use bl_linefont::{LineFont, Options};

// Convert a font (the printable ASCII characters).
let font = LineFont::from_ttf_file("MyFont.ttf", &Options::default())?;

// Use the data directly...
for [x0, y0, x1, y1] in font.segments('A') {
    // draw a line from (x0, y0) to (x1, y1)
}
let text = font.layout_text("Hello\nWorld"); // text.vertices: x0, y0, x1, y1 per segment

// ...or save it.
font.save_json("my_font.json")?;
font.save_rust("my_font.rs")?;

// JSON files load straight back.
let again = LineFont::load_json("my_font.json")?;
```

Also available: `LineFont::from_ttf_bytes(&bytes, &options)` and `LineFont::from_json_str(text)`.

## Examples

```bash
# Convert from the command line (the extension picks JSON or Rust).
cargo run --example convert -- MyFont.ttf my_font.json

# A window showing sample text, built on the `chad` crate (winit + wgpu).
cargo run --release --example viewer -- MyFont.ttf
cargo run --release --example viewer -- A.ttf B.ttf --text "Hello\nWorld" --size 80 --guides
```

The viewer takes `.ttf` files directly and converts them with this library on startup (no JSON
involved). The name of the current font is shown at the top. Options: `--text`, `--text-file`,
`--size` (pixels per line), `--guides`, and the converter settings `--tolerance`, `--line-gap`
and `--metrics`.

| Key / mouse | Action |
|-------------|--------|
| `Right` or `Space` | next font (wraps around) |
| `Left` | previous font |
| mouse wheel, `+` / `-` | zoom |
| left-drag | pan |
| `G` | toggle line-box and baseline guides |
| `R` | reset the view |
| `Esc` | quit |

## Options

| Field | Default | Meaning |
|-------|---------|---------|
| `metrics` | `Hhea` | which table supplies ascent, descent and leading (`Hhea`, `Typo`, `Win`) |
| `line_gap_em` | font's own | override the leading, as a fraction of the em (e.g. `Some(0.2)`) |
| `tolerance` | `0.001` | max distance between a curve and its segments, in line heights |
| `precision` | `5` | decimal places kept in every float (at most 9) |
| `face_index` | `0` | which font to use in a `.ttc` collection |

## Coordinates

Everything is in **line heights**. One line of text, leading included, is exactly `1.0` tall, so
the next line is drawn by **adding 1.0 to y**. x grows right and y grows **down**. The line box
spans `y = 0` to `y = 1`; the leading is split evenly above and below the text and the baseline is
at `metrics.baseline`. x = 0 is the glyph's pen origin; advance to the next character with
`Glyph::advance`. Kerning is not included.

## Data layout

```rust
pub struct LineFont {
    pub parameters: Parameters,   // how it was made: source font, family, tolerance, charset, ...
    pub metrics: Metrics,         // line_height (1.0), baseline, ascent, descent, leading, em, ...
    pub vertices: Vec<f32>,       // ONE flat array: x0, y0, x1, y1 per segment, all characters
    pub glyphs: Vec<Glyph>,       // one per ASCII char 32..=126, indexed by char - FIRST_CHAR
}
pub struct Glyph { pub advance: f32, pub start: usize, pub end: usize }
```

A character owns `vertices[start..end]` (`end` exclusive, `(end - start) / 4` segments). A
character the font lacks has advance `0.0` and `start == end`; `has_glyph(ch)` tells them apart.

## JSON

```json
{
  "format": "linefont", "version": 2, "description": "...",
  "parameters": { "source_font": "MyFont.ttf", "family": "...", "metrics_source": "hhea",
                  "tolerance": 0.001, "precision": 5, "charset": " !\"#...", ... },
  "metrics": { "line_height": 1.0, "baseline": 0.80668, "ascent": ..., "scale": ..., ... },
  "first_char": 32,
  "vertices": [ 0.1, 0.2, 0.3, 0.4,  ... ],
  "glyphs": [ {"advance": 0.3, "start": 0, "end": 0}, ... ]
}
```

One flat `vertices` array and a `glyphs` array of structs: the same shape as the Rust. Version 1
files (one array per character) are rejected with a message asking you to regenerate them.

## Generated Rust

`save_rust` writes a standalone module with **no dependencies**, not even on this crate. Add it
with `mod my_font;` (it begins with an inner attribute, so use it as a module, not `include!`):

```rust
pub const FIRST_CHAR: u8 = 32;
pub const GLYPH_COUNT: usize = 95;
pub const VERTEX_COUNT: usize = 16940;

pub struct Glyph { pub advance: f32, pub start: usize, pub end: usize }
pub struct Metrics { pub units_per_em: u32, pub baseline: f32, pub line_height: f32, /* ... */ }
pub struct Parameters { pub source_font: Option<&'static str>, pub family: Option<&'static str>,
                        pub tolerance: f32, pub charset: &'static str, /* ... */ }

pub static PARAMETERS: Parameters = /* the metadata */;
pub static METRICS: Metrics = /* the metadata */;
pub static VERTICES: [f32; VERTEX_COUNT] = [ /* every segment of every character */ ];
pub static GLYPHS: [Glyph; GLYPH_COUNT] = [ /* advance, start, end per character */ ];
```

```rust
let g = GLYPHS['A' as usize - FIRST_CHAR as usize];
for segment in VERTICES[g.start..g.end].chunks_exact(4) { /* x0, y0, x1, y1 */ }
```

## Development

```bash
cargo test
```

The tests use a tiny synthetic font (`tests/data/TestFont.ttf`): a handful of basic checks, plus
one that compiles the generated Rust source with `rustc` (skipped if `rustc` is not on the path).

The library itself needs Rust 1.71 or newer. Building the examples, and therefore running
`cargo test` in this repository, needs Rust 1.87 or newer, because the viewer example's
`chad` dev-dependency does.
