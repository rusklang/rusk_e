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
        assert_eq!(ast.output.text, "42");
        assert_eq!((ast.output.line, ast.output.column), (1, 4));
        let hir = hir::lower(&ast, path).unwrap();
        assert!(matches!(hir.output, hir::Literal::Int(42)));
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
        assert_eq!(ast.output.text, "'A'");
        assert_eq!((ast.output.line, ast.output.column), (1, 4));
        let hir = hir::lower(&ast, path).unwrap();
        assert!(matches!(hir.output, hir::Literal::Char(b'A')));
        let lir = lir::lower(&hir);
        assert_eq!(lir.locals, [lir::Type::Char]);
        assert!(matches!(
            lir.entry.operations.as_slice(),
            [
                lir::Operation::Assign {
                    destination: lir::LocalId(0),
                    value: lir::Operand::Char(b'A'),
                },
                lir::Operation::Write(lir::CharOperand::Local(lir::LocalId(0))),
                lir::Operation::Write(lir::CharOperand::Constant(b'\n')),
            ]
        ));
        let ir = transpile(source, path).unwrap();
        assert!(ir.contains("store i8 65, ptr %slot0"));
        assert!(ir.contains("%char1 = zext i8 %v1 to i32"));
        assert!(ir.contains(concat!(
            "  call i32 @putchar(i32 %char1)\n",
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
            assert!(matches!(hir.output, hir::Literal::Char(c) if c == value));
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
        for source in ["", "wt42;", "wt 42", "wt 42; wt 43;", "wt 4 + 2;"] {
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
