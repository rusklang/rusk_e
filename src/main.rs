mod backend;
mod compiler;
mod frontend;
mod hir;
mod lir;

use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

fn link(llvm_ir: &str, output: &Path) -> Result<(), String> {
    let clang = env::var_os("CLANG")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "clang".into());
    let mut child = Command::new(&clang)
        .args(["-Wno-override-module", "-x", "ir", "-", "-o"])
        .arg(output)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start {clang:?}: {error}"))?;
    let write_result = child.stdin.take().unwrap().write_all(llvm_ir.as_bytes());
    let status = child
        .wait()
        .map_err(|error| format!("could not wait for {clang:?}: {error}"))?;
    if !status.success() {
        return Err(format!(
            "{clang:?} failed to build {}: {status}",
            output.display()
        ));
    }
    write_result.map_err(|error| format!("could not send LLVM IR to {clang:?}: {error}"))
}

fn run() -> Result<(), String> {
    const USAGE: &str = concat!(
        "Usage: rusk compile <source.rusk> [-o <executable>]\n",
        "       rusk transpile <source.rusk> [-o <output.ll>]",
    );
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let compile = match command.as_deref().and_then(|arg| arg.to_str()) {
        Some("compile") => true,
        Some("transpile") => false,
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(USAGE.into()),
    };
    let source = PathBuf::from(args.next().ok_or(USAGE)?);
    let output = match args.next() {
        None if compile => Some(PathBuf::from(if cfg!(windows) { "a.exe" } else { "a.out" })),
        None => None,
        Some(flag) if flag == "-o" => Some(PathBuf::from(args.next().ok_or(USAGE)?)),
        _ => return Err(USAGE.into()),
    };
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    let input =
        fs::read_to_string(&source).map_err(|error| format!("{}: {error}", source.display()))?;
    if let Some(path) = &output
        && let (Ok(source_path), Ok(output_path)) = (source.canonicalize(), path.canonicalize())
        && source_path == output_path
    {
        return Err(format!(
            "output would overwrite source: {}",
            source.display()
        ));
    }
    let llvm_ir = compiler::transpile(&input, &source)?;
    match output {
        Some(path) if compile => link(&llvm_ir, &path),
        Some(path) => {
            fs::write(&path, llvm_ir).map_err(|error| format!("{}: {error}", path.display()))
        }
        None => io::stdout()
            .lock()
            .write_all(llvm_ir.as_bytes())
            .map_err(|error| error.to_string()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
