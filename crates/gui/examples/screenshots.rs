//! Renders every page off-screen into PNG files: `screenshots [OUT_DIR] [light|dark]`.
fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "screenshots".into());
    let dark = std::env::args().nth(2).as_deref() == Some("dark");
    lyricbridge_gui::screenshots::capture_all(std::path::Path::new(&out), dark);
}
