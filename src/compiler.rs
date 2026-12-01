use crate::{backend::cpp, frontend, hir, lir};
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
        assert!(matches!(hir.output, hir::Literal::Int(42)));
        let lir = lir::lower(&hir);
        assert!(matches!(
            lir.entry.operations.as_slice(),
            [
                lir::Operation::Int {
                    result: lir::ValueId(0),
                    value: 42
                },
                lir::Operation::Write(lir::ValueId(0))
            ]
        ));
        let cpp = compile(source, path).unwrap();
        assert!(cpp.contains("const std::int64_t v0 = 42LL;"));
        assert!(cpp.contains("std::cout << v0 << '\\n';"));
    }

    #[test]
    fn lowers_written_char_through_each_stage() {
        let source = "wt 'A';";
        let path = Path::new("example.rusk");
        let cst = frontend::parse_cst(source, path).unwrap();
        let ast = frontend::ast::lower(&cst);
        assert_eq!(ast.output.text, "'A'");
        assert_eq!((ast.output.line, ast.output.column), (1, 4));
        let hir = hir::lower(&ast, path).unwrap();
        assert!(matches!(hir.output, hir::Literal::Char(b'A')));
        let lir = lir::lower(&hir);
        assert!(matches!(
            lir.entry.operations.as_slice(),
            [
                lir::Operation::Char {
                    result: lir::ValueId(0),
                    value: b'A'
                },
                lir::Operation::Write(lir::ValueId(0))
            ]
        ));
        let cpp = compile(source, path).unwrap();
        assert!(cpp.contains("const char v0 = 'A';"));
        assert!(cpp.contains("std::cout << v0 << '\\n';"));
    }

    #[test]
    fn decodes_character_escapes() {
        let path = Path::new("example.rusk");
        for (literal, value) in [
            (r"'\n'", b'\n'),
            (r"'\r'", b'\r'),
            (r"'\t'", b'\t'),
            (r"'\0'", b'\0'),
            (r"'\\'", b'\\'),
            (r"'\''", b'\''),
            (r#"'\"'"#, b'"'),
        ] {
            let source = format!("wt{literal};");
            let cst = frontend::parse_cst(&source, path).unwrap();
            let ast = frontend::ast::lower(&cst);
            let hir = hir::lower(&ast, path).unwrap();
            assert!(matches!(hir.output, hir::Literal::Char(c) if c == value));
        }
    }

    #[test]
    fn rejects_invalid_character_literals() {
        let path = Path::new("example.rusk");
        for source in ["wt '';", "wt 'ab';", "wt '\n';", "wt 'a;"] {
            let error = compile(source, path).unwrap_err();
            assert!(error.starts_with("example.rusk: syntax error:"), "{error}");
        }
        assert_eq!(
            compile("\nwt 'あ';", path).unwrap_err(),
            "example.rusk:2:4: Char requires one ASCII character"
        );
        assert_eq!(
            compile(r"wt '\q';", path).unwrap_err(),
            "example.rusk:1:4: unsupported character escape"
        );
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
