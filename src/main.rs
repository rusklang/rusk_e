mod cpp;
mod syntax;

use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

fn compile(source: &str) -> Result<String, String> {
    cpp::generate(&syntax::parse(source)?)
}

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
    let cpp = compile(&input).map_err(|error| format!("{}:{error}", source.display()))?;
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

#[cfg(test)]
mod tests {
    use super::compile;

    #[test]
    fn copying_values_and_borrowing_captures_use_distinct_cpp_operations() {
        let cpp = compile(include_str!("../examples/copy_and_capture.rusk")).unwrap();
        assert!(cpp.lines().any(|line| {
            line.trim_start().starts_with("auto rusk_copied_") && line.contains(" = rusk_original_")
        }));
        assert!(cpp.contains("= [&](std::vector<Int> rusk_values_"));
        assert!(cpp.contains("= [&](Int rusk_amount_"));
        assert!(cpp.contains("rusk_add(rusk_total_"));
    }

    #[test]
    fn out_of_scope_names_and_invalid_argument_types_are_rejected() {
        assert!(
            compile("{ let value = 1; }\nwt value;")
                .unwrap_err()
                .starts_with("2: unknown name 'value'")
        );
        assert!(
            compile("fn update(v: Vec<Int>) { v[0] = 4; }\nupdate(2);")
                .unwrap_err()
                .starts_with("2: expected Vec<Int>, found Int")
        );
        assert!(
            compile("{ fn local() {} }\nlocal();")
                .unwrap_err()
                .starts_with("2: unknown name 'local'")
        );
    }
}
