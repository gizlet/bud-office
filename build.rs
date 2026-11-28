//! With `gizlet-os`, raylib-sys links a raylib built elsewhere: Gizlet
//! runtime 1's libraylib.so, in the directory GIZLET_RAYLIB_LIB names.
//!
//! It also collects every non-ASCII character in the sources into
//! `OUT_DIR/glyphs.txt`, so the font atlas starts with all the interface's
//! Chinese characters.

use std::collections::BTreeSet;
use std::path::Path;

fn collect(dir: &Path, chars: &mut BTreeSet<char>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, chars);
        } else if path.extension().is_some_and(|e| e == "rs") {
            println!("cargo:rerun-if-changed={}", path.display());
            if let Ok(text) = std::fs::read_to_string(&path) {
                chars.extend(text.chars().filter(|c| !c.is_ascii() && !c.is_control()));
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=GIZLET_RAYLIB_LIB");
    println!("cargo:rerun-if-env-changed=GIZLET_APP_VERSION");
    let mut chars = BTreeSet::new();
    collect(Path::new("src"), &mut chars);
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(Path::new(&out).join("glyphs.txt"), chars.into_iter().collect::<String>()).expect("glyphs.txt");
    if std::env::var_os("CARGO_FEATURE_GIZLET_OS").is_none() {
        return;
    }
    if let Some(dir) = std::env::var_os("GIZLET_RAYLIB_LIB") {
        println!("cargo:rustc-link-search=native={}", dir.to_string_lossy());
    }
}
