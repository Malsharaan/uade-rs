//! Generates the table of data files embedded in the executable.

use std::path::Path;
use std::{env, fs};

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, String)>) {
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        let name = format!("{rel}{}", e.file_name().to_str().unwrap());
        if e.path().is_dir() {
            walk(&e.path(), &format!("{name}/"), out);
        } else {
            out.push((name, e.path().to_str().unwrap().to_string()));
        }
    }
}

fn main() {
    let data = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("data");
    let mut files = Vec::new();
    walk(&data, "", &mut files);
    files.sort();
    let mut src = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (name, path) in files.iter().filter(|f| f.0 != "table68k") {
        src += &format!("    ({name:?}, include_bytes!({path:?})),\n");
    }
    src += "];\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("files.rs"), src).unwrap();
    println!("cargo:rerun-if-changed=data");
    println!("cargo:rerun-if-changed=build.rs");
}
