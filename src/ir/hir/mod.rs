use crate::frontend::ast;
use std::path::Path;

pub(crate) struct Program {
    pub(crate) output: i64,
}

pub(crate) fn lower(ast: &ast::Program, path: &Path) -> Result<Program, String> {
    let literal = &ast.output;
    let output = literal.text.parse::<i64>().map_err(|_| {
        format!(
            "{}:{}:{}: integer literal out of range for Int",
            path.display(),
            literal.line,
            literal.column,
        )
    })?;
    Ok(Program { output })
}
