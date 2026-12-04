use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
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
    Ok(())
}
