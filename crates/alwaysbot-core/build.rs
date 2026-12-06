//! Builds the list of character packs that ship inside the program: every
//! folder in the repository's `characters/` folder, with its manifest and
//! pictures.

use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut code = String::from("pub(crate) const BUILT_IN: &[(&str, PackFiles)] = &[\n");
    let mut packs: Vec<_> = fs::read_dir(&root)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    packs.sort();
    for pack in packs.iter().filter(|path| path.is_dir()) {
        println!("cargo:rerun-if-changed={}", pack.display());
        let id = pack
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let _ = writeln!(code, "    ({id:?}, &[");
        let mut files: Vec<_> = fs::read_dir(pack)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        files.sort();
        // Only what the pet needs: the manifest and pictures. Read-me,
        // licence and preview files stay in the repository.
        let wanted = |path: &Path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let upper = name.to_ascii_uppercase();
            path.is_file()
                && !upper.starts_with("README")
                && !upper.starts_with("LICENSE")
                && !upper.starts_with("PREVIEW")
        };
        for file in files.iter().filter(|path| wanted(path)) {
            println!("cargo:rerun-if-changed={}", file.display());
            let name = file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let full = file.canonicalize().unwrap_or_else(|_| file.clone());
            let _ = writeln!(
                code,
                "        ({name:?}, include_bytes!({:?})),",
                full.display().to_string()
            );
        }
        code.push_str("    ]),\n");
    }
    code.push_str("];\n");
    let out =
        Path::new(&env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("characters.rs");
    fs::write(out, code).expect("the build folder is writable");
}
