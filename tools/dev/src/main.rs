mod build_graph;
mod crate_map;
mod lint;
mod rust_project;
mod rust_view;

use std::io::Read;

use cli::fail;

const USAGE: &str = "dev COMMAND

  rust-project SYSROOT WORKSPACE
                         rust-project.json for rust-analyzer, from `bazel query --output=streamed_jsonproto` on standard input;
                         a crate written in .rt is read through a copy with its contracts blanked, in WORKSPACE/.rust-analyzer/stubs
  crates WORKSPACE       each crate of the workspace with its kind, its root and its direct dependencies, from the same query
  lint FILE...           comments and abbreviated names in .rs, .rt and .antt files, one per line as FILE:LINE:COLUMN: message";

const EXIT_FINDINGS: i32 = 1;

fn read_standard_input() -> String {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap_or_else(|error| fail(&format!("standard input: {error}")));
    text
}

fn resolve_directory(directory: &str) -> String {
    std::fs::canonicalize(directory).map(|path| path.to_string_lossy().into_owned()).unwrap_or_else(|_| directory.to_string())
}

fn read_crates() -> Vec<build_graph::Crate> {
    build_graph::read(&read_standard_input(), &resolve_directory).unwrap_or_else(|error| fail(&error))
}

fn lint_files(paths: &[String]) -> usize {
    let mut total = 0;
    for path in paths {
        let Some(language) = lint::language_of(path) else { continue };
        let text = std::fs::read_to_string(path).unwrap_or_else(|error| fail(&format!("{path}: {error}")));
        for finding in lint::check(&text, language) {
            println!("{path}:{}:{}: {}", finding.line, finding.column, finding.message);
            total += 1;
        }
    }
    total
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = arguments.first() else { fail(USAGE) };
    let operand = |position: usize| arguments.get(position).cloned().unwrap_or_else(|| fail(USAGE));
    match command.as_str() {
        "rust-project" => {
            let mut crates = read_crates();
            let workspace = resolve_directory(&operand(2));
            rust_view::write_stubs(&mut crates, &workspace).unwrap_or_else(|error| fail(&error));
            print!("{}", rust_project::write(&crates, &operand(1)));
        }
        "crates" => print!("{}", crate_map::write(&read_crates(), &resolve_directory(&operand(1)))),
        "lint" => {
            let total = lint_files(&arguments[1..]);
            if total > 0 {
                eprintln!("{total} findings");
                std::process::exit(EXIT_FINDINGS);
            }
        }
        "-h" | "--help" => println!("{USAGE}"),
        _ => fail(USAGE),
    }
}
