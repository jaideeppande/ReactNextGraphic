//! rngc: compiles a React Native TSX app to one C++ file.
//!
//!     rngc App.tsx -o app.gen.cpp [--assets assets.txt] [--depfile app.d]

mod expr;
mod jsx;
mod lower;
mod style;
mod ty;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut input, mut output, mut assets, mut depfile) = (None, None, None, None);
    while let Some(a) = args.next() {
        let slot = match a.as_str() {
            "-o" => &mut output,
            "--assets" => &mut assets,
            "--depfile" => &mut depfile,
            _ if !a.starts_with('-') && input.is_none() => {
                input = Some(PathBuf::from(a));
                continue;
            }
            _ => return usage(),
        };
        match args.next() {
            Some(v) => *slot = Some(PathBuf::from(v)),
            None => return usage(),
        }
    }
    let (Some(input), Some(output)) = (input, output) else { return usage() };

    let result = match lower::compile(&input) {
        Ok(r) => r,
        Err(diagnostics) => {
            for d in &diagnostics {
                eprintln!("{d}");
            }
            eprintln!("{} error{}", diagnostics.len(), if diagnostics.len() == 1 { "" } else { "s" });
            return ExitCode::FAILURE;
        }
    };
    for w in &result.warnings {
        eprintln!("{w}");
    }

    // One "<bundle name>\t<source path>" per line, for the platform packaging step.
    let list: String = result.assets.iter().map(|(name, path)| format!("{name}\t{}\n", path.display())).collect();
    let deps: Vec<String> = result.inputs.iter().map(|p| p.display().to_string().replace(' ', "\\ ")).collect();
    let mut writes = vec![(output.clone(), result.cpp)];
    writes.extend(assets.map(|p| (p, list)));
    writes.extend(depfile.map(|p| (p, format!("{}: {}\n", output.display(), deps.join(" ")))));
    for (path, text) in writes {
        if let Err(e) = write(&path, &text) {
            eprintln!("error: cannot write {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

fn usage() -> ExitCode {
    eprintln!("usage: rngc App.tsx -o app.gen.cpp [--assets assets.txt] [--depfile app.d]");
    ExitCode::FAILURE
}
