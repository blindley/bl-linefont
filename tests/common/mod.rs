//! Shared helpers. The fixture `tests/data/TestFont.ttf` has an em of 1000 units, ascent 800,
//! descent 200 and line gap 200, so one line is 1200 font units.
//!
//! * space: advance 300, no outline
//! * `A`: advance 600, a square from (100, 0) to (500, 700)
//! * `B`: advance 600, a closed contour with one quadratic curve (0,0) - (250,600) - (500,0)
#![allow(dead_code)]

use bl_linefont::{LineFont, Options};

pub const FIXTURE: &str = "tests/data/TestFont.ttf";

/// Line heights per font unit for the fixture (1 / 1200).
pub const SCALE: f32 = 1.0 / 1200.0;
/// Baseline of the fixture: half the leading plus the ascent, in line heights.
pub const BASELINE: f32 = (100.0 + 800.0) / 1200.0;

pub fn fixture(options: &Options) -> LineFont {
    LineFont::from_ttf_file(FIXTURE, options).expect("fixture converts")
}

pub fn default_fixture() -> LineFont {
    fixture(&Options::default())
}

pub fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

/// A unique scratch directory under the target dir for tests that write files.
pub fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
