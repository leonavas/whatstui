//! Collects the dictionaries of `locales/ui/` into the build.

use std::path::PathBuf;

fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"));
    let root = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env("OUT_DIR"));

    println!("cargo:rerun-if-changed=build.rs");
    locales(&root, &out_dir);
}

/// Turns `locales/ui/<code>.tsv` into `$OUT_DIR/locales.rs`: one
/// `(code, name, contents)` per file, English first. A new language is a
/// new file here; nothing else in the build needs to change.
fn locales(root: &PathBuf, out_dir: &PathBuf) {
    let dir = root.join("locales").join("ui");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "tsv")).collect())
        .unwrap_or_default();
    files.sort();
    // English is the fallback: keep it first whatever the file names are.
    files.sort_by_key(|p| p.file_stem().is_none_or(|s| s != "en"));

    let mut out = String::from("pub static LANGS: &[(&str, &str, &str)] = &[\n");
    for file in files {
        let code = file.file_stem().and_then(|s| s.to_str()).expect("locale file name");
        let body = std::fs::read_to_string(&file).expect("reading a locale file");
        let name = body
            .lines()
            .find_map(|l| l.strip_prefix("# name:").map(str::trim))
            .filter(|n| !n.is_empty())
            .unwrap_or(code);
        out.push_str(&format!("    ({code:?}, {name:?}, include_str!({:?})),\n", file.display().to_string()));
    }
    out.push_str("];\n");
    std::fs::write(out_dir.join("locales.rs"), out).expect("writing the locale table");
}
