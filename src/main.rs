mod codegen;
mod compiler;
mod hir;
mod legacy;
mod lir;
mod metadata;
mod source;
mod syntax;
mod types;

use compiler::TranspileTarget;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

#[derive(Default)]
enum OptimizationLevel {
    O0,
    #[default]
    O2,
}

impl OptimizationLevel {
    fn clang_flag(self) -> &'static str {
        match self {
            Self::O0 => "-O0",
            Self::O2 => "-O2",
        }
    }
}

fn link(llvm_ir: &str, output: &Path, optimization: OptimizationLevel) -> Result<(), String> {
    let clang = env::var_os("CLANG")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "clang".into());
    let mut child = Command::new(&clang)
        .arg(optimization.clang_flag())
        .args(["-Wno-override-module", "-x", "ir", "-", "-lm", "-o"])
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

fn output_is_source(source: &Path, output: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(source), fs::metadata(output)) {
            (Ok(source), Ok(output)) => {
                source.dev() == output.dev() && source.ino() == output.ino()
            }
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (source.canonicalize(), output.canonicalize()) {
            (Ok(source), Ok(output)) => source == output,
            _ => false,
        }
    }
}

fn read_source(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn run(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    const USAGE: &str = concat!(
        "Usage: rusk compile <source.rusk> [-O0|-O2] [-o <executable>]\n",
        "       rusk transpile <source.rusk> [--target <llvm-ir|cpp>] [--compact] [-o <output>]\n",
        "       rusk dependencies <source.rusk>\n",
        "       rusk --compat=0.1 <command> [options...]\n",
        "       rusk --version",
    );
    let command = args.next();
    let compile = match command.as_deref().and_then(|arg| arg.to_str()) {
        Some("compile") => true,
        Some("transpile") => false,
        Some("dependencies") => {
            let input = PathBuf::from(args.next().ok_or(USAGE)?);
            if args.next().is_some() {
                return Err(USAGE.into());
            }
            let program = compiler::load(&read_source(&input)?, &input)?;
            for path in program.dependencies() {
                println!("{}", path.display());
            }
            return Ok(());
        }
        Some("--version" | "-V") => {
            println!("rusk-epsilon {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(USAGE.into()),
    };
    let mut source = None;
    let mut output = None;
    let mut target = None;
    let mut compact = false;
    let mut optimization = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-o") if output.is_none() => {
                output = Some(PathBuf::from(args.next().ok_or(USAGE)?));
            }
            Some("-O0") if compile && optimization.is_none() => {
                optimization = Some(OptimizationLevel::O0);
            }
            Some("-O2") if compile && optimization.is_none() => {
                optimization = Some(OptimizationLevel::O2);
            }
            Some("--compact") if !compile && !compact => compact = true,
            Some("--target") if !compile && target.is_none() => {
                let name = args.next().ok_or(USAGE)?;
                target = Some(match name.to_str() {
                    Some("llvm-ir") => TranspileTarget::LlvmIr,
                    Some("cpp") => TranspileTarget::Cpp,
                    _ => {
                        return Err(format!(
                            "unknown transpile target {name:?}, expected llvm-ir or cpp"
                        ));
                    }
                });
            }
            Some(flag) if flag.starts_with('-') => return Err(USAGE.into()),
            _ if source.is_none() => source = Some(PathBuf::from(arg)),
            _ => return Err(USAGE.into()),
        }
    }
    let target = target.unwrap_or_default();
    if compact && !matches!(target, TranspileTarget::Cpp) {
        return Err("--compact requires --target cpp".into());
    }
    let source = source.ok_or(USAGE)?;
    if compile && output.is_none() {
        output = Some(PathBuf::from(if cfg!(windows) { "a.exe" } else { "a.out" }));
    }
    if let Some(path) = &output
        && output_is_source(&source, path)
    {
        return Err(format!(
            "output would overwrite source: {}",
            source.display()
        ));
    }
    let program = compiler::load(&read_source(&source)?, &source)?;
    if let Some(path) = &output {
        for dependency in program.dependencies().iter().skip(1) {
            if output_is_source(dependency, path) {
                return Err(format!(
                    "output would overwrite source: {}",
                    dependency.display()
                ));
            }
        }
    }
    let generated = program.transpile(target, compact)?;
    match output {
        Some(path) if compile => link(&generated, &path, optimization.unwrap_or_default()),
        Some(path) => {
            fs::write(&path, generated).map_err(|error| format!("{}: {error}", path.display()))
        }
        None => io::stdout()
            .lock()
            .write_all(generated.as_bytes())
            .map_err(|error| error.to_string()),
    }
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    let result = if args
        .peek()
        .is_some_and(|arg| arg == OsStr::new("--compat=0.1"))
    {
        args.next();
        legacy::run(args)
    } else {
        run(args).map(|()| ExitCode::SUCCESS)
    };
    match result {
        Ok(status) => status,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
