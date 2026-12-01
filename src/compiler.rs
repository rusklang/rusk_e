use crate::{codegen::llvm, hir, lir, syntax};
use std::path::Path;

pub(crate) fn transpile(source: &str, path: &Path) -> Result<String, String> {
    let cst = syntax::parse_cst(source, path)?;
    let ast = syntax::ast::lower(&cst);
    let hir = hir::lower(&ast, path)?;
    let lir = lir::lower(&hir);
    Ok(llvm::generate(&lir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_written_integer_through_each_stage() {
        let source = "wt 42;";
        let path = Path::new("example.rusk");
        let cst = syntax::parse_cst(source, path).unwrap();
        let ast = syntax::ast::lower(&cst);
        let [syntax::ast::Statement::Write(syntax::ast::Expression::Int(token))] =
            ast.statements.as_slice()
        else {
            panic!("expected a Int literal output");
        };
        assert_eq!(token.text, "42");
        assert_eq!((token.line, token.column), (1, 4));
        let hir = hir::lower(&ast, path).unwrap();
        assert!(matches!(
            hir.statements.as_slice(),
            [hir::Statement::Write(hir::Value::Int(42))]
        ));
        let lir = lir::lower(&hir);
        assert!(lir.locals.is_empty());
        assert!(matches!(
            lir.entry.operations.as_slice(),
            [
                lir::Operation::Write(lir::CharOperand::Constant(b'4')),
                lir::Operation::Write(lir::CharOperand::Constant(b'2')),
                lir::Operation::Write(lir::CharOperand::Constant(b'\n')),
            ]
        ));
        let ir = transpile(source, path).unwrap();
        assert!(ir.contains(concat!(
            "  call i32 @putchar(i32 52)\n",
            "  call i32 @putchar(i32 50)\n",
            "  call i32 @putchar(i32 10)\n",
            "  ret i32 0\n",
        )));
        assert!(!ir.contains("printf"));
    }

    #[test]
    fn lowers_written_char_through_each_stage() {
        let source = "wt 'A';";
        let path = Path::new("example.rusk");
        let cst = syntax::parse_cst(source, path).unwrap();
        let ast = syntax::ast::lower(&cst);
        let [syntax::ast::Statement::Write(syntax::ast::Expression::Char(token))] =
            ast.statements.as_slice()
        else {
            panic!("expected a Char literal output");
        };
        assert_eq!(token.text, "'A'");
        assert_eq!((token.line, token.column), (1, 4));
        let hir = hir::lower(&ast, path).unwrap();
        assert!(matches!(
            hir.statements.as_slice(),
            [hir::Statement::Write(hir::Value::Char(b'A'))]
        ));
        let lir = lir::lower(&hir);
        assert!(lir.locals.is_empty());
        assert!(matches!(
            lir.entry.operations.as_slice(),
            [
                lir::Operation::Write(lir::CharOperand::Constant(b'A')),
                lir::Operation::Write(lir::CharOperand::Constant(b'\n')),
            ]
        ));
        let ir = transpile(source, path).unwrap();
        assert!(ir.contains(concat!(
            "  call i32 @putchar(i32 65)\n",
            "  call i32 @putchar(i32 10)\n",
        )));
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
            let cst = syntax::parse_cst(&source, path).unwrap();
            let ast = syntax::ast::lower(&cst);
            let hir = hir::lower(&ast, path).unwrap();
            assert!(matches!(
                hir.statements.as_slice(),
                [hir::Statement::Write(hir::Value::Char(c))] if *c == value
            ));
        }
    }

    #[test]
    fn allows_a_program_with_only_a_declaration() {
        let ir = transpile("let x = 1;", Path::new("example.rusk")).unwrap();
        assert!(ir.contains("store i64 1, ptr %slot0"));
        assert!(!ir.contains("call i32 @putchar"));
    }

    #[test]
    fn reports_invalid_bindings_at_the_variable_name() {
        let path = Path::new("example.rusk");
        for (source, expected) in [
            ("wt x;", "example.rusk:1:4: undefined variable 'x'"),
            ("x = 1;", "example.rusk:1:1: undefined variable 'x'"),
            ("let x = x;", "example.rusk:1:9: undefined variable 'x'"),
            (
                "let x = 1;\nlet x = 2;",
                "example.rusk:2:5: duplicate variable 'x'",
            ),
            (
                "let x = 1;\nx = 'A';",
                "example.rusk:2:1: cannot assign Char to 'x' of type Int",
            ),
        ] {
            assert_eq!(transpile(source, path).unwrap_err(), expected);
        }
    }

    #[test]
    fn rejects_invalid_character_literals() {
        let path = Path::new("example.rusk");
        for source in ["wt '';", "wt 'ab';", "wt '\n';", "wt 'a;"] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.starts_with("example.rusk: syntax error:"), "{error}");
        }
        assert_eq!(
            transpile("\nwt 'あ';", path).unwrap_err(),
            "example.rusk:2:4: Char requires one ASCII character"
        );
        assert_eq!(
            transpile(r"wt '\q';", path).unwrap_err(),
            "example.rusk:1:4: unsupported character escape"
        );
    }

    #[test]
    fn rejects_invalid_syntax_and_out_of_range_integers() {
        let path = Path::new("example.rusk");
        for source in ["", "wt42;", "wt 42", "wt 4 + 2;"] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.starts_with("example.rusk: syntax error:"), "{error}");
        }
        let error = transpile("\nwt 9223372036854775808;", path).unwrap_err();
        assert_eq!(
            error,
            "example.rusk:2:4: integer literal out of range for Int"
        );
    }
}
