use crate::{
    source::SourceFiles,
    syntax::{self, ast, literal::decode_str},
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Loaded {
    pub(super) ast: ast::Program,
    pub(super) sources: SourceFiles,
    pub(super) dependencies: Vec<PathBuf>,
}

pub(super) fn load(source: &str, path: &Path) -> Result<Loaded, String> {
    let mut loader = Loader {
        loaded: Loaded {
            ast: ast::Program {
                statements: Vec::new(),
                functions: Vec::new(),
                library_types: Vec::new(),
                type_declarations: Vec::new(),
                interactive: false,
            },
            sources: SourceFiles::default(),
            dependencies: Vec::new(),
        },
        tuple_arities: Default::default(),
        explicit_modules: HashSet::new(),
        active: Vec::new(),
        finished: HashSet::new(),
    };
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    loader.expand(source, Some(path), canonical)?;
    super::stdlib::append(
        &mut loader.loaded.ast,
        &mut loader.loaded.sources,
        &loader.explicit_modules,
        loader.tuple_arities,
    )?;
    Ok(loader.loaded)
}

struct Loader {
    tuple_arities: std::collections::BTreeSet<usize>,
    loaded: Loaded,
    explicit_modules: HashSet<&'static str>,
    active: Vec<PathBuf>,
    finished: HashSet<PathBuf>,
}

impl Loader {
    fn expand(
        &mut self,
        source: &str,
        display_path: Option<&Path>,
        canonical: PathBuf,
    ) -> Result<(), String> {
        let module = super::stdlib::bundled_module(source);
        if let Some(module) = module {
            self.explicit_modules.insert(module.path);
        }
        let file = self.loaded.sources.add(
            display_path.unwrap_or(&canonical).to_owned(),
            Some(source.to_owned()),
        );
        self.loaded.dependencies.push(canonical.clone());
        self.active.push(canonical);

        let cst = syntax::parse_cst(source, self.loaded.sources.path(file))?;
        let unit = ast::lower(&cst, file, &self.loaded.sources)?;
        if let Some(position) = unit.interactive {
            if self.active.len() != 1 {
                return Err(position.diagnostic(
                    &self.loaded.sources,
                    "'#interactive' is only allowed in the entry file",
                ));
            }
            self.loaded.ast.interactive = true;
        }
        self.tuple_arities.extend(unit.tuple_arities);
        for item in unit.items {
            if let Some(module) = module {
                module.declare(item, &mut self.loaded.ast)?;
                continue;
            }
            match item {
                ast::Item::Include(path) => self.include(&path)?,
                ast::Item::Statement(ast::Statement::TypeDeclaration(alias)) => {
                    self.loaded.ast.type_declarations.push(alias)
                }
                ast::Item::Statement(statement) => self.loaded.ast.statements.push(statement),
                ast::Item::Function(function) => self.loaded.ast.functions.push(function),
            }
        }

        self.finished
            .insert(self.active.pop().expect("active source file"));
        Ok(())
    }

    fn include(&mut self, literal: &ast::Lexeme) -> Result<(), String> {
        let label = |message: String| literal.position.diagnostic(&self.loaded.sources, message);
        let bytes = decode_str(&literal.text).map_err(|error| label(error.to_owned()))?;
        let name = String::from_utf8(bytes).expect("string literal contains only ASCII");
        let current = self.active.last().expect("include occurs in a source file");
        let path = current
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(name);
        let canonical = path
            .canonicalize()
            .map_err(|error| label(format!("could not include {}: {error}", path.display())))?;

        if let Some(start) = self.active.iter().position(|active| active == &canonical) {
            let cycle = self.active[start..]
                .iter()
                .chain(std::iter::once(&canonical))
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(" -> ");
            return Err(label(format!("include cycle: {cycle}")));
        }
        if self.finished.contains(&canonical) {
            return Ok(());
        }
        let source = fs::read_to_string(&canonical)
            .map_err(|error| label(format!("could not read {}: {error}", canonical.display())))?;
        self.expand(&source, None, canonical)
    }
}
