//! Recursive-descent parser: tokens -> syntax tree.

use std::sync::Arc;

use crate::ast::*;
use crate::error::{LogoError, Result};
use crate::lexer::{Tok, Token, tokenize};

/// Maximum nesting of blocks / parentheses / unary operators, so absurd input
/// gives an error instead of overflowing the stack.
const MAX_NESTING: usize = 100;
/// Maximum number of `+ - * /` operators chained in one expression level.
const MAX_CHAIN: usize = 500;

/// Every command has exactly one name. These are names used by older versions or by other Logo
/// dialects; asking for one gets a hint about the right name.
pub fn renamed_command(name: &str) -> Option<&'static str> {
    Some(match name {
        "penup" => "pu",
        "pendown" => "pd",
        "forward" => "fd",
        "backward" => "bk",
        "left" => "lt",
        "right" => "rt",
        "hideturtle" => "ht",
        "showturtle" => "st",
        "seth" => "setheading",
        "width" => "pensize",
        "cs" => "clear",
        "setxy" | "setpos" => "goto",
        _ => return None,
    })
}

/// Whether `name` is one of the built-in commands (`fd`, `color`, `line`...).
///
/// `parse_command` is the one list of commands; asking it about `name` with nothing after the
/// name tells us whether it knows the word (a command that needs a number then fails, which
/// is still "known").
fn is_command(name: &str) -> bool {
    let mut probe = Parser {
        tokens: vec![Token {
            tok: Tok::Eof,
            line: 1,
        }],
        pos: 0,
        depth: 0,
    };
    !matches!(probe.parse_command(name), Ok(None))
}

pub fn parse(source: &str) -> Result<Program> {
    let tokens = tokenize(source)?;
    Parser {
        tokens,
        pos: 0,
        depth: 0,
    }
    .parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    // ---- token helpers -------------------------------------------------
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn advance(&mut self) -> Token {
        let t = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn check(&self, tok: &Tok) -> bool {
        &self.peek().tok == tok
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.check(tok) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, tok: Tok, what: &str) -> Result<Token> {
        if self.check(&tok) {
            Ok(self.advance())
        } else {
            let found = self.peek();
            Err(LogoError::new(
                format!("expected {} but found {}", what, found.tok.describe()),
                found.line,
            ))
        }
    }

    fn expect_name(&mut self, what: &str) -> Result<(String, usize)> {
        let t = self.peek().clone();
        match t.tok {
            Tok::Name(n) => {
                self.advance();
                Ok((n, t.line))
            }
            other => Err(LogoError::new(
                format!("expected {} but found {}", what, other.describe()),
                t.line,
            )),
        }
    }

    fn at_end(&self) -> bool {
        self.check(&Tok::Eof)
    }

    fn guarded<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            let line = self.peek().line;
            self.depth -= 1;
            return Err(LogoError::new("this is nested too deeply", line));
        }
        let result = f(self);
        self.depth -= 1;
        result
    }

    fn skip_newlines(&mut self) {
        while self.check(&Tok::Newline) {
            self.advance();
        }
    }

    // ---- program & blocks ----------------------------------------------
    fn parse_program(&mut self) -> Result<Program> {
        let mut statements = Vec::new();
        self.skip_newlines();
        while !self.at_end() {
            statements.push(self.parse_statement()?);
            self.skip_newlines();
        }
        Ok(Program { statements })
    }

    /// `:` has already been consumed. Parses NEWLINE INDENT stmt+ DEDENT.
    fn parse_block(&mut self) -> Result<Vec<Stmt>> {
        self.guarded(|p| {
            if !p.check(&Tok::Newline) {
                let t = p.peek();
                return Err(LogoError::new(
                    format!(
                        "expected the end of the line after ':' but found {} - \
                         the body of a block goes on the next lines, indented",
                        t.tok.describe()
                    ),
                    t.line,
                ));
            }
            p.advance();
            if !p.check(&Tok::Indent) {
                let t = p.peek();
                return Err(LogoError::new(
                    "expected an indented block after ':' (indent the next lines with spaces)",
                    t.line,
                ));
            }
            p.advance();
            let mut stmts = Vec::new();
            p.skip_newlines();
            while !p.check(&Tok::Dedent) && !p.at_end() {
                stmts.push(p.parse_statement()?);
                p.skip_newlines();
            }
            p.expect(Tok::Dedent, "the end of the indented block")?;
            Ok(stmts)
        })
    }

    // ---- statements ----------------------------------------------------
    fn parse_statement(&mut self) -> Result<Stmt> {
        let tok = self.peek().clone();
        match tok.tok {
            Tok::Proc => self.parse_proc_def(),
            Tok::Repeat => self.parse_repeat(),
            Tok::If => self.parse_if(),
            Tok::While => self.parse_while(),
            Tok::Record => self.parse_record(),
            Tok::Name(_) => self.parse_name_statement(),
            Tok::Elif | Tok::Else => Err(LogoError::new(
                format!("{} without a matching 'if'", tok.tok.describe()),
                tok.line,
            )),
            Tok::Indent => Err(LogoError::new(
                "unexpected indentation (only blocks after ':' can be indented)",
                tok.line,
            )),
            other => Err(LogoError::new(
                format!(
                    "unexpected {} at the start of a statement",
                    other.describe()
                ),
                tok.line,
            )),
        }
    }

    fn end_of_statement(&mut self) -> Result<()> {
        self.expect(Tok::Newline, "the end of the line").map(|_| ())
    }

    fn parse_name_statement(&mut self) -> Result<Stmt> {
        let tok = self.advance();
        let line = tok.line;
        let name = match tok.tok {
            Tok::Name(n) => n,
            _ => unreachable!("parse_statement only dispatches Name tokens here"),
        };

        if let Some(kind) = self.parse_command(&name)? {
            self.end_of_statement()?;
            return Ok(Stmt { line, kind });
        }

        if self.check(&Tok::Assign) {
            self.advance();
            let expr = self.parse_expr()?;
            self.end_of_statement()?;
            return Ok(Stmt {
                line,
                kind: StmtKind::Assign { name, expr },
            });
        }

        if self.check(&Tok::LParen) {
            let args = self.parse_call_args()?;
            self.end_of_statement()?;
            return Ok(Stmt {
                line,
                kind: StmtKind::Call { name, args },
            });
        }

        if let Some(new_name) = renamed_command(&name) {
            return Err(LogoError::new(
                format!("'{name}' is not a command here - use '{new_name}' instead"),
                line,
            ));
        }

        Err(LogoError::new(
            format!(
                "unknown command '{name}' (assignments need '=', e.g. '{name} = 1'; \
                 procedure calls need parentheses, e.g. '{name}()')"
            ),
            line,
        ))
    }

    /// If `name` is a built-in command, parses its arguments and returns it.
    fn parse_command(&mut self, name: &str) -> Result<Option<StmtKind>> {
        use StmtKind::*;
        let kind = match name {
            "pu" => PenUp,
            "pd" => PenDown,
            "home" => Home,
            "clear" => Clear,
            "reset" => Reset,
            "ht" => HideTurtle,
            "st" => ShowTurtle,
            "instant" => Instant,
            "fd" => Forward(self.parse_command_arg(name)?),
            "bk" => Backward(self.parse_command_arg(name)?),
            "lt" => Left(self.parse_command_arg(name)?),
            "rt" => Right(self.parse_command_arg(name)?),
            "setheading" => SetHeading(self.parse_command_arg(name)?),
            "pensize" => Width(self.parse_command_arg(name)?),
            "speed" => Speed(self.parse_command_arg(name)?),
            "wait" => Wait(self.parse_command_arg(name)?),
            "timelimit" => TimeLimit(self.parse_command_arg(name)?),
            "goto" => {
                let mut a = self.parse_paren_args(2)?;
                let y = a.pop().unwrap();
                let x = a.pop().unwrap();
                SetXY(x, y)
            }
            "line" => {
                let mut a = self.parse_paren_args(4)?;
                let d = a.pop().unwrap();
                let c = a.pop().unwrap();
                let b = a.pop().unwrap();
                let a0 = a.pop().unwrap();
                Line(a0, b, c, d)
            }
            "color" => Color(self.parse_color_name()?),
            "rgb" => {
                let mut a = self.parse_paren_args(3)?;
                let b = a.pop().unwrap();
                let g = a.pop().unwrap();
                let r = a.pop().unwrap();
                Rgb(r, g, b)
            }
            "print" => {
                if let Tok::Str(s) = &self.peek().tok {
                    let s = s.clone();
                    self.advance();
                    Print(PrintArg::Text(s))
                } else {
                    Print(PrintArg::Value(self.parse_expr()?))
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(kind))
    }

    /// The single expression after a one-argument command like `fd`.
    fn parse_command_arg(&mut self, name: &str) -> Result<Expr> {
        if self.check(&Tok::Assign) {
            let line = self.peek().line;
            return Err(LogoError::new(
                format!("'{name}' is a command, so it can't be used as a variable name"),
                line,
            ));
        }
        if self.check(&Tok::Newline) || self.at_end() {
            let line = self.peek().line;
            let example = match name {
                "wait" => "0.5",
                "pensize" => "2",
                "speed" => "300",
                "timelimit" => "120",
                "rt" | "lt" | "setheading" => "90",
                _ => "100",
            };
            return Err(LogoError::new(
                format!("'{name}' needs a number, e.g. {name} {example}"),
                line,
            ));
        }
        self.parse_expr()
    }

    /// `color "name"`.
    fn parse_color_name(&mut self) -> Result<String> {
        let t = self.peek().clone();
        if let Tok::Str(name) = t.tok {
            self.advance();
            return Ok(name);
        }
        Err(LogoError::new(
            "color needs a name in quotes, e.g. color \"red\" \
             (for red, green and blue numbers, use rgb(100, 234, 17))",
            t.line,
        ))
    }

    /// `'(' expr (',' expr){count-1} ')'`
    fn parse_paren_args(&mut self, count: usize) -> Result<Vec<Expr>> {
        self.expect(
            Tok::LParen,
            "'(' - commands with several values need parentheses, e.g. line(0, 0, 10, 10)",
        )?;
        let mut args = vec![self.parse_expr()?];
        for _ in 1..count {
            self.expect(Tok::Comma, "','")?;
            args.push(self.parse_expr()?);
        }
        self.expect(Tok::RParen, "')'")?;
        Ok(args)
    }

    /// `'(' [expr (',' expr)*] ')'`
    fn parse_call_args(&mut self) -> Result<Vec<Expr>> {
        self.expect(Tok::LParen, "'('")?;
        let mut args = Vec::new();
        if !self.check(&Tok::RParen) {
            args.push(self.parse_expr()?);
            while self.eat(&Tok::Comma) {
                args.push(self.parse_expr()?);
            }
        }
        self.expect(Tok::RParen, "')'")?;
        Ok(args)
    }

    fn parse_proc_def(&mut self) -> Result<Stmt> {
        let line = self.advance().line; // 'proc'
        let (name, name_line) = self.expect_name("a procedure name after 'proc'")?;
        // A procedure with such a name could never be called: the command (or function) wins.
        if is_command(&name) {
            return Err(LogoError::new(
                format!(
                    "'{name}' is already a command, so it can't be the name of a procedure - \
                     choose another name"
                ),
                name_line,
            ));
        }
        if Func::from_name(&name).is_some() {
            return Err(LogoError::new(
                format!(
                    "'{name}' is already a math function, so it can't be the name of a \
                     procedure - choose another name"
                ),
                name_line,
            ));
        }
        self.expect(Tok::LParen, "'('")?;
        let mut params = Vec::new();
        if !self.check(&Tok::RParen) {
            params.push(self.expect_name("a parameter name")?.0);
            while self.eat(&Tok::Comma) {
                params.push(self.expect_name("a parameter name")?.0);
            }
        }
        self.expect(Tok::RParen, "')'")?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::ProcDef(Arc::new(ProcDef {
                name,
                params,
                body,
                line,
            })),
        })
    }

    fn parse_repeat(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let count = self.parse_expr()?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::Repeat { count, body },
        })
    }

    fn parse_if(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let cond = self.parse_condition()?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_block()?;
        let mut branches = vec![(cond, body)];
        let mut else_body = Vec::new();
        while self.check(&Tok::Elif) {
            self.advance();
            let c = self.parse_condition()?;
            self.expect(Tok::Colon, "':'")?;
            let b = self.parse_block()?;
            branches.push((c, b));
        }
        if self.check(&Tok::Else) {
            self.advance();
            self.expect(Tok::Colon, "':'")?;
            else_body = self.parse_block()?;
        }
        Ok(Stmt {
            line,
            kind: StmtKind::If {
                branches,
                else_body,
            },
        })
    }

    fn parse_while(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let cond = self.parse_condition()?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::While { cond, body },
        })
    }

    fn parse_record(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let t = self.peek().clone();
        let filename = match t.tok {
            Tok::Str(s) => {
                self.advance();
                s
            }
            other => {
                return Err(LogoError::new(
                    format!(
                        "expected a file name in quotes after 'record', e.g. \
                         record \"drawing.svg\": - but found {}",
                        other.describe()
                    ),
                    t.line,
                ));
            }
        };
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::Record { filename, body },
        })
    }

    // ---- conditions ----------------------------------------------------
    fn parse_condition(&mut self) -> Result<Cond> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Cond> {
        let mut left = self.parse_and()?;
        while self.eat(&Tok::Or) {
            let right = self.parse_and()?;
            left = Cond::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Cond> {
        let mut left = self.parse_not()?;
        while self.eat(&Tok::And) {
            let right = self.parse_not()?;
            left = Cond::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<Cond> {
        if self.eat(&Tok::Not) {
            let inner = self.guarded(|p| p.parse_not())?;
            return Ok(Cond::Not(Box::new(inner)));
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Cond> {
        let left = self.parse_expr()?;
        let op = match self.peek().tok {
            Tok::Lt => CmpOp::Lt,
            Tok::Gt => CmpOp::Gt,
            Tok::Le => CmpOp::Le,
            Tok::Ge => CmpOp::Ge,
            Tok::EqEq => CmpOp::Eq,
            Tok::Ne => CmpOp::Ne,
            _ => return Ok(Cond::Truth(left)),
        };
        self.advance();
        let right = self.parse_expr()?;
        Ok(Cond::Compare { op, left, right })
    }

    // ---- arithmetic ----------------------------------------------------
    fn chain_check(&self, count: usize) -> Result<()> {
        if count > MAX_CHAIN {
            return Err(LogoError::new(
                "this expression is too long",
                self.peek().line,
            ));
        }
        Ok(())
    }

    pub(crate) fn parse_expr(&mut self) -> Result<Expr> {
        let mut left = self.parse_term()?;
        let mut count = 0;
        loop {
            let op = match self.peek().tok {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            let line = self.advance().line;
            count += 1;
            self.chain_check(count)?;
            let right = self.parse_term()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> Result<Expr> {
        let mut left = self.parse_power()?;
        let mut count = 0;
        loop {
            let op = match self.peek().tok {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                _ => break,
            };
            let line = self.advance().line;
            count += 1;
            self.chain_check(count)?;
            let right = self.parse_power()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        Ok(left)
    }

    fn parse_power(&mut self) -> Result<Expr> {
        let left = self.parse_unary()?;
        if self.check(&Tok::Caret) {
            let line = self.advance().line;
            let right = self.guarded(|p| p.parse_power())?; // right-associative
            return Ok(Expr::Binary {
                op: BinOp::Pow,
                left: Box::new(left),
                right: Box::new(right),
                line,
            });
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr> {
        let neg = match self.peek().tok {
            Tok::Minus => true,
            Tok::Plus => false,
            _ => return self.parse_atom(),
        };
        self.advance();
        let operand = self.guarded(|p| p.parse_unary())?;
        Ok(Expr::Unary {
            neg,
            operand: Box::new(operand),
        })
    }

    fn parse_atom(&mut self) -> Result<Expr> {
        let tok = self.peek().clone();
        match tok.tok {
            Tok::Number(n) => {
                self.advance();
                Ok(Expr::Num(n))
            }
            Tok::LParen => {
                self.advance();
                let e = self.guarded(|p| p.parse_expr())?;
                self.expect(Tok::RParen, "')'")?;
                Ok(e)
            }
            Tok::Name(name) => {
                self.advance();
                if self.check(&Tok::LParen) {
                    let args = self.parse_call_args()?;
                    return match Func::from_name(&name) {
                        Some(func) => Ok(Expr::Call {
                            func,
                            args,
                            line: tok.line,
                        }),
                        None => Err(LogoError::new(
                            format!("unknown function '{name}'"),
                            tok.line,
                        )),
                    };
                }
                Ok(Expr::Var {
                    name,
                    line: tok.line,
                })
            }
            other => Err(LogoError::new(
                format!(
                    "expected a number or variable but found {}",
                    other.describe()
                ),
                tok.line,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stmts(src: &str) -> Vec<StmtKind> {
        parse(src)
            .unwrap()
            .statements
            .into_iter()
            .map(|s| s.kind)
            .collect()
    }

    #[test]
    fn every_command_has_one_name() {
        assert_eq!(stmts("pu\npd"), vec![StmtKind::PenUp, StmtKind::PenDown]);
        assert_eq!(stmts("clear"), vec![StmtKind::Clear]);
        assert_eq!(
            stmts("ht\nst"),
            vec![StmtKind::HideTurtle, StmtKind::ShowTurtle]
        );
        assert!(matches!(&stmts("pensize 2")[0], StmtKind::Width(_)));
        assert!(matches!(
            &stmts("setheading 90")[0],
            StmtKind::SetHeading(_)
        ));
        assert!(matches!(&stmts("goto(1, 2)")[0], StmtKind::SetXY(..)));
        assert!(matches!(&stmts("timelimit 120")[0], StmtKind::TimeLimit(_)));
    }

    #[test]
    fn other_names_are_not_commands_but_point_to_the_right_one() {
        for (typed, right_name) in [
            ("forward 10", "fd"),
            ("backward 10", "bk"),
            ("left 90", "lt"),
            ("right 90", "rt"),
            ("penup", "pu"),
            ("pendown", "pd"),
            ("hideturtle", "ht"),
            ("showturtle", "st"),
            ("seth 90", "setheading"),
            ("width 2", "pensize"),
            ("cs", "clear"),
            ("setxy 1 2", "goto"),
            ("setpos 1 2", "goto"),
        ] {
            let e = parse(typed).unwrap_err();
            assert!(
                e.message.contains(&format!("use '{right_name}'")),
                "{typed}: {}",
                e.message
            );
        }
        // ...but a name that is not a command any more is free to use as a variable
        assert!(parse("width = 3\ncs = 4").is_ok());
    }

    #[test]
    fn color_takes_a_name_and_rgb_takes_three_numbers() {
        assert_eq!(stmts("color \"red\""), vec![StmtKind::Color("red".into())]);
        match &stmts("rgb(100, 234, 17)")[0] {
            StmtKind::Rgb(Expr::Num(r), Expr::Num(g), Expr::Num(b)) => {
                assert_eq!((*r, *g, *b), (100.0, 234.0, 17.0));
            }
            other => panic!("unexpected {other:?}"),
        }
        // each value can be an expression
        assert!(matches!(
            &stmts("rgb(i*7, 100, 255-i*7)")[0],
            StmtKind::Rgb(Expr::Binary { .. }, Expr::Num(_), Expr::Binary { .. })
        ));
    }

    #[test]
    fn color_and_rgb_mistakes_get_helpful_messages() {
        // `color` wants a quoted name; numbers (the old way) and bare words point to rgb()
        for bad in ["color 100 234 17", "color red", "color"] {
            let e = parse(bad).unwrap_err();
            assert!(e.message.contains("name in quotes"), "{bad}: {}", e.message);
            assert!(
                e.message.contains("rgb(100, 234, 17)"),
                "{bad}: {}",
                e.message
            );
        }
        // rgb needs exactly three values, in parentheses
        assert!(parse("rgb(1, 2)").is_err());
        assert!(parse("rgb(1, 2, 3, 4)").is_err());
        assert!(
            parse("rgb 1 2 3")
                .unwrap_err()
                .message
                .contains("parentheses")
        );
    }

    #[test]
    fn precedence_matches_the_python_version() {
        // unary binds tighter than ^ (so -2^2 == (-2)^2), ^ is right-associative
        let p = parse("x = -2 ^ 2").unwrap();
        match &p.statements[0].kind {
            StmtKind::Assign {
                expr:
                    Expr::Binary {
                        op: BinOp::Pow,
                        left,
                        ..
                    },
                ..
            } => {
                assert!(matches!(**left, Expr::Unary { neg: true, .. }));
            }
            other => panic!("unexpected {other:?}"),
        }
        let p = parse("x = 2 ^ 3 ^ 2").unwrap();
        match &p.statements[0].kind {
            StmtKind::Assign {
                expr:
                    Expr::Binary {
                        op: BinOp::Pow,
                        right,
                        ..
                    },
                ..
            } => {
                assert!(matches!(**right, Expr::Binary { op: BinOp::Pow, .. }));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn blocks_and_if_chains() {
        let src = "if a < 1:\n  fd 1\nelif a < 2:\n  fd 2\nelse:\n  fd 3\n";
        match &stmts(src)[0] {
            StmtKind::If {
                branches,
                else_body,
            } => {
                assert_eq!(branches.len(), 2);
                assert_eq!(else_body.len(), 1);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn proc_definition_and_call() {
        let k = stmts("proc sq(a, b):\n  fd a\n\nsq(1, 2)\n");
        match &k[0] {
            StmtKind::ProcDef(p) => {
                assert_eq!(p.name, "sq");
                assert_eq!(p.params, vec!["a", "b"]);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(&k[1], StmtKind::Call { name, args } if name == "sq" && args.len() == 2));
    }

    #[test]
    fn record_block() {
        let k = stmts("record \"a.svg\":\n  fd 1\n");
        assert!(
            matches!(&k[0], StmtKind::Record { filename, body } if filename == "a.svg" && body.len() == 1)
        );
        assert!(parse("record a.svg:\n  fd 1").is_err());
    }

    #[test]
    fn wait_command() {
        assert_eq!(stmts("wait 0.01"), vec![StmtKind::Wait(Expr::Num(0.01))]);
        // any expression works
        assert!(matches!(
            &stmts("wait delay * 2")[0],
            StmtKind::Wait(Expr::Binary { .. })
        ));
        let e = parse("wait").unwrap_err();
        assert!(
            e.message.contains("needs a number, e.g. wait 0.5"),
            "{}",
            e.message
        );
        // like the other commands, the name can't be used for a variable
        assert!(
            parse("wait = 3")
                .unwrap_err()
                .message
                .contains("can't be used as a variable")
        );
    }

    #[test]
    fn procedures_cannot_take_the_name_of_a_command_or_function() {
        for name in [
            "fd",
            "bk",
            "lt",
            "rt",
            "pu",
            "pd",
            "ht",
            "st",
            "home",
            "clear",
            "reset",
            "instant",
            "setheading",
            "pensize",
            "speed",
            "wait",
            "timelimit",
            "goto",
            "line",
            "color",
            "rgb",
            "print",
        ] {
            let e = parse(&format!("proc {name}(n):\n  fd n\n")).unwrap_err();
            assert!(
                e.message.contains("already a command"),
                "{name}: {}",
                e.message
            );
            assert_eq!(e.line, 1);
        }
        for name in [
            "sin", "cos", "tan", "asin", "acos", "atan", "sqrt", "abs", "pow",
        ] {
            let e = parse(&format!("proc {name}(n):\n  fd n\n")).unwrap_err();
            assert!(
                e.message.contains("already a math function"),
                "{name}: {}",
                e.message
            );
        }
        // ordinary names, and the old names of renamed commands, are fine
        assert!(parse("proc square(n):\n  fd n\n").is_ok());
        assert!(parse("proc forward(n):\n  fd n\n").is_ok());
        assert!(!is_command("square") && !is_command("forward") && !is_command("sqrt"));
        assert!(is_command("fd") && is_command("color") && is_command("pu"));
    }

    #[test]
    fn friendly_errors() {
        let e = parse("fd").unwrap_err();
        assert!(e.message.contains("needs a number"));
        let e = parse("pensize = 3").unwrap_err();
        assert!(e.message.contains("can't be used as a variable"));
        let e = parse("foo").unwrap_err();
        assert!(e.message.contains("unknown command 'foo'"));
        let e = parse("x = sinn(3)").unwrap_err();
        assert!(e.message.contains("unknown function"));
        let e = parse("repeat 3:\nfd 1").unwrap_err();
        assert!(e.message.contains("indented block"));
        let e = parse("else:\n  fd 1").unwrap_err();
        assert!(e.message.contains("without a matching 'if'"));
        let e = parse("goto 1 2").unwrap_err();
        assert!(e.message.contains("parentheses"));
        assert_eq!(parse("fd 1\nfd (").unwrap_err().line, 2);
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let src = format!("x = {}1{}", "(".repeat(5000), ")".repeat(5000));
        assert!(
            parse(&src)
                .unwrap_err()
                .message
                .contains("nested too deeply")
        );
        let src = format!("x = {}1", "-".repeat(5000));
        assert!(parse(&src).is_err());
        let src = format!("x = 1{}", " + 1".repeat(5000));
        assert!(parse(&src).unwrap_err().message.contains("too long"));
    }
}
