use std::collections::BTreeSet;
use std::path::Path;
use std::{env, fs};

const BASE_CSS: &str = "\n\
    *, *::before, *::after { box-sizing: border-box; }\n\
    body { margin: 0; }\n\
    a { color: inherit; text-decoration: none; }\n\
    input, button { font: inherit; }\n\
    button { cursor: pointer; }\n\n";

fn extract_pc_literals(src: &str, out: &mut BTreeSet<String>) {
    for (idx, _) in src.match_indices("pc!(") {
        if src[..idx].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        if let Some(rest) = src[idx + 4..].trim_start().strip_prefix('"') {
            let mut escaped = false;
            if let Some(end) = rest.find(|c| {
                let hit = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                hit
            }) {
                out.insert(rest[..end].to_string());
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/main.rs");
    let src = fs::read_to_string("src/main.rs").expect("failed to read src/main.rs");

    let mut literals = BTreeSet::new();
    extract_pc_literals(&src, &mut literals);

    let mut css = pliego_css_compiler::emit_seed_theme();
    css.push_str(BASE_CSS);

    for raw in literals {
        let parsed = pliego_css_parser::parse_style_list(&raw)
            .unwrap_or_else(|e| panic!("PliegoCSS parse error in `{raw}`: {e}"));
        let semantic = pliego_css_compiler::lower_style(&parsed)
            .unwrap_or_else(|e| panic!("PliegoCSS lower error in `{raw}`: {e}"));
        let emitted = pliego_css_compiler::emit_css(&semantic)
            .unwrap_or_else(|e| panic!("PliegoCSS emit error in `{raw}`: {e}"));
        css.push_str(&emitted);
        css.push('\n');
    }

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");
    fs::write(Path::new(&out_dir).join("pliego.css"), css).expect("failed to write pliego.css");
}
