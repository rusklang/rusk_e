use crate::{
    backend::cpp,
    frontend,
    ir::{hir, lir},
};
use std::path::Path;

pub(crate) fn compile(source: &str, path: &Path) -> Result<String, String> {
    let cst = frontend::parse_cst(source, path)?;
    let ast = frontend::ast::lower(&cst);
    let hir = hir::lower(&ast, path)?;
    let lir = lir::lower(&hir);
    Ok(cpp::generate(&lir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_written_integer_through_each_stage() {
        let source = "wt 42;";
        let path = Path::new("example.rusk");
        let cst = frontend::parse_cst(source, path).unwrap();
        let ast = frontend::ast::lower(&cst);
        assert_eq!(ast.output.text, "42");
        assert_eq!((ast.output.line, ast.output.column), (1, 4));
        let hir = hir::lower(&ast, path).unwrap();
        assert_eq!(hir.output, 42);
        let lir = lir::lower(&hir);
        assert!(matches!(
            lir.entry.operations.as_slice(),
            [
                lir::Operation::Int {
                    result: lir::ValueId(0),
                    value: 42
                },
                lir::Operation::WriteInt(lir::ValueId(0))
            ]
        ));
        let cpp = compile(source, path).unwrap();
        assert!(cpp.contains("const std::int64_t v0 = 42LL;"));
        assert!(cpp.contains("std::cout << v0 << '\\n';"));
    }

    #[test]
    fn rejects_invalid_syntax_and_out_of_range_integers() {
        let path = Path::new("example.rusk");
        for source in ["", "wt42;", "wt 42", "wt 42; wt 43;", "wt 4 + 2;"] {
            let error = compile(source, path).unwrap_err();
            assert!(error.starts_with("example.rusk: syntax error:"), "{error}");
        }
        let error = compile("\nwt 9223372036854775808;", path).unwrap_err();
        assert_eq!(
            error,
            "example.rusk:2:4: integer literal out of range for Int"
        );
    }
}
