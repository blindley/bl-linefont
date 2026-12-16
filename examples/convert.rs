//! Convert a font from the command line. The output format follows the file extension:
//!
//! ```text
//! cargo run --example convert -- MyFont.ttf my_font.json
//! cargo run --example convert -- MyFont.ttf my_font.rs --tolerance 0.002 --line-gap 0.2
//! ```
//!
//! Options: `--metrics hhea|typo|win`, `--line-gap EM`, `--tolerance T`, `--precision N`, and
//! `--centerline` (trace the middle of each stroke instead of its outline) with `--resolution PX`
//! and `--prune R`.

use std::path::PathBuf;
use std::process::ExitCode;

use bl_linefont::{Centerline, LineFont, Options};

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let font_path = PathBuf::from(
        args.next()
            .ok_or("usage: convert FONT.ttf OUTPUT.(json|rs) [options]")?,
    );
    let output = PathBuf::from(args.next().ok_or("missing output path (.json or .rs)")?);

    let mut options = Options::default();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--metrics" => options.metrics = value()?.parse().map_err(|e| format!("{e}"))?,
            "--line-gap" => {
                options.line_gap_em = Some(value()?.parse().map_err(|e| format!("{e}"))?)
            }
            "--tolerance" => options.tolerance = value()?.parse().map_err(|e| format!("{e}"))?,
            "--precision" => options.precision = value()?.parse().map_err(|e| format!("{e}"))?,
            "--centerline" => {
                options.centerline.get_or_insert_with(Centerline::default);
            }
            "--resolution" => {
                let v = value()?.parse().map_err(|e| format!("{e}"))?;
                options
                    .centerline
                    .get_or_insert_with(Centerline::default)
                    .resolution = v;
            }
            "--prune" => {
                let v = value()?.parse().map_err(|e| format!("{e}"))?;
                options
                    .centerline
                    .get_or_insert_with(Centerline::default)
                    .prune = v;
            }
            other => return Err(format!("unknown option {other}")),
        }
    }

    let font = LineFont::from_ttf_file(&font_path, &options).map_err(|e| e.to_string())?;
    match output.extension().and_then(|e| e.to_str()) {
        Some("json") => font.save_json(&output),
        Some("rs") => font.save_rust(&output),
        _ => return Err("output must end in .json or .rs".to_string()),
    }
    .map_err(|e| e.to_string())?;

    println!("Wrote {}", output.display());
    println!(
        "  glyphs: {}, segments: {}",
        font.parameters.charset.chars().count(),
        font.segment_count()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}
