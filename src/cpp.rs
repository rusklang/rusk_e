use crate::syntax::{Expr, Expression, Statement, Stmt, Type};
use std::{collections::BTreeMap, fmt::Write};

pub fn generate(program: &[Stmt]) -> Result<String, String> {
    let mut emitter = Emitter::default();
    emitter.body.push_str("int main() {\n");
    emitter.statements(program)?;
    emitter.body.push_str("}\n");
    Ok(emitter.finish())
}

#[derive(Clone)]
struct Value {
    ty: Type,
    cpp: String,
}

#[derive(Clone)]
enum Binding {
    Value(Value),
    Function { cpp: String, params: Vec<Type> },
}

struct Emitter {
    scopes: Vec<BTreeMap<String, Binding>>,
    next_name: usize,
    body: String,
    vector: bool,
    add: bool,
    index: bool,
    write: bool,
}

impl Default for Emitter {
    fn default() -> Self {
        Self {
            scopes: vec![BTreeMap::new()],
            next_name: 0,
            body: String::new(),
            vector: false,
            add: false,
            index: false,
            write: false,
        }
    }
}

fn type_name(ty: Type) -> &'static str {
    match ty {
        Type::Int => "Int",
        Type::VecInt => "std::vector<Int>",
    }
}

fn check_type(value: &Value, ty: Type, line: usize) -> Result<(), String> {
    if value.ty != ty {
        let name = |ty| match ty {
            Type::Int => "Int",
            Type::VecInt => "Vec<Int>",
        };
        return Err(format!(
            "{line}: expected {}, found {}",
            name(ty),
            name(value.ty)
        ));
    }
    Ok(())
}

impl Emitter {
    fn fresh_name(&mut self, source: &str) -> String {
        let id = self.next_name;
        self.next_name += 1;
        format!("rusk_{source}_{id}")
    }

    fn line(&mut self, text: std::fmt::Arguments<'_>) {
        for _ in &self.scopes {
            self.body.push_str("    ");
        }
        writeln!(self.body, "{text}").expect("writing to String cannot fail");
    }

    fn define(&mut self, name: &str, binding: Binding, line: usize) -> Result<(), String> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(name) {
            return Err(format!("{line}: duplicate name '{name}'"));
        }
        scope.insert(name.to_owned(), binding);
        Ok(())
    }

    fn lookup(&self, name: &str, line: usize) -> Result<Binding, String> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .cloned()
            .ok_or_else(|| format!("{line}: unknown name '{name}'"))
    }

    fn statements(&mut self, stmts: &[Stmt]) -> Result<(), String> {
        for stmt in stmts {
            self.statement(stmt)?;
        }
        Ok(())
    }

    fn statement(&mut self, stmt: &Stmt) -> Result<(), String> {
        let line = stmt.line;
        match &stmt.kind {
            Statement::Block(body) => {
                self.line(format_args!("{{"));
                self.scopes.push(BTreeMap::new());
                self.statements(body)?;
                self.scopes.pop();
                self.line(format_args!("}}"));
            }
            Statement::Let(name, value) => {
                let Value { ty, cpp: source } = self.expression(value)?;
                let cpp = self.fresh_name(name);
                self.line(format_args!("auto {cpp} = {source};"));
                self.define(name, Binding::Value(Value { ty, cpp }), line)?;
            }
            Statement::Assign { target, value, add } => {
                let target = self.place(target)?;
                let value = self.expression(value)?;
                let rhs = if *add {
                    self.addition(&target, &value, line)?
                } else {
                    check_type(&value, target.ty, line)?;
                    value.cpp
                };
                self.line(format_args!("{} = {rhs};", target.cpp));
            }
            Statement::Write(expr) => {
                self.write = true;
                let value = self.expression(expr)?;
                check_type(&value, Type::Int, line)?;
                self.line(format_args!("std::cout << {} << '\\n';", value.cpp));
            }
            Statement::Function { name, params, body } => {
                let cpp = self.fresh_name(name);
                let parameters = params
                    .iter()
                    .map(|(name, ty)| {
                        self.vector |= *ty == Type::VecInt;
                        (
                            name,
                            Value {
                                ty: *ty,
                                cpp: self.fresh_name(name),
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                let signature = parameters
                    .iter()
                    .map(|(_, value)| format!("{} {}", type_name(value.ty), value.cpp))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.line(format_args!("auto {cpp} = [&]({signature}) {{"));
                self.scopes.push(BTreeMap::new());
                for (name, value) in parameters {
                    self.define(name, Binding::Value(value), line)?;
                }
                self.statements(body)?;
                self.scopes.pop();
                self.line(format_args!("}};"));
                self.define(
                    name,
                    Binding::Function {
                        cpp,
                        params: params.iter().map(|(_, ty)| *ty).collect(),
                    },
                    line,
                )?;
            }
            Statement::Call(name, args) => {
                let Binding::Function { cpp, params } = self.lookup(name, line)? else {
                    return Err(format!("{line}: '{name}' is not a function"));
                };
                if args.len() != params.len() {
                    return Err(format!(
                        "{line}: '{name}' expects {} arguments, found {}",
                        params.len(),
                        args.len()
                    ));
                }
                let mut actual = Vec::new();
                for (arg, ty) in args.iter().zip(params) {
                    let value = self.expression(arg)?;
                    check_type(&value, ty, arg.line)?;
                    actual.push(value.cpp);
                }
                self.line(format_args!("{cpp}({});", actual.join(", ")));
            }
        }
        Ok(())
    }

    fn variable(&self, name: &str, line: usize) -> Result<Value, String> {
        match self.lookup(name, line)? {
            Binding::Value(value) => Ok(value),
            Binding::Function { .. } => Err(format!("{line}: functions can only be called")),
        }
    }

    fn expression(&mut self, expr: &Expr) -> Result<Value, String> {
        let line = expr.line;
        let (ty, cpp) = match &expr.kind {
            Expression::Int(value) => {
                let cpp = if *value == i64::MIN {
                    "Int{-9223372036854775807LL - 1}".to_owned()
                } else {
                    format!("Int{{{value}LL}}")
                };
                (Type::Int, cpp)
            }
            Expression::Name(name) => return self.variable(name, line),
            Expression::Vector(items) => {
                self.vector = true;
                let mut elements = Vec::new();
                for item in items {
                    let value = self.expression(item)?;
                    check_type(&value, Type::Int, item.line)?;
                    elements.push(value.cpp);
                }
                (
                    Type::VecInt,
                    format!("std::vector<Int>{{{}}}", elements.join(", ")),
                )
            }
            Expression::Index(array, index) => {
                let array = self.expression(array)?;
                let index = self.index_expression(array, index, line)?;
                (Type::Int, self.temporary(&index, false))
            }
            Expression::Add(left, right) => {
                let left = self.expression(left)?;
                let right = self.expression(right)?;
                let sum = self.addition(&left, &right, line)?;
                (Type::Int, self.temporary(&sum, false))
            }
        };
        Ok(Value { ty, cpp })
    }

    fn place(&mut self, expr: &Expr) -> Result<Value, String> {
        match &expr.kind {
            Expression::Name(name) => self.variable(name, expr.line),
            Expression::Index(array, index) => {
                let array = self.place(array)?;
                let index = self.index_expression(array, index, expr.line)?;
                Ok(Value {
                    ty: Type::Int,
                    cpp: self.temporary(&index, true),
                })
            }
            _ => Err(format!("{}: expected an assignment target", expr.line)),
        }
    }

    fn temporary(&mut self, cpp: &str, reference: bool) -> String {
        let name = self.fresh_name("temporary");
        let storage = if reference { "auto&" } else { "auto" };
        self.line(format_args!("{storage} {name} = {cpp};"));
        name
    }

    fn addition(&mut self, left: &Value, right: &Value, line: usize) -> Result<String, String> {
        check_type(left, Type::Int, line)?;
        check_type(right, Type::Int, line)?;
        self.add = true;
        Ok(format!("rusk_add({}, {}, {line})", left.cpp, right.cpp))
    }

    fn index_expression(
        &mut self,
        array: Value,
        index: &Expr,
        line: usize,
    ) -> Result<String, String> {
        check_type(&array, Type::VecInt, line)?;
        let value = self.expression(index)?;
        check_type(&value, Type::Int, index.line)?;
        self.index = true;
        Ok(format!("rusk_at({}, {}, {line})", array.cpp, value.cpp))
    }

    fn finish(self) -> String {
        let mut cpp = String::from("// Rusk-provided code: MIT-0\n#include <cstdint>\n");
        if self.vector {
            cpp.push_str("#include <vector>\n");
        }
        if self.write || self.add || self.index {
            cpp.push_str("#include <iostream>\n");
        }
        if self.add {
            cpp.push_str("#include <limits>\n");
        }
        if self.add || self.index {
            cpp.push_str("#include <cstdlib>\n");
        }
        cpp.push_str("\nusing Int = std::int64_t;\n\n");
        if self.add || self.index {
            cpp.push_str(
                r#"[[noreturn]] static void rusk_fail(unsigned line, const char* message) {
    std::cerr << "line " << line << ": " << message << '\n';
    std::exit(1);
}

"#,
            );
        }
        if self.add {
            cpp.push_str(
                r#"static Int rusk_add(Int a, Int b, unsigned line) {
    if ((b > 0 && a > std::numeric_limits<Int>::max() - b) ||
        (b < 0 && a < std::numeric_limits<Int>::min() - b)) {
        rusk_fail(line, "integer overflow");
    }
    return a + b;
}

"#,
            );
        }
        if self.index {
            cpp.push_str(
                r#"template<class Vector>
static Int& rusk_at(Vector&& values, Int index, unsigned line) {
    if (index < 0 || static_cast<std::uint64_t>(index) >= values.size()) {
        rusk_fail(line, "array index out of bounds");
    }
    return values[static_cast<std::size_t>(index)];
}

"#,
            );
        }
        cpp.push_str(&self.body);
        cpp
    }
}
