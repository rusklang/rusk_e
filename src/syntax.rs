#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Int,
    VecInt,
}

pub struct Expr {
    pub line: usize,
    pub kind: Expression,
}

pub enum Expression {
    Int(i64),
    Vector(Vec<Expr>),
    Name(String),
    Index(Box<Expr>, Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
}

pub struct Stmt {
    pub line: usize,
    pub kind: Statement,
}

pub enum Statement {
    Block(Vec<Stmt>),
    Let(String, Expr),
    Assign {
        target: Expr,
        value: Expr,
        add: bool,
    },
    Write(Expr),
    Function {
        name: String,
        params: Vec<(String, Type)>,
        body: Vec<Stmt>,
    },
    Call(String, Vec<Expr>),
}

#[derive(Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    line: usize,
}

fn name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn lex(source: &str) -> Result<Vec<Token<'_>>, String> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line = 1;
    while let Some(&byte) = bytes.get(i) {
        let start = i;
        match byte {
            b'\n' => {
                line += 1;
                i += 1;
                continue;
            }
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i += bytes[i..].iter().take_while(|&&b| b != b'\n').count();
                continue;
            }
            b if name_start(b) => {
                i += 1;
                while bytes
                    .get(i)
                    .is_some_and(|&b| name_start(b) || b.is_ascii_digit())
                {
                    i += 1;
                }
            }
            b if b.is_ascii_digit() => {
                i += bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            }
            b'+' if bytes.get(i + 1) == Some(&b'=') => i += 2,
            b if b"{}[]();,:<>=+-".contains(&b) => i += 1,
            _ => {
                return Err(format!(
                    "{line}: unexpected character {:?}",
                    source[start..].chars().next().unwrap()
                ));
            }
        }
        tokens.push(Token {
            text: &source[start..i],
            line,
        });
    }
    tokens.push(Token { text: "", line });
    Ok(tokens)
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    position: usize,
}

pub fn parse(source: &str) -> Result<Vec<Stmt>, String> {
    let mut parser = Parser {
        tokens: lex(source)?,
        position: 0,
    };
    let mut statements = Vec::new();
    while !parser.peek().text.is_empty() {
        statements.push(parser.statement()?);
    }
    Ok(statements)
}

impl Parser<'_> {
    fn peek(&self) -> Token<'_> {
        self.tokens[self.position]
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.peek().text == text {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, text: &str) -> Result<(), String> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.expected(text))
        }
    }

    fn expected(&self, text: &str) -> String {
        let token = self.peek();
        let found = if token.text.is_empty() {
            "end of file".into()
        } else {
            format!("{:?}", token.text)
        };
        format!("{}: expected {text}, found {found}", token.line)
    }

    fn name(&mut self) -> Result<String, String> {
        let text = self.peek().text;
        if text.bytes().next().is_some_and(name_start)
            && !matches!(text, "let" | "fn" | "wt" | "Int" | "Vec")
        {
            let name = text.to_owned();
            self.position += 1;
            Ok(name)
        } else {
            Err(self.expected("a name"))
        }
    }

    fn block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect("{")?;
        let mut body = Vec::new();
        while !self.eat("}") {
            if self.peek().text.is_empty() {
                return Err(self.expected("}"));
            }
            body.push(self.statement()?);
        }
        Ok(body)
    }

    fn list<T>(
        &mut self,
        end: &str,
        mut parse_item: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let mut items = Vec::new();
        while !self.eat(end) {
            items.push(parse_item(self)?);
            if !self.eat(",") {
                self.expect(end)?;
                break;
            }
        }
        Ok(items)
    }

    fn statement(&mut self) -> Result<Stmt, String> {
        let line = self.peek().line;
        let kind = match self.peek().text {
            "{" => Statement::Block(self.block()?),
            "let" => {
                self.expect("let")?;
                let name = self.name()?;
                self.expect("=")?;
                let value = self.expression()?;
                self.expect(";")?;
                Statement::Let(name, value)
            }
            "wt" => {
                self.expect("wt")?;
                let value = self.expression()?;
                self.expect(";")?;
                Statement::Write(value)
            }
            "fn" => {
                self.expect("fn")?;
                let name = self.name()?;
                self.expect("(")?;
                let params = self.list(")", Self::parameter)?;
                let body = self.block()?;
                Statement::Function { name, params, body }
            }
            _ => {
                let name = self.name()?;
                if self.eat("(") {
                    let args = self.list(")", Self::expression)?;
                    self.expect(";")?;
                    Statement::Call(name, args)
                } else {
                    let target = self.indexes(Expr {
                        line,
                        kind: Expression::Name(name),
                    })?;
                    let add = self.eat("+=");
                    if !add {
                        self.expect("=")?;
                    }
                    let value = self.expression()?;
                    self.expect(";")?;
                    Statement::Assign { target, value, add }
                }
            }
        };
        Ok(Stmt { line, kind })
    }

    fn parameter(&mut self) -> Result<(String, Type), String> {
        let name = self.name()?;
        self.expect(":")?;
        let ty = if self.eat("Int") {
            Type::Int
        } else if self.eat("Vec") {
            self.expect("<")?;
            self.expect("Int")?;
            self.expect(">")?;
            Type::VecInt
        } else {
            return Err(self.expected("Int or Vec<Int>"));
        };
        Ok((name, ty))
    }

    fn expression(&mut self) -> Result<Expr, String> {
        let mut left = self.primary()?;
        while self.peek().text == "+" {
            let line = self.peek().line;
            self.expect("+")?;
            let right = self.primary()?;
            left = Expr {
                line,
                kind: Expression::Add(Box::new(left), Box::new(right)),
            };
        }
        Ok(left)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let line = self.peek().line;
        if self.eat("(") {
            let grouped = self.expression()?;
            self.expect(")")?;
            return self.indexes(grouped);
        }
        let kind = if self.eat("[") {
            Expression::Vector(self.list("]", Self::expression)?)
        } else if self.peek().text == "-"
            || self
                .peek()
                .text
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_digit())
        {
            let negative = self.eat("-");
            let token = self.peek();
            if !token
                .text
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_digit())
            {
                return Err(self.expected("an integer"));
            }
            let digits = if negative {
                format!("-{}", token.text)
            } else {
                token.text.to_owned()
            };
            let value = digits
                .parse::<i64>()
                .map_err(|_| format!("{line}: integer literal out of range"))?;
            self.position += 1;
            Expression::Int(value)
        } else {
            Expression::Name(self.name()?)
        };
        self.indexes(Expr { line, kind })
    }

    fn indexes(&mut self, mut expr: Expr) -> Result<Expr, String> {
        while self.peek().text == "[" {
            let line = self.peek().line;
            self.expect("[")?;
            let index = self.expression()?;
            self.expect("]")?;
            expr = Expr {
                line,
                kind: Expression::Index(Box::new(expr), Box::new(index)),
            };
        }
        Ok(expr)
    }
}
