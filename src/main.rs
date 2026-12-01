mod backend;
mod compiler;
mod frontend;
mod hir;
mod lir;

use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

fn run() -> Result<(), String> {
    const USAGE: &str = "Usage: rusk compile <source.rusk> [-o <output.cpp>]";
    let mut args = env::args_os().skip(1);
    let command = args.next();
    if matches!(
        command.as_deref().and_then(|arg| arg.to_str()),
        Some("--help" | "-h")
    ) {
        println!("{USAGE}");
        return Ok(());
    }
    if command.as_deref().and_then(|arg| arg.to_str()) != Some("compile") {
        return Err(USAGE.into());
    }
    let source = PathBuf::from(args.next().ok_or(USAGE)?);
    let output = match args.next() {
        None => None,
        Some(flag) if flag == "-o" => Some(PathBuf::from(args.next().ok_or(USAGE)?)),
        _ => return Err(USAGE.into()),
    };
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    let input =
        fs::read_to_string(&source).map_err(|error| format!("{}: {error}", source.display()))?;
    let cpp = compiler::compile(&input, &source)?;
    if let Some(path) = output {
        fs::write(&path, cpp).map_err(|error| format!("{}: {error}", path.display()))
    } else {
        io::stdout()
            .lock()
            .write_all(cpp.as_bytes())
            .map_err(|error| error.to_string())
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
