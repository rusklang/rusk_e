use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=rusk.par");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    parol::build::Builder::with_explicit_output_dir(&out)
        .grammar_file("rusk.par")
        .parser_output_file("rusk_parser.rs")
        .actions_output_file("rusk_grammar_trait.rs")
        .user_type_name("RuskGrammar")
        .user_trait_module_name("frontend::rusk_grammar")
        .trim_parse_tree()
        .generate_parser()?;

    // The generated files are included inside modules.
    for name in ["rusk_parser.rs", "rusk_grammar_trait.rs"] {
        let path = out.join(name);
        let text = fs::read_to_string(&path)?;
        let text = text
            .lines()
            .filter(|line| !line.starts_with("#!["))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(path, text)?;
    }
    Ok(())
}
