//! What each part of the app may use. The modules of `src/` are listed from the lowest up, and
//! none uses one above it: the structures know nothing of files, files nothing of documents,
//! and nothing below `ui` of the window. A module that needs something from above it wants that
//! moved down, or passed in.
//!
//! Tests are not held to it.

use std::path::{Path, PathBuf};

const ORDER: [&str; 40] = [
    // What anything may use.
    "i18n",
    "serde_compat",
    "fs_util",
    "graphics",
    "geometry",
    "theme",
    "input",
    // Of the drawing alone.
    "mechanism",
    "scheme",
    "iupac",
    "compound",
    // 3D structures, and what is made of them.
    "three_d",
    "fragments",
    "smiles",
    "thermo",
    "compute",
    "assembly",
    "scan",
    "softcore",
    "push",
    "conformer",
    "dimer",
    // How they are shown and kept.
    "view_state",
    "picture",
    "io",
    "export",
    "fatal",
    // The canvas.
    "glide",
    "widgets",
    "canvas",
    // Other programs, and the internet.
    "ole_server",
    "acauda",
    "ole",
    "update",
    "online",
    "opened",
    // An open document, and the window.
    "document",
    "recovery",
    "ui",
    "app",
];

/// The code of `text` without its comments and its test module.
fn code(text: &str) -> String {
    let tests = text
        .match_indices("#[cfg(test)]\n")
        .find(|(at, attribute)| {
            let rest = &text[at + attribute.len()..];
            let item = rest.lines().next().unwrap_or_default();
            item.contains("mod ") && item.ends_with('{')
        })
        .map_or(text.len(), |(at, _)| at);
    text[..tests]
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The top-level modules `code` names by a path from `crate`.
fn used(code: &str) -> Vec<String> {
    let name = |s: &str| -> String {
        s.trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect()
    };
    let mut found = Vec::new();
    for (at, path) in code.match_indices("crate::") {
        // `$crate` in a macro too.
        let rest = &code[at + path.len()..];
        let Some(group) = rest.strip_prefix('{') else {
            found.push(name(rest));
            continue;
        };
        let (mut depth, mut start) = (0, 0);
        for (i, c) in group.char_indices() {
            match c {
                '{' => depth += 1,
                ',' if depth == 0 => {
                    found.push(name(&group[start..]));
                    start = i + 1;
                }
                '}' if depth == 0 => {
                    found.push(name(&group[start..i]));
                    break;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
    }
    found
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Test modules in files of their own.
        let of_tests = ["test", "compat_fixtures"].iter().any(|t| name.contains(t));
        if of_tests {
            continue;
        }
        if path.is_dir() {
            sources(&path, out);
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_module_uses_one_above_it() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let rank = |module: &str| ORDER.iter().position(|m| *m == module);
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut wrong = Vec::new();
    for file in files {
        let inside = file.strip_prefix(&src).unwrap();
        let first = inside.components().next().unwrap().as_os_str();
        let module = first.to_string_lossy().trim_end_matches(".rs").to_owned();
        if ["lib", "main"].contains(&module.as_str()) {
            continue;
        }
        let Some(own) = rank(&module) else {
            wrong.push(format!("{module} is not in the order"));
            continue;
        };
        for other in used(&code(&std::fs::read_to_string(&file).unwrap())) {
            // Constants and functions of the crate itself have no rank.
            if rank(&other).is_some_and(|r| r > own) {
                wrong.push(format!("{} uses {other}", inside.display()));
            }
        }
    }
    wrong.sort();
    wrong.dedup();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn paths_are_found_in_every_form() {
    let text = "use crate::ui;\nuse crate::{app::{A, b}, io};\n// crate::scan\nfn f() { crate::ole::x() }\n#[cfg(test)]\nmod tests {\n use crate::dimer; }";
    assert_eq!(used(&code(text)), ["ui", "app", "io", "ole"]);
}
