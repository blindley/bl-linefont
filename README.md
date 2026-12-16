# bl-linefont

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

## Centerline mode

By default the glyphs are outlines, so a dash is a four-segment rectangle. Set
`Options { centerline: Some(Centerline::default()), ..Options::default() }` (or pass `--centerline`
to the examples) to trace the middle of each stroke instead. Each glyph is rasterized, thinned to a
skeleton, cleaned up (short spurs removed, open ends extended out to the outline) and simplified
back to line segments. `Centerline::resolution` (default 256 pixels per line height) and
`Centerline::prune` (default 1.5 half-stroke-widths) tune it, and the settings are recorded in
`parameters.centerline`. It suits monoline fonts best; serifs and strong stroke contrast leave extra
branches. The tests cover simple shapes only (a dash and a plain bar); complex glyphs have not
been checked against real fonts yet.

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

pub struct Metrics { pub units_per_em: u32, pub baseline: f32, pub line_height: f32, /* ... */ }
pub struct Parameters { pub source_font: Option<&'static str>, pub family: Option<&'static str>,
                        pub tolerance: f32, pub charset: &'static str, /* ... */ }

pub static PARAMETERS: Parameters = /* the metadata */;
pub static METRICS: Metrics = /* the metadata */;
pub static VERTICES: [f32; VERTEX_COUNT] = [ /* every segment of every character */ ];
pub static GLYPHS: [(f32, usize, usize); GLYPH_COUNT] = [ /* (advance, start, end) per character */ ];
```

`GLYPHS` is a plain array of `(advance, start, end)` tuples, so every generated font has the same
`GLYPHS` type and several hardcoded fonts can be handled by the same code:

```rust
let (advance, start, end) = GLYPHS['A' as usize - FIRST_CHAR as usize];
for segment in VERTICES[start..end].chunks_exact(4) { /* x0, y0, x1, y1 */ }

// Works with any generated font module:
fn draw_text(vertices: &[f32], glyphs: &[(f32, usize, usize); 95], text: &str) { /* ... */ }
draw_text(&font_a::VERTICES, &font_a::GLYPHS, "Hello");
draw_text(&font_b::VERTICES, &font_b::GLYPHS, "Hello");
```

The `Metrics`, `Parameters` and `Centerline` types are still defined per generated module.

## Development

```bash
cargo test
```

The tests use a tiny synthetic font (`tests/data/TestFont.ttf`): a handful of basic checks, plus
one that compiles the generated Rust source with `rustc` (skipped if `rustc` is not on the path).

The crate uses the 2024 edition and requires Rust 1.100.1 or newer.
