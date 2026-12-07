mod source_loader;
mod stdlib;

use crate::{
    codegen::{cpp, llvm},
    hir, lir,
};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) enum TranspileTarget {
    #[default]
    LlvmIr,
    Cpp,
}

pub(crate) struct Compilation(source_loader::Loaded);

pub(crate) fn load(source: &str, path: &Path) -> Result<Compilation, String> {
    source_loader::load(source, path).map(Compilation)
}

impl Compilation {
    pub(crate) fn dependencies(&self) -> &[PathBuf] {
        &self.0.dependencies
    }

    pub(crate) fn transpile(
        &self,
        target: TranspileTarget,
        compact: bool,
    ) -> Result<String, String> {
        let hir = hir::lower(&self.0.ast, &self.0.sources)?;
        let lir = lir::lower(&hir, &self.0.sources)?;
        Ok(match target {
            TranspileTarget::LlvmIr => llvm::generate(&lir, &self.0.sources),
            TranspileTarget::Cpp => cpp::generate(&lir, &self.0.sources, compact),
        })
    }
}

#[cfg(test)]
fn transpile(source: &str, path: &Path) -> Result<String, String> {
    load(source, path)?.transpile(TranspileTarget::LlvmIr, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax;

    #[test]
    fn lowers_written_integer_through_each_stage() {
        let source = "wt 42;";
        let path = Path::new("example.rusk");
        let compilation = load(source, path).unwrap();
        let ast = &compilation.0.ast;
        let [syntax::ast::Statement::Write(values, _)] = ast.statements.as_slice() else {
            panic!("expected an output statement");
        };
        let [syntax::ast::Expression::Number(token)] = values.as_slice() else {
            panic!("expected a Int literal output");
        };
        assert_eq!(token.text, "42");
        assert_eq!((token.position.line, token.position.column), (1, 4));
        let hir = hir::lower(ast, &compilation.0.sources).unwrap();
        assert!(matches!(
            hir.statements.as_slice(),
            [hir::Statement::Write(values, _)] if matches!(values.as_slice(), [hir::OutputValue { value: hir::Value::Int(42), writer: None }])
        ));
        let lir = lir::lower(&hir, &compilation.0.sources).unwrap();
        assert!(lir.entry.locals.is_empty());
        assert!(matches!(
            lir.entry.blocks[0].operations.as_slice(),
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
        let compilation = load(source, path).unwrap();
        let ast = &compilation.0.ast;
        let [syntax::ast::Statement::Write(values, _)] = ast.statements.as_slice() else {
            panic!("expected an output statement");
        };
        let [syntax::ast::Expression::Char(token)] = values.as_slice() else {
            panic!("expected a Char literal output");
        };
        assert_eq!(token.text, "'A'");
        assert_eq!((token.position.line, token.position.column), (1, 4));
        let hir = hir::lower(ast, &compilation.0.sources).unwrap();
        assert!(matches!(
            hir.statements.as_slice(),
            [hir::Statement::Write(values, _)] if matches!(values.as_slice(), [hir::OutputValue { value: hir::Value::Char(b'A'), writer: None }])
        ));
        let lir = lir::lower(&hir, &compilation.0.sources).unwrap();
        assert!(lir.entry.locals.is_empty());
        assert!(matches!(
            lir.entry.blocks[0].operations.as_slice(),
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
            let compilation = load(&source, path).unwrap();
            let ast = &compilation.0.ast;
            let hir = hir::lower(ast, &compilation.0.sources).unwrap();
            assert!(matches!(
                hir.statements.as_slice(),
                [hir::Statement::Write(values, _)] if matches!(values.as_slice(), [hir::OutputValue { value: hir::Value::Char(c), writer: None }] if *c == value)
            ));
        }
    }

    #[test]
    fn lowers_integer_variable_output_to_a_runtime_call() {
        let ir = transpile("let x = 12; wt x; x = 0; wt x;", Path::new("example.rusk")).unwrap();
        assert!(ir.contains(concat!(
            "  store i64 12, ptr %slot0\n",
            "  %v0 = load i64, ptr %slot0\n",
            "  call void @rusk.fn.0(i64 %v0)\n",
            "  call i32 @putchar(i32 10)\n",
            "  store i64 0, ptr %slot0\n",
            "  %v1 = load i64, ptr %slot0\n",
            "  call void @rusk.fn.0(i64 %v1)\n",
        )));
        assert_eq!(ir.matches("define internal void").count(), 2);
        assert!(ir.contains("br i1 "));
        assert!(ir.contains("udiv i64 "));
        assert!(ir.contains("urem i64 "));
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
    fn keeps_checked_arithmetic_in_the_lir_for_constant_operands() {
        let source = "wt 1 + 2 - 3;";
        let path = Path::new("example.rusk");
        let compilation = load(source, path).unwrap();
        let ast = &compilation.0.ast;
        let hir = hir::lower(ast, &compilation.0.sources).unwrap();
        let lir = lir::lower(&hir, &compilation.0.sources).unwrap();
        let blocks = &lir.entry.blocks;
        assert!(matches!(
            blocks[0].operations.as_slice(),
            [lir::Operation::CheckedBinary {
                op: lir::CheckedOp::Add,
                left: lir::Operand::Int(1),
                right: lir::Operand::Int(2),
                ..
            }]
        ));
        assert!(matches!(
            blocks[1].terminator,
            lir::Terminator::Fail(lir::RuntimeError::IntegerOverflow(position))
                if (position.line, position.column) == (1, 6)
        ));
        assert!(matches!(
            blocks[2].operations.as_slice(),
            [lir::Operation::CheckedBinary {
                op: lir::CheckedOp::Subtract,
                left: lir::Operand::Local(_),
                right: lir::Operand::Int(3),
                ..
            }]
        ));
    }

    #[test]
    fn diagnoses_bad_arithmetic_operands_and_negative_literals() {
        let path = Path::new("example.rusk");
        for (source, expected) in [
            (
                "wt 1 + 'x';",
                "example.rusk:1:6: unsupported operand types for '+': Int and Char",
            ),
            ("wt 'x' * 1;", "example.rusk:1:8: '*' requires Int operands"),
            ("wt 1 / 'x';", "example.rusk:1:6: '/' requires Int operands"),
            ("wt 1 % 'x';", "example.rusk:1:6: '%' requires Int operands"),
            (
                "wt -'x';",
                "example.rusk:1:4: unary '-' requires an Int operand",
            ),
            (
                "wt -9223372036854775809;",
                "example.rusk:1:4: integer literal out of range for Int",
            ),
        ] {
            assert_eq!(transpile(source, path).unwrap_err(), expected);
        }
    }

    #[test]
    fn checks_integer_operator_types_and_precedence() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("wt +false;", "unary '+' requires an Int operand"),
            ("wt ~'a';", "unary '~' requires an Int operand"),
            (
                "let a = false; a += 1;",
                "invalid operand types for compound assignment",
            ),
            (
                "let a = 1; a <?= false;",
                "invalid operand types for compound assignment",
            ),
            ("wt 1 ** false;", "'**' requires Int operands"),
            (
                "wt 1 <? false;",
                "'<?' requires ordered operands of the same type",
            ),
            (
                "let x=Some(1) >? Some(2);",
                "Option<Int> values do not support ordering",
            ),
            (
                "let x=[Some(1)] <? [Some(2)];",
                "Option<Int> values do not support ordering",
            ),
            ("wt 1 << false;", "'<<' requires Int operands"),
            ("wt 1 < 2 & 3;", "'&' requires Int operands"),
        ] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
    }

    #[test]
    fn checks_comparison_types_and_branch_scopes() {
        let path = Path::new("example.rusk");
        for (source, expected) in [
            (
                "if 1 < 'A' {}",
                "example.rusk:1:6: '<' requires operands of the same type",
            ),
            (
                "let x = true;\nx = 'A';",
                "example.rusk:2:1: cannot assign Char to 'x' of type Bool",
            ),
            (
                "let x = 1;\nif true { let x = 2; }",
                "example.rusk:2:15: duplicate variable 'x'",
            ),
            (
                "{ let x = 1; }\nwt x;",
                "example.rusk:2:4: undefined variable 'x'",
            ),
            (
                "if true { let x = 1; }\nwt x;",
                "example.rusk:2:4: undefined variable 'x'",
            ),
            (
                "if true { let x = 1; }\nelse { wt x; }",
                "example.rusk:2:11: undefined variable 'x'",
            ),
        ] {
            assert_eq!(transpile(source, path).unwrap_err(), expected);
        }
        assert_eq!(
            transpile("if 3 < 2 < 'A' {}", path).unwrap_err(),
            "example.rusk:1:10: '<' requires operands of the same type"
        );
    }

    #[test]
    fn expands_conjunction_in_the_ast_before_type_checking() {
        use syntax::ast::{Expression, IfOrigin, Statement};
        let path = Path::new("example.rusk");
        let compilation = load("wt false && true;", path).unwrap();
        let ast = &compilation.0.ast;
        let [Statement::Write(values, _)] = ast.statements.as_slice() else {
            panic!("expected an output statement");
        };
        assert!(matches!(
            values.as_slice(),
            [Expression::If {
                origin: IfOrigin::Logical(position),
                condition,
                then_value,
                else_value,
            }] if (position.line, position.column) == (1, 10)
                && matches!(condition.as_ref(), syntax::ast::Condition::Expression(Expression::Bool { value: false, .. }))
                && matches!(then_value.as_ref(), Expression::Bool { value: true, .. })
                && matches!(else_value.as_ref(), Expression::Bool { value: false, .. })
        ));
        let hir = hir::lower(ast, &compilation.0.sources).unwrap();
        let [hir::Statement::Write(values, _)] = hir.statements.as_slice() else {
            panic!("expected a lowered output statement");
        };
        assert!(matches!(
            values.as_slice(),
            [hir::OutputValue {value: hir::Value::If {
                condition,
                then_value,
                else_value,
                result: hir::Type::Bool,
            },writer:None}] if matches!(condition.as_ref(), hir::Value::Bool(false))
                && matches!(then_value.as_ref(), hir::Value::Bool(true))
                && matches!(else_value.as_ref(), hir::Value::Bool(false))
        ));
    }

    #[test]
    fn checks_if_expression_and_conjunction_types() {
        let path = Path::new("example.rusk");
        let diagnostic = transpile("wt if true { 1 } else { 'A' };", path).unwrap_err();
        assert!(
            diagnostic.ends_with("if branches must have the same type, got Int and Char"),
            "{diagnostic}"
        );
        assert!(
            transpile("wt if true { 1 };", path)
                .unwrap_err()
                .contains(": syntax error:")
        );
    }

    #[test]
    fn checks_while_condition_and_scope() {
        let path = Path::new("example.rusk");
        for (source, expected) in [
            (
                "break;",
                "example.rusk:1:1: 'break' is only allowed inside a loop",
            ),
            (
                "continue;",
                "example.rusk:1:1: 'continue' is only allowed inside a loop",
            ),
            (
                "for i in 'a'..3 {}",
                "example.rusk:1:10: range start must be Int",
            ),
            (
                "for i in 5 {}",
                "example.rusk:1:10: for requires a matching '__iter__' for Int",
            ),
            (
                "for c in \"a\" {} else { wt c; }",
                "example.rusk:1:27: undefined variable 'c'",
            ),
            (
                "for i in 0..1 {}\nwt i;",
                "example.rusk:2:4: undefined variable 'i'",
            ),
            (
                "while false { let x = 1; }\nwt x;",
                "example.rusk:2:4: undefined variable 'x'",
            ),
            (
                "let x = 1;\nwhile false { let x = 2; }",
                "example.rusk:2:19: duplicate variable 'x'",
            ),
        ] {
            assert_eq!(transpile(source, path).unwrap_err(), expected);
        }
    }

    #[test]
    fn diagnoses_incomplete_iterator_protocols() {
        let path = Path::new("cursor.rusk");
        let start = "fn __iter__(x: Int) -> Int { return x; }";
        for (hooks, expected) in [
            ("fn __iter__(x: Int) {}", "'__iter__' must return a value"),
            (
                "fn __iter__(ref x: Int) -> Int { return x; }",
                "must be a variable for a 'ref' parameter",
            ),
            (start, "for requires a matching '__iter_has_next__' for Int"),
            (
                &format!("{start} fn __iter_has_next__(x: Int) -> Int {{ return x; }}"),
                "'__iter_has_next__' must return Bool",
            ),
            (
                &format!("{start} fn __iter_has_next__(x: Int) -> Bool {{ return false; }}"),
                "for requires a matching '__iter_next__' for Int",
            ),
            (
                &format!(
                    "{start} fn __iter_has_next__(x: Int) -> Bool {{ return false; }} fn __iter_next__(x: Int) {{}}"
                ),
                "'__iter_next__' must return a value",
            ),
        ] {
            let diagnostic = transpile(&format!("{hooks} for i in 3 {{}}"), path).unwrap_err();
            assert!(diagnostic.contains(expected), "{diagnostic}");
        }
    }

    #[test]
    fn checks_loop_label_scope_and_reachability() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            (
                "a: loop { a: rep 0 {} }",
                "example.rusk:1:11: duplicate active loop label",
            ),
            (
                "a: loop { break b; }",
                "example.rusk:1:17: unknown loop label 'b'",
            ),
            (
                "a: do {} while false else { continue a; }",
                "unknown loop label 'a'",
            ),
            ("a: loop { break; } break a;", "unknown loop label 'a'"),
            (
                "fn f() { break a; } a: loop { f(); break; }",
                "unknown loop label 'a'",
            ),
            (
                "fn f() -> Int { a: loop { loop { break a; } } }",
                "may finish without returning a value",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{source}: {diagnostic}");
        }
        transpile(
            "fn f() -> Int { a: loop { do { continue a; } while false; } }",
            path,
        )
        .unwrap();
    }

    #[test]
    fn checks_tuple_types_indices_bindings_and_product_coverage() {
        for (source, message) in [
            ("let x=(1,2); wt x[2];", "tuple index out of range"),
            (
                "let x=(1,2); let i=1; x[i]=3;",
                "nonnegative integer literal",
            ),
            ("let x=(1,2); wt x[-1];", "nonnegative integer literal"),
            ("let (x,x)=(1,1);", "duplicate variable"),
            ("let (x,y,z)=(1,2);", "wrong number"),
            ("let (x,y)=1;", "requires a tuple"),
            ("let (x,0)=(1,2);", "requires else"),
            ("let x:(Int,Str)=(1,2);", "expected (Int, Str)"),
            ("type A=(Int,B); type B=Vec<A>;", "cyclic type alias"),
            ("type A=Tuple<Int>;", "at least two"),
            (
                "struct Handle{} in v:(Handle,Int);",
                "no input reader for Handle",
            ),
            (
                "struct S{} fn __read__()->S{return S();} fn __read__()->S{return S();} in v:(S,Int);",
                "ambiguous call",
            ),
            ("type A=Vec<Int,Bool>;", "one type argument"),
            (
                "match (true,true) { (true,_) => {} (_,false) => {} }",
                "non-exhaustive",
            ),
            (
                "match (true,true) { (true,_) => {} (false,_) => {} (_,true) => {} }",
                "unreachable match arm",
            ),
        ] {
            let error = transpile(source, Path::new("tuple.rusk")).unwrap_err();
            assert!(error.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn checks_match_coverage_scope_and_result_types() {
        for (source, message) in [
            ("wt match true { true => 1, };", "missing: false"),
            (
                "match Some(Some(1)) { Some(Some(_)) => {} None => {} }",
                "missing: Some(None)",
            ),
            ("wt match 1 { _ if true => 1, };", "non-exhaustive match"),
            (
                "wt match 1 { 0 => 1, -0 => 2, _ => 0, };",
                "unreachable match arm",
            ),
            (
                r#"wt match "a" { "a" => 1, "\u0061" => 2, _ => 0, };"#,
                "unreachable match arm",
            ),
            (
                "match true { true => {} false => {} _ => {} }",
                "unreachable match arm",
            ),
            (
                "wt match Some(1) { Some(n) => n, None => n, };",
                "undefined variable",
            ),
            ("wt match 1 { true => 2, _ => 3, };", "pattern expects Int"),
            (
                "wt match true { true => 1, false => false, };",
                "match arms must have the same type",
            ),
            ("match 1 {}", "non-exhaustive match"),
            (
                "wt match 1 { 0 | -0 if true => 1, _ => 0, };",
                "unreachable or-pattern alternative",
            ),
            (
                "if let Some(false | true | _) = Some(true) {}",
                "unreachable or-pattern alternative",
            ),
            ("if let Some(x) | None = Some(1) {}", "same names"),
            ("if let Some(x) | x = Some(1) {}", "same types"),
            ("if let Some(x) | y = Some(1) {}", "same names"),
            (
                "wt match Some(1) { Some(0 | 1) => 1, Some(1) => 2, _ => 0, };",
                "unreachable match arm",
            ),
            (
                "wt match Some(true) { Some(false | true) => 1, };",
                "missing: None",
            ),
        ] {
            let error = transpile(source, Path::new("example.rusk")).unwrap_err();
            assert!(error.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn diagnoses_invalid_record_fields() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("struct R { x:Int; x:Char; }", "duplicate field"),
            ("struct R { x:Int; } let r=R { y:1 };", "unknown field"),
            (
                "struct R { x:Int; y:Bool; } let r=R { x:1 };",
                "missing field",
            ),
            (
                "struct R { x:Int; } let r=R { x:1, x:2 };",
                "duplicate initializer",
            ),
            ("struct R { x:Int; } let r=R { x:true };", "expects Int"),
            (
                "struct R { x:Int; } let r=R { x:1 }; wt r.y;",
                "unknown field",
            ),
            ("let n=1; wt n.x;", "has no field"),
        ] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn rejects_invalid_option_operations() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("wt Some(1);", "no output writer"),
            ("in x(2): Vec<Option<Int>>;", "no input reader"),
            ("wt Some(1) < Some(2);", "do not support ordering"),
            ("wt Some([1])[0];", "indexing requires a vector or Str"),
            ("wt Bool(Some(1));", "cannot convert Option<Int> to Bool"),
            ("let x: Vec<Int> = Some(1);", "expected Vec<Int>"),
            ("let x: Option<Int> = [1];", "expected Option<Int>"),
            ("wt Int(Some(3));", "cannot convert"),
            ("let x = None;", "cannot infer"),
            (
                "let Some(x) = Some(1) else { wt 0; };",
                "let ... else block must exit",
            ),
            (
                "fn f(o: Option<Int>) { let Some(x) = o else { wt x; return; }; }",
                "undefined variable 'x'",
            ),
            (
                "loop { let Some(x) = Some(1) else { break; }; let x = 2; }",
                "duplicate variable 'x'",
            ),
            ("let Some(x) = Some(1);", "requires else"),
            (
                "loop { let Some(x): Option<Bool> = Some(1) else { break; }; }",
                "expected Bool",
            ),
            ("if let Some(Some(n)) = Some(1) {}", "expected an Option"),
            ("if let Some(2) = Some(true) {}", "pattern expects Bool"),
            (
                "if let None(x) = Some(1) {}",
                "invalid Option pattern payload",
            ),
            ("if let Foo(n) = Some(1) {}", "invalid pattern payload"),
            ("for let Some(x) in [1] {}", "expected an Option in pattern"),
            (
                "for let Some(x) in [Some(1)] {} else { wt x; }",
                "undefined variable 'x'",
            ),
            (
                "wt if let Some(x) = Some(1) { x } else { x };",
                "undefined variable 'x'",
            ),
            (
                "wt if let Some(x) = Some(1) { x } else { false };",
                "if branches must have the same type",
            ),
            (
                "if let None = None::<Int>() if missing {}",
                "undefined variable 'missing'",
            ),
            (
                "fn __coalesce_test__(x:Int)->Int{return x;} fn __coalesce_value__(x:Int)->Int{return x;} wt 1 ?? 2;",
                "must return Bool",
            ),
            (
                "fn __coalesce_test__(x:Int)->Bool{return false;} wt 1 ?? 2;",
                "__coalesce_value__",
            ),
            (
                "fn __coalesce_test__(ref x:Int)->Bool{return true;} fn __coalesce_value__(x:Int)->Int{return x;} wt (1 + 2) ?? 4;",
                "must be a variable",
            ),
            (
                "fn __unwrap__(ref x:Int)->Int{return x;} wt (1 + 2)?!;",
                "must be a variable",
            ),
            ("wt Some(1) ?? missing;", "undefined variable 'missing'"),
            (
                "fn __unwrap__(x: Int) {} wt 4?!;",
                "no output writer for Unit",
            ),
            (
                "fn __unwrap__<T>(x:T)->Int{return 9;} wt Some(1)?!;",
                "ambiguous generic call",
            ),
            (
                "fn __coalesce_value__<T>(x:Option<T>)->T{return x.unwrap();} wt Some(1) ?? 2;",
                "ambiguous generic call",
            ),
            (
                "fn __coalesce_test__(ref x:Option<Int>)->Bool{return true;} let y:Int=None??0;",
                "must be a variable",
            ),
            ("let x = 1 ?? 2;", "expected an Option"),
            ("wt Some(1) ?? true;", "incompatible Option fallback"),
            (
                "if let Some(x) = Some(1) {} else { wt x; }",
                "undefined variable 'x'",
            ),
            (
                "while let Some(x) = None::<Int>() {} wt x;",
                "undefined variable 'x'",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{source}: {diagnostic}");
        }
    }

    #[test]
    fn checks_repetition_bounds_and_index_scope() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("rep i, i {}", "undefined variable 'i'"),
            ("rep i, 1 {} else { wt i; }", "undefined variable 'i'"),
            ("rep true {}", "range end must be Int"),
            ("rrep i, false, 1 {}", "range start must be Int"),
            ("rep i, 0, 2, false {}", "range step must be Int"),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.ends_with(message), "{source}: {diagnostic}");
        }
    }

    #[test]
    fn diagnoses_invalid_functions_and_calls() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("return 1;", "'return' is only allowed inside a function"),
            (
                "fn f() -> Int {}",
                "function 'f' may finish without returning a value",
            ),
            (
                "fn f(x: Bool) -> Int { if x { return 1; } }",
                "function 'f' may finish without returning a value",
            ),
            (
                "fn f() -> Int { while false { return 1; } }",
                "function 'f' may finish without returning a value",
            ),
            (
                "fn f() -> Int { return 'A'; }",
                "return expects Int, got Char",
            ),
            (
                "fn f() -> Int { loop { break; } }",
                "function 'f' may finish without returning a value",
            ),
            ("wt missing();", "undefined function 'missing'"),
            ("fn f() -> Other { return 1; }", "unknown type 'Other'"),
            (
                "fn f(x: Int) -> Int { return x; } wt f();",
                "'f' expects 1 arguments, got 0",
            ),
            (
                "fn f(x: Int) -> Int { return x; } wt f(false);",
                "argument 1 of 'f' expects Int, got Bool",
            ),
            (
                "fn f(x: Int, x: Int) -> Int { return x; }",
                "duplicate variable 'x'",
            ),
            (
                "fn f() -> Int { return 1; } fn f() -> Int { return 2; } wt f();",
                "ambiguous call to 'f'",
            ),
            (
                "let x = 1; fn f() -> Int { return x; }",
                "undefined variable 'x'",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(
                diagnostic.starts_with("example.rusk:") && diagnostic.ends_with(message),
                "{diagnostic}"
            );
        }
    }

    #[test]
    fn checks_overload_selection_at_the_call() {
        for functions in [
            "fn pick(x: Vec<Bool>) {} fn pick(x: Vec<Int>) {}",
            "fn pick(x: Vec<Int>) {} fn pick(x: Vec<Bool>) {}",
        ] {
            for (call, expected) in [
                ("pick([]);", "ambiguous call to 'pick'"),
                ("pick(false);", "no matching overload of 'pick' for (Bool)"),
                ("pick();", "no matching overload of 'pick' for ()"),
            ] {
                let error = transpile(&format!("{functions}\n{call}"), Path::new("example.rusk"))
                    .unwrap_err();
                assert_eq!(error, format!("example.rusk:2:1: {expected}"));
            }
            transpile(
                &format!("{functions} let flags: Vec<Bool> = []; pick(flags);"),
                Path::new("example.rusk"),
            )
            .unwrap();
        }
        for (functions, call, expected) in [
            (
                r#"fn f(x: Int) -> Int {return 1;} fn f(x: Int) -> Str {return "s";}"#,
                "let n: Int = f(1);",
                "ambiguous call to 'f'",
            ),
            (
                "fn f(x: Int) {} fn f(ref x: Int) {}",
                "let n = 1; f(n);",
                "ambiguous call to 'f'",
            ),
            (
                "fn f(ref x: Int) {} fn f(x: Bool) {}",
                "f(1);",
                "argument 1 of 'f' must be a variable for a 'ref' parameter",
            ),
        ] {
            let error =
                transpile(&format!("{functions} {call}"), Path::new("example.rusk")).unwrap_err();
            assert!(error.ends_with(expected), "{error}");
        }
    }

    #[test]
    fn checks_do_while_scope_and_return_paths() {
        let path = Path::new("example.rusk");
        for source in [
            "fn f()->Int { do {return 7;} while false; } wt f();",
            "fn f()->Int { do {continue;} while true; }",
            "fn f()->Int { do {} while false else {return 0;} }",
        ] {
            transpile(source, path).unwrap();
        }
        for (source, message) in [
            (
                "do {let inner = 1;} while inner;",
                "undefined variable 'inner'",
            ),
            (
                "fn f()->Int { do {continue;} while false; }",
                "may finish without returning a value",
            ),
            (
                "fn f()->Int { do {break;} while true else {return 0;} }",
                "may finish without returning a value",
            ),
        ] {
            assert!(transpile(source, path).unwrap_err().contains(message));
        }
        assert!(transpile("do {} while false", path).is_err());
    }

    #[test]
    fn resolves_bundled_declarations_without_emitting_unused_functions() {
        let path = Path::new("standalone.rusk");
        let source = "fn sum_values(xs:Vec<Int>, seed:Int)->Int {return 99;} wt sum([1,2]), sum_values([],4);";
        let compilation = load(source, path).unwrap();
        assert_eq!(compilation.dependencies().len(), 1);
        let program = hir::lower(&compilation.0.ast, &compilation.0.sources).unwrap();
        assert_eq!(program.functions.len(), 3);
        assert!(
            lir::lower(&program, &compilation.0.sources)
                .unwrap()
                .records
                .is_empty()
        );

        for (source, error) in [
            (
                "fn min(x:Int,y:Int)->Int{return 0;} wt min(2,3);",
                "ambiguous call to 'min'",
            ),
            (
                "wt permutation_before([1,2],0,1);",
                "undefined function 'permutation_before'",
            ),
        ] {
            assert!(transpile(source, path).unwrap_err().contains(error));
        }
    }

    #[test]
    fn checks_truth_hooks_and_indexed_updates() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            (
                "fn __bool__(n:Int)->Bool{return false;} if 1 {}",
                "ambiguous call to '__bool__'",
            ),
            (
                "fn __not__(n:Int)->Int{return 7;} wt !1;",
                "ambiguous call to '__not__'",
            ),
            (
                "wt if 0.5 { 1 } else { 2 };",
                "no truth conversion for Float",
            ),
            (
                "fn __bool__(p:(Int,Int))->Int{return 1;} if (1,2) {}",
                "must return Bool",
            ),
            (
                "struct K{x:Int;} fn __bool__(x:K)->Int{return x.x;} if K{x:1} {}",
                "'__bool__' must return Bool",
            ),
            (
                "struct K{x:Int;} fn __bool__(ref x:K)->Bool{return true;} if K{x:1} {}",
                "must be a variable for a 'ref' parameter",
            ),
            (
                "let d=Dict::<Int,Str>(); d[0]*=2;",
                "invalid operand types for compound assignment",
            ),
            (
                "struct P{x:Int;} fn __getitem__(p:P,k:Int)->Int{return p.x;} fn __setitem__(ref p:P,ref k:Int,v:Int){p.x=v;} let p=P{x:0}; p[1]+=2;",
                "argument 2 of '__setitem__' must be a variable",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{diagnostic}");
        }
    }

    #[test]
    fn checks_assignment_expressions_and_mutating_hooks() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("let x=1; wt x+=2;", "put parentheses around an assignment"),
            (
                "let x=1; let v=x=3;",
                "put parentheses around an assignment",
            ),
            (
                "fn f(n:Int){} let x=1; f(x=2);",
                "put parentheses around an assignment",
            ),
            ("wt (1+2=4);", "invalid assignment target"),
            ("let a=[1]; wt (a[0]=false);", "expected Int"),
            ("fn f(ref n:Int){} let x=1; f((x=2));", "must be a variable"),
            (
                "struct A{n:Int;} fn __iadd__(a:A,n:Int){} let a=A{n:0};a+=1;",
                "requires a ref receiver and must return Unit",
            ),
            (
                "struct A{n:Int;} fn __assign__(ref a:A,b:A)->Int{return 1;} let a=A{n:0};a=a;",
                "requires a ref receiver and must return Unit",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{source}\n{diagnostic}");
        }
    }

    #[test]
    fn checks_lambda_parameters_and_captured_storage() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            (
                "let n=2; let f=()=>{n+=1;n};",
                "captured variable 'n' is read-only",
            ),
            (
                "let f=(n:Int)=>{if n<0{return 1;}else{};false};",
                "lambda return and tail must have the same type",
            ),
            ("let x={let a=1;a};wt a;", "undefined variable 'a'"),
            ("let x:Int={3;};", "expected Int, got Unit"),
            ("let x={1+2=3;};", "invalid assignment target"),
            ("let f=(a:Int,a:Int)=>a;", "duplicate variable 'a'"),
            (
                "let f=(x:Int)=>x; wt f();",
                "lambda expects 1 arguments, got 0",
            ),
            ("let f=(x:Int)=>x; wt f(false);", "expects Int, got Bool"),
            (
                "let f=(ref x:Int)=>x; wt f(3);",
                "must be a variable for a 'ref' parameter",
            ),
            (
                "fn inc(ref n:Int)->Int { n+=1; return n; } let n=0; let f=()=>inc(n);",
                "must be a variable for a 'ref' parameter",
            ),
            (
                "let a=[1]; let f=()=>a.pop_back();",
                "expected a vector variable",
            ),
            (
                "let f=(x:Int)=>x; wt f::<Int>(1);",
                "lambda does not take type arguments",
            ),
            ("wt any([1],(x:Int)=>x);", "while instantiating 'any'"),
            (
                "wt fold([1],0,(a:Int,b:Int)=>true);",
                "while instantiating 'fold'",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{diagnostic}");
        }
    }

    #[test]
    fn checks_generic_specializations() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("fn f<T,T>() {}", "duplicate type parameter 'T'"),
            ("fn f<T>(a:T,a:T) {}", "duplicate variable 'a'"),
            (
                "fn f<T>(x:T,y:T) {} f(1,true);",
                "no matching overload of 'f'",
            ),
            ("fn f<T>(x:T) {} f::<Missing>(1);", "unknown type 'Missing'"),
            (
                "fn f<T>(x:T) {} f::<Int,Str>(1);",
                "no matching specialization of 'f'",
            ),
            (
                "fn f<T>(x:T) {} f::<Bool>(1);",
                "no matching specialization of 'f'",
            ),
            (
                "fn zero<T>()->T {return T();} zero();",
                "no matching overload of 'zero'",
            ),
            (
                "fn grow<T>(x:T) {grow([x]);} grow(0);",
                "generic function specialization limit exceeded",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(
                diagnostic.starts_with("example.rusk:") && diagnostic.contains(message),
                "{diagnostic}"
            );
        }
        let declarations =
            "fn f<A,B>(x:A,y:B)->Int {return 1;} fn f<T>(x:T,y:Int)->Int {return missing;}";
        transpile(declarations, path).unwrap();
        let diagnostic = transpile(&format!("{declarations}\nwt f(1,2);"), path).unwrap_err();
        assert!(
            diagnostic.contains("undefined variable 'missing'"),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains("example.rusk:2:4: while instantiating 'f'"),
            "{diagnostic}"
        );

        let source = "fn a<T>(x:T){b(x);} fn b<T>(x:T){a(x);} a(1); a(2); a(true);";
        let compilation = load(source, path).unwrap();
        let program = hir::lower(&compilation.0.ast, &compilation.0.sources).unwrap();
        assert_eq!(program.functions.len(), 4);
    }

    #[test]
    fn checks_float_literals_and_explicit_conversions() {
        let path = Path::new("float.rusk");
        for (source, message) in [
            ("wt 1e400;", "Float literal out of range"),
            ("wt 1e-400;", "Float literal out of range"),
            ("let x:Float = 1;", "Float"),
            ("wt 1.0 + 2;", "operand"),
            ("wt 1.0 <=> 2.0;", "__cmp__"),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(
                diagnostic.contains("float.rusk:1:") && diagnostic.contains(message),
                "{source}: {diagnostic}"
            );
        }
    }

    #[test]
    fn validates_integer_parameters_and_specialization_identity() {
        let path = Path::new("constants.rusk");
        for (source, message) in [
            (
                "struct X<N: Str> {}",
                "constant parameter requires Int or Bool",
            ),
            ("fn f<N: Int, N>() {}", "duplicate type parameter"),
            (
                "fn f<N: Bool>(N:Int) {}",
                "conflicts with a constant parameter",
            ),
            (
                "struct X<B: Bool> {} type Bad = X<1>;",
                "expected a boolean constant argument",
            ),
            (
                "struct X<N: Int> {} type Bad = X<true>;",
                "expected an integer constant argument",
            ),
            (
                "struct X<B: Bool> {} fn f<N:Int>(x:X<N>) {}",
                "expected a boolean constant argument",
            ),
            (
                "struct X<B:Bool>{} let x=X::<1>();",
                "argument kind mismatch",
            ),
            ("fn f<B:Bool>() {} f::<0>();", "no matching specialization"),
            (
                "fn f<B:Bool>() { B = false; } f::<true>();",
                "undefined variable",
            ),
            (
                "struct X<B:Bool>{} let x=X::<true>(); x=X::<false>();",
                "cannot assign X<false>",
            ),
            ("struct X<N: Int> { x: N; }", "expected a type"),
            (
                "struct X<N: Int> {} type Bad = X<Int>;",
                "expected an integer constant argument",
            ),
            (
                "struct X<N: Int> {} let a=X::<Int>();",
                "argument kind mismatch",
            ),
            ("let a=Some::<7>(1);", "expected a type argument"),
            (
                "fn value<N: Int>()->Int{return N;} wt value::<9223372036854775808>();",
                "out of range",
            ),
            (
                "fn value<N: Int>()->Int{return N;} wt value::<Int>();",
                "no matching specialization",
            ),
            (
                "struct X<N: Int> {} let a=X::<7>(); a=X::<11>();",
                "cannot assign X<11>",
            ),
            (
                "wt ModInt::<7>(1) + ModInt::<11>(1);",
                "unsupported operand",
            ),
            (
                "fn update<N: Int>() {N = 1;} update::<2>();",
                "undefined variable",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{source}: {diagnostic}");
        }
        let source = "fn literal<N: Int>()->Int{return N;} wt literal::<-9223372036854775808>();";
        transpile(source, path).unwrap();
    }

    #[test]
    fn validates_bound_function_type_arguments() {
        let path = Path::new("bound.rusk");
        let declaration = "fn id<T>(x:T)->T {return x;}";
        for (body, expected) in [
            (
                "let f=id::<Int,Str>;",
                "no matching function specialization",
            ),
            ("let f=id::<3>;", "no matching function specialization"),
            ("let f=id::<Missing>;", "unknown type"),
            (
                "let f=id; let g=f::<Int>;",
                "no matching function specialization",
            ),
            (
                "let f=id::<Int>; wt f::<Int>(3);",
                "type arguments already supplied",
            ),
            ("let f=id::<Int>; wt f(true);", "no matching overload"),
            ("let f=id::<Int>; f=id::<Bool>;", "cannot assign"),
        ] {
            let error = transpile(&format!("{declaration} {body}"), path).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn validates_generic_record_fields_arguments_and_identity() {
        let path = Path::new("record.rusk");
        for (source, message) in [
            ("struct A<T,T>{}", "duplicate type parameter"),
            ("struct A<T>{x:T; x:T;}", "duplicate field"),
            ("struct A<T>{x:Missing;}", "unknown type 'Missing'"),
            ("struct A<T>{} struct A{}", "duplicate type"),
            (
                "struct A<T>{x:T;} let x = A {x:1};",
                "expects 1 type arguments",
            ),
            (
                "struct A<T>{} fn f(x:A<Int,Int>){}",
                "expects 1 type arguments",
            ),
            (
                "struct A<T>{} fn f(x:Vec<A<Missing>>){}",
                "unknown type 'Missing'",
            ),
            (
                "struct A<T>{} let a=A::<Bool>(); a=A::<Int>();",
                "cannot assign A<Int>",
            ),
            (
                "struct A<T>{} fn f(x:A<Int>){} {struct A<T>{} f(A::<Int>());}",
                "argument struct declared here",
            ),
            (
                "struct A<T>{x:T;} let a=A::<Int>{x:true};",
                "field 'x' expects Int",
            ),
            (
                "struct A<T>{a:T;b:T;} let a=A::<Int>{a:1};",
                "missing field 'b'",
            ),
            (
                "struct Grow<T>{next:Grow<Vec<T>>;} fn f(x:Grow<Int>) {}",
                "struct specialization limit",
            ),
            (
                "struct Grow<T>{next:Grow<(T,T)>;} fn f(x:Grow<Int>) {}",
                "struct specialization limit",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(
                diagnostic.starts_with("record.rusk:") && diagnostic.contains(message),
                "{source}: {diagnostic}"
            );
        }
    }

    #[test]
    fn keeps_compression_keys_private_and_checks_index_signatures() {
        let path = Path::new("lookup.rusk");
        for (source, message) in [
            (
                "let c=Compress([9]); wt c.keys[0];",
                "fields of 'Compress' are private",
            ),
            (
                "let c=Compress([9]); c.keys.push(0);",
                "fields of 'Compress' are private",
            ),
            (
                "type C=Compress<Int>; let c=C {keys:[3,2]};",
                "cannot initialize opaque type",
            ),
            (
                "let c=Compress([9]); c[0]=1;",
                "indexed assignment requires",
            ),
            (
                "struct A{} fn __getitem__(a:A,i:Int){} let a=A(); wt a[1];",
                "does not return a value",
            ),
            (
                "struct A{} fn __getitem__(ref a:A,i:Int)->Bool{return true;} wt A()[1];",
                "must be a variable",
            ),
        ] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
        transpile(
            "struct Compress<T>{keys:T;} let x=Compress::<Int>{keys:5}; wt x.keys;",
            path,
        )
        .unwrap();
    }

    #[test]
    fn borrows_read_only_value_parameters_and_snapshots_before_later_writes() {
        let source = "fn first(xs:Vec<Int>, n:Int)->Int{return xs[0];} fn bump(ref xs:Vec<Int>)->Int{xs[0]+=1;return 0;} let xs=[1]; wt first(xs,3),first(xs,bump(xs));";
        let unit = load(source, Path::new("borrow.rusk")).unwrap();
        let hir = hir::lower(&unit.0.ast, &unit.0.sources).unwrap();
        let program = lir::lower(&hir, &unit.0.sources).unwrap();
        let slots: Vec<_> = program
            .entry
            .blocks
            .iter()
            .flat_map(|b| &b.operations)
            .filter_map(|op| match op {
                lir::Operation::Call {
                    function: lir::FunctionId(0),
                    arguments,
                    ..
                } => match arguments[0] {
                    lir::CallArgument::Ref(id) => Some(id.0),
                    _ => panic!("expected a borrowed slot"),
                },
                _ => None,
            })
            .collect();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], 0);
        assert_ne!(slots[1], 0);
    }

    #[test]
    fn field_borrows_preserve_copy_arguments_and_require_named_user_refs() {
        let prefix = "struct Box { xs: Vec<Int>; } fn first(xs: Vec<Int>, n: Int) -> Int {return xs[0];} fn replace(ref box: Box) -> Int {box = Box {xs: [9]}; return 0;} let b = Box {xs: [1]};";
        let source = format!("{prefix} wt first(b.xs, 0), first(b.xs, replace(b));");
        let unit = load(&source, Path::new("field.rusk")).unwrap();
        let hir = hir::lower(&unit.0.ast, &unit.0.sources).unwrap();
        let program = lir::lower(&hir, &unit.0.sources).unwrap();
        let calls = program
            .entry
            .blocks
            .iter()
            .flat_map(|b| &b.operations)
            .filter_map(|op| match op {
                lir::Operation::Call {
                    function: lir::FunctionId(0),
                    arguments,
                    ..
                } => Some(arguments[0]),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(matches!(
            &calls[..],
            [
                lir::CallArgument::FieldRef { .. },
                lir::CallArgument::Ref(_)
            ]
        ));
        let source =
            format!("{prefix} fn clear_items(ref xs: Vec<Int>) {{ xs = []; }} clear_items(b.xs);");
        let unit = load(&source, Path::new("field.rusk")).unwrap();
        assert!(
            hir::lower(&unit.0.ast, &unit.0.sources)
                .err()
                .unwrap()
                .contains("must be a variable")
        );
    }

    #[test]
    fn validates_arithmetic_hooks_for_record_values() {
        let path = Path::new("operator.rusk");
        for (source, message) in [
            (
                "struct A{} fn __add__(a:A,b:A){} let x=A()+A();",
                "'__add__' does not return a value",
            ),
            (
                "struct A{} fn __sub__(ref a:A,b:Int)->Int{return b;} wt A()-1;",
                "must be a variable",
            ),
            (
                "struct A{} fn __add__(ref a:A,ref b:A)->Int{return 1;} let x=A(); wt x+x;",
                "more than once",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{diagnostic}");
        }
    }

    #[test]
    fn checks_returns_and_calls_without_values() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("return;", "'return' is only allowed inside a function"),
            ("fn f() -> Int { return; }", "'return' requires a value"),
            (
                "fn f() { return 1; }",
                "this function does not return a value",
            ),
            (
                "let x={}; wt x == x;",
                "Unit values do not support equality",
            ),
            ("let x={}; wt Bool(x);", "no truth conversion for Unit"),
            ("let x={}; wt Int(x);", "cannot convert Unit to Int"),
            ("missing();", "undefined function 'missing'"),
            (
                "fn f(ref x: Int) {} f(1);",
                "argument 1 of 'f' must be a variable for a 'ref' parameter",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.ends_with(message), "{diagnostic}");
        }
    }

    #[test]
    fn checks_named_parameter_defaults_and_refs() {
        let path = Path::new("example.rusk");
        for (source, reason) in [
            (
                "fn f(*, a:Int=b, b:Int=0) {} f(a:4);",
                "undefined variable 'b'",
            ),
            (
                "fn f(*, a:Int=\"wrong\") {}",
                "invalid default argument type",
            ),
            (
                "fn f(x:Int=1) {}",
                "only named parameters can have a default",
            ),
            ("fn f(*) {}", "expected a named parameter after '*'"),
            (
                "fn f(*, a:Int, *, b:Int) {}",
                "duplicate named parameter marker",
            ),
            ("fn f(*, ref a:Int) {} f(a:1);", "must be a variable"),
            (
                "fn f(*, ref a:Int, ref b:Int) {} let x=1; f(b:x,a:x);",
                "passed by ref more than once",
            ),
            (
                "fn f<T>(x:T, *, other:T=unknown)->T{return other;} wt f(1);",
                "undefined variable 'unknown'",
            ),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(reason), "{diagnostic}");
        }
    }

    #[test]
    fn diagnoses_invalid_reference_arguments() {
        let path = Path::new("example.rusk");
        let declaration = "fn f(ref x: Int, ref y: Int, z: Int) -> Int { return x + y + z; }";
        let invalid_place = "argument 1 of 'f' must be a variable for a 'ref' parameter";
        for (call, message) in [
            (
                "f(a, a, 0)",
                "variable 'a' is passed by ref more than once in this call",
            ),
            (
                "f(a, (a), 0)",
                "variable 'a' is passed by ref more than once in this call",
            ),
            ("f(a, c, 0)", "argument 2 of 'f' expects Int, got Bool"),
            ("f(missing, b, 0)", "undefined variable 'missing'"),
            ("f(1, b, 0)", invalid_place),
            ("f(a + 1, b, 0)", invalid_place),
            ("f(v[0], b, 0)", invalid_place),
        ] {
            let source = format!(
                "{declaration} let a = 1; let b = 2; let c = true; let v = [0]; wt {call};"
            );
            let diagnostic = transpile(&source, path).unwrap_err();
            assert!(diagnostic.ends_with(message), "{diagnostic}");
        }
        for declaration in [
            "fn g(ref x: Int) -> Int { return x; }",
            "fn g(x: Int) -> Int { return x; }",
        ] {
            let source = format!("{declaration} let a = 1; wt g(ref a);");
            let diagnostic = transpile(&source, path).unwrap_err();
            assert!(diagnostic.contains(": syntax error:"), "{diagnostic}");
        }
    }

    #[test]
    fn checks_input_types_and_redeclarations() {
        let path = Path::new("example.rusk");
        for (source, expected) in [
            (
                "in x(1): Bool;",
                "example.rusk:1:6: scalar input cannot specify a length",
            ),
            (
                "rd missing;",
                "example.rusk:1:4: undefined variable 'missing'",
            ),
            ("in x, x: Int;", "example.rusk:1:7: duplicate variable 'x'"),
            (
                "in x(y), y(1): Vec<Int>;",
                "example.rusk:1:6: undefined variable 'y'",
            ),
            (
                "in x: Int, x: Int;",
                "example.rusk:1:12: duplicate variable 'x'",
            ),
            (
                "let x = 1;\nin x: Int;",
                "example.rusk:2:4: duplicate variable 'x'",
            ),
            (
                "if true { in x: Int; }\nwt x;",
                "example.rusk:2:4: undefined variable 'x'",
            ),
        ] {
            assert_eq!(transpile(source, path).unwrap_err(), expected);
        }
    }

    #[test]
    fn checks_total_order_and_output_hooks() {
        for (source, message) in [
            ("wt (1.0,2) <=> (2.0,1);", "no matching overload"),
            (
                "let xs:Vec<Float>=[];sort(xs);",
                "order.rusk:1:22: while instantiating 'sort'",
            ),
            ("wt 1 <=> 2 <=> 3;", "syntax error"),
            ("wt Some(1) <=> Some(2);", "no matching overload"),
            (
                "enum E { A } fn __lt__(a:E,b:E)->Int {return 0;} wt E::A < E::A;",
                "expects Bool",
            ),
            (
                "enum E { A } fn __cmp__(a:E,b:E)->Bool {return true;} wt E::A >= E::A;",
                "expects Ordering",
            ),
            (
                "enum E { A } fn __lt__<T>(a:T,b:E)->Bool{return true;} fn __lt__<T>(a:E,b:T)->Bool{return false;} wt E::A < E::A;",
                "ambiguous generic call to '__lt__'",
            ),
            (
                "enum E { A } fn __lt__(ref a:E,ref b:E)->Bool{return true;} let x=E::A; wt x < x;",
                "passed by ref more than once",
            ),
            (
                "enum E { A } fn __lt__(ref a:E,b:E)->Bool{return true;} wt E::A < E::A;",
                "must be a variable",
            ),
            (
                "enum E { A } fn __cmp__(a:E,b:E)->Int {return 0;} wt E::A <=> E::A;",
                "expects Ordering",
            ),
            (
                "enum E { A } fn __write__(a:E)->Int {return 0;} wt E::A;",
                "must return Unit",
            ),
            (
                "enum E { A } fn __write__(ref a:E) {} wt E::A;",
                "requires a variable",
            ),
            (
                "{ enum Ordering { Less, Equal, Greater } wt Ordering::Less < Ordering::Greater; }",
                "do not support ordering",
            ),
        ] {
            let error = transpile(source, Path::new("order.rusk")).unwrap_err();
            assert!(error.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn validates_enum_declarations_patterns_and_operations() {
        for (source, message) in [
            ("enum E {}", "requires at least one variant"),
            ("enum E { X, X }", "duplicate enum variant"),
            ("enum E { X } type E = Int;", "duplicate type"),
            ("enum E { X } wt E::Y;", "unknown enum variant"),
            (
                "enum E { X, Y } wt match E::X { X => 1, };",
                "missing: E::Y",
            ),
            (
                "enum E { X } wt match E::X { X => 0, E::X => 1, };",
                "unreachable",
            ),
            (
                "enum E { X } let x = E::X; { enum E { X } wt x == E::X; }",
                "same type",
            ),
            ("enum E { X } wt E::X;", "no output writer"),
            ("enum E { X } in x: E;", "no input reader"),
            ("enum E { X } let x = try_read::<E>();", "no input reader"),
            (
                "enum E { X } wt [E::X] < [E::X];",
                "do not support ordering",
            ),
            ("enum E { X } if E::X {}", "no truth conversion"),
            (
                "enum E { X } fn zero<T>() -> T { return T(); } let x = zero::<E>();",
                "undefined function",
            ),
        ] {
            let diagnostic = transpile(source, Path::new("enum.rusk")).unwrap_err();
            assert!(diagnostic.contains(message), "{source}: {diagnostic}");
        }
    }

    #[test]
    fn validates_unused_aliases_and_lexical_scope() {
        for (program, message) in [
            ("type A = Vec<B>; type B = A;", "cyclic type alias"),
            ("type A = A;", "cyclic type alias"),
            ("type A = Missing;", "unknown type 'Missing'"),
            (
                "type A = Int; let a: A<Str> = 0;",
                "does not take type arguments",
            ),
            ("type Vec = Int;", "duplicate type"),
            ("type Count = Int; wt Count(1);", "undefined function"),
            (
                "fn f<T>() { type T = Int; wt T(); } f::<Str>();",
                "undefined function",
            ),
            ("{ type A = Int; type A = Str; }", "duplicate type"),
            ("{ type A = Int; } let a: A = 1;", "unknown type 'A'"),
        ] {
            let diagnostic = transpile(program, Path::new("alias.rusk")).unwrap_err();
            assert!(diagnostic.contains(message), "{program}: {diagnostic}");
        }
    }

    #[test]
    fn checks_value_array_types_and_readonly_indices() {
        for (source, message) in [
            ("let a = IntArray(); a[0] = 2;", "readonly copy"),
            (
                r#"let values = ValueArray(["a"]); values[0] = "b";"#,
                "readonly copy",
            ),
            ("let a = ValueArray([[1]]); a[0][0] += 3;", "readonly copy"),
            ("let a: Vec<Int> = IntArray();", "expected Vec<Int>"),
            ("let a: IntArray = [];", "expected ValueArray<Int>"),
            (
                "let a = IntArray(); a.set(0, false);",
                "wrong ValueArray element type",
            ),
            ("wt IntArray([1]).get(false);", "expected Int index"),
            ("in a(2): ValueArray<Str>;", "no input reader"),
            ("let s = readonly_slice([1]); s[0] = 5;", "__setitem__"),
            (
                "let s = readonly_slice([[1]]); s[0][0] = 5;",
                "indexed assignment requires",
            ),
            (
                "let s = readonly_slice([1]); s.view.owner[0] = 5;",
                "fields of 'ReadonlySlice' are private",
            ),
            (
                "let s = slice(readonly_slice([1]), 0, 1); s[0] = 5;",
                "__setitem__",
            ),
            ("wt ValueArray([false]);", "no output writer"),
        ] {
            let error = transpile(source, Path::new("example.rusk")).unwrap_err();
            assert!(error.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn diagnoses_invalid_array_operations() {
        let path = Path::new("example.rusk");
        for (source, diagnostic) in [
            ("in a: Vec<Int>;", "array input requires a length"),
            ("in a(1): Int;", "scalar input cannot specify a length"),
            ("in a(false): Vec<Int>;", "expected Int"),
            (
                "let a: Vec<Int> = [[]];",
                "expected Vec<Int>, got Vec<Vec<Int>>",
            ),
            ("in a(1): Vec<Vec<Int>>;", "array input requires 2 lengths"),
            (
                "in a(1,1,1): Vec<Vec<Int>>;",
                "array input requires 2 lengths",
            ),
            ("let a = [1, false];", "expected Int"),
            ("let a = [true, 0];", "expected Bool"),
            (
                "let a: Vec<Bool> = [0];",
                "expected Vec<Bool>, got Vec<Int>",
            ),
            ("let a = [false]; a[0] = 1;", "expected Bool"),
            ("wt contains(1, 2);", "'contains' expects a vector or Str"),
            ("wt [1].contains(false);", "expected Int, got Bool"),
            (
                r#"wt "abc".contains(0);"#,
                "string search expects Char or Str",
            ),
            ("wt contains([]);", "'contains' expects two arguments"),
            ("wt [true] == [1];", "requires operands of the same type"),
            (
                "let a = 1; a[0] = 2;",
                "indexed assignment requires a vector or Str",
            ),
            ("wt [1]['a'];", "expected Int"),
            (r#"let s = "x"; s[0] = 1;"#, "expected Char"),
            (
                r#"let s = "x"; s[0] -= 'x';"#,
                "invalid operand types for compound assignment",
            ),
            ("wt Char([]);", "cannot convert Vec<Int> to Char"),
        ] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.ends_with(diagnostic), "{error}");
        }
    }

    #[test]
    fn validates_interactive_directive() {
        let path = Path::new("example.rusk");
        for (source, expected) in [
            (
                "#unknown\nwt 1;",
                "example.rusk:1:1: unknown directive '#unknown'",
            ),
            (
                "#interactive\n#interactive\nwt 1;",
                "example.rusk:2:1: duplicate '#interactive' directive",
            ),
            (
                "# interactive\nwt 1;",
                "example.rusk:1:1: write '#interactive' without spaces",
            ),
            (
                "#interactive wt 1;",
                "example.rusk:1:1: put '#interactive' on its own line",
            ),
        ] {
            assert_eq!(transpile(source, path).unwrap_err(), expected);
        }
        assert!(transpile("wt 1;\n#interactive\nwt 2;", path).is_err());
    }

    #[test]
    fn only_interactive_code_flushes_before_reading() {
        let path = Path::new("example.rusk");
        let source = r##"fn read() { in word: Str; } in n: Int; read(); wt "#";"##;
        let batch = transpile(source, path).unwrap();
        let interactive = transpile(
            &format!("// mode\r\n\r\n#interactive // prompt\r\n{source}"),
            path,
        )
        .unwrap();

        // Both modes flush output when reporting a runtime error.
        let flush = "call i32 @fflush(ptr null)";
        assert_eq!(batch.matches(flush).count(), 1);
        assert_eq!(interactive.matches(flush).count(), 3);
    }

    #[test]
    fn checks_string_literals_and_types() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            (r#"wt "あ";"#, "Str requires ASCII characters"),
            (r#"wt "\q";"#, "unsupported string escape"),
            (
                r#"wt "\u004";"#,
                r"expected four hexadecimal digits after \u",
            ),
            (
                r#"wt "\u00xz";"#,
                r"expected four hexadecimal digits after \u",
            ),
            (r#"wt "\u0080";"#, "Str requires ASCII characters"),
            (r#"wt "\uD800\uDC00";"#, "Str requires ASCII characters"),
            (r#"wt "abc"[true];"#, "expected Int"),
            (
                r#"wt "abc"[0] == 1;"#,
                "'==' requires operands of the same type",
            ),
            ("in text(3): Str;", "scalar input cannot specify a length"),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.ends_with(message), "{diagnostic}");
        }
    }

    #[test]
    fn checks_assert_signature() {
        for (source, message) in [
            ("assert(1);", "'assert' expects Bool"),
            ("assert();", "'assert' expects one argument"),
            ("wt assert(true);", "no output writer for Unit"),
        ] {
            let diagnostic = transpile(source, Path::new("example.rusk")).unwrap_err();
            assert!(diagnostic.ends_with(message), "{diagnostic}");
        }
    }

    #[test]
    fn checks_vector_push_and_pop() {
        let path = Path::new("example.rusk");
        for (source, message) in [
            ("let a = []; wt a.push(1);", "no output writer for Unit"),
            ("let a = []; a.push(false);", "expected Int"),
            ("let a = []; a.push();", "'push' expects two arguments"),
            ("let a = []; wt a.pop(1);", "'pop' expects one argument"),
            ("wt pop([1]);", "expected a vector variable"),
            (
                "let rows = ValueArray([[1]]); rows[0].push(2);",
                "readonly copy",
            ),
            (
                "let rows = ValueArray([[1]]); wt rows.get(0).pop();",
                "expected a vector variable",
            ),
            (
                "struct R { v:Vec<Int>; } fn f(ref v:Vec<Int>) {} let r=R{v:[]}; f(r.v);",
                "must be a variable",
            ),
            ("let a = 1; a.push(2);", "expected a vector or Str variable"),
        ] {
            let diagnostic = transpile(source, path).unwrap_err();
            assert!(diagnostic.contains(message), "{diagnostic}");
        }
    }

    #[test]
    fn rejects_invalid_character_literals() {
        let path = Path::new("example.rusk");
        for source in ["wt '';", "wt 'ab';", "wt '\n';", "wt 'a;"] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.contains(": syntax error:"), "{error}");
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
        for source in [
            "",
            "wt42;",
            "wt 42",
            "wt 4 +;",
            "rrep 2 {}",
            "rep 1, 2 {}",
            "rrep i, 0, 1, 2, 3 {}",
        ] {
            let error = transpile(source, path).unwrap_err();
            assert!(error.contains(": syntax error:"), "{error}");
        }
        let error = transpile("\nwt 9223372036854775808;", path).unwrap_err();
        assert_eq!(
            error,
            "example.rusk:2:4: integer literal out of range for Int"
        );
    }
}
