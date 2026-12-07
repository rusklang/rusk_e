use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compiler_identity();
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let inputs = ["rusk.par", "build.rs", "Cargo.lock"].map(fs::read);
    let mut stamp = Vec::new();
    for input in inputs {
        let bytes = input?;
        stamp.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        stamp.extend_from_slice(&bytes);
    }
    let stamp_path = out.join("parser-inputs");
    if [
        "rusk_parser.rs",
        "rusk_grammar_trait.rs",
        "parol_modules.rs",
    ]
    .iter()
    .all(|name| out.join(name).is_file())
        && fs::read(&stamp_path).is_ok_and(|previous| previous == stamp)
    {
        return Ok(());
    }
    parol::build::Builder::with_explicit_output_dir(&out)
        .grammar_file("rusk.par")
        .parser_output_file("rusk_parser.rs")
        .actions_output_file("rusk_grammar_trait.rs")
        .user_type_name("RuskGrammar")
        .user_trait_module_name("syntax::parser::rusk_grammar")
        .range()
        .trim_parse_tree()
        .generate_parser()?;

    // Load the generated files as modules so their inner lint attributes remain valid.
    fs::write(
        out.join("parol_modules.rs"),
        concat!(
            "#[allow(warnings)]\n",
            "#[path = \"rusk_grammar_trait.rs\"]\n",
            "pub(super) mod rusk_grammar_trait;\n",
            "#[allow(warnings)]\n",
            "#[path = \"rusk_parser.rs\"]\n",
            "mod rusk_parser;\n",
        ),
    )?;
    fs::write(stamp_path, stamp)?;
    Ok(())
}

fn compiler_identity() {
    use std::{path::Path, process::Command};

    fn git(args: &[&str]) -> Option<String> {
        let result = Command::new("git")
            .arg("--no-optional-locks")
            .args(args)
            .output()
            .ok()?;
        result.status.success().then(|| {
            String::from_utf8_lossy(&result.stdout)
                .trim_end()
                .to_owned()
        })
    }

    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let is_checkout =
        git(&["rev-parse", "--show-toplevel"]).is_some_and(|path| Path::new(&path) == root);
    let mut revision = String::new();
    let mut modified = false;
    if is_checkout {
        if let (Some(head), Some(status)) = (
            git(&["rev-parse", "--verify", "HEAD"]),
            git(&["status", "--porcelain", "--untracked-files=normal"]),
        ) {
            revision = head;
            modified = !status.is_empty();
        }
        let mut paths = vec![
            "HEAD".to_owned(),
            "index".to_owned(),
            "packed-refs".to_owned(),
        ];
        if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
            paths.push(branch);
        }
        for name in paths {
            if let Some(path) = git(&["rev-parse", "--git-path", &name])
                && Path::new(&path).exists()
            {
                println!("cargo:rerun-if-changed={path}");
            }
        }
    }
    for path in [
        ".github",
        "build.rs",
        "Cargo.toml",
        "Cargo.lock",
        "rusk.par",
        "src",
        "lib",
        "tests",
        "tools",
        "examples",
        "verification",
        "compatibility",
        "docs",
        "README.md",
        "AGENTS.md",
        "LICENSE",
        "LICENSE-MIT-0",
        ".gitignore",
        ".gitattributes",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rustc-env=RUSK_BUILD_REVISION={revision}");
    println!("cargo:rustc-env=RUSK_BUILD_MODIFIED={modified}");
}
