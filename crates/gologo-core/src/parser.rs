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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockContext {
    TopLevel,
    Proc,
    Func,
}

/// Whether `name` is one of the built-in commands (`fd`, `color`, `line`, `square`...).
///
/// `parse_command` is the one list of commands; asking it about `name` with nothing after the
/// name tells us whether it knows the word (a command that needs arguments then fails, which
/// is still "known").
fn is_command(name: &str) -> bool {
    let mut probe = Parser {
        tokens: vec![Token {
            tok: Tok::Eof,
            line: 1,
        }],
        pos: 0,
        depth: 0,
        context: BlockContext::TopLevel,
        loop_depth: 0,
    };
    !matches!(probe.parse_command(name), Ok(None))
}

/// Whether `name` is a reserved built-in word (a command, `str`, or a built-in/math function).
/// Keywords like `proc`, `if`, `break`, and `True` are already lexed as distinct tokens, not `Tok::Name`.
fn reserved_kind(name: &str) -> Option<&'static str> {
    if is_command(name) {
        Some("command")
    } else if name == "str" {
        Some("built-in function")
    } else if let Some(func) = Func::from_name(name) {
        Some(func.kind())
    } else {
        None
    }
}

fn function_call_example(name: &str) -> String {
    match Func::from_name(name).map(Func::arity) {
        Some(Arity::Exact(0)) => format!("{name}()"),
        _ => format!("{name}(...)"),
    }
}

pub fn parse(source: &str) -> Result<Program> {
    let tokens = tokenize(source)?;
    Parser {
        tokens,
        pos: 0,
        depth: 0,
        context: BlockContext::TopLevel,
        loop_depth: 0,
    }
    .parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    context: BlockContext,
    loop_depth: usize,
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
            Tok::Func => self.parse_func_def(),
            Tok::Return => self.parse_return(),
            Tok::Repeat => self.parse_repeat(),
            Tok::For => self.parse_for(),
            Tok::If => self.parse_if(),
            Tok::While => self.parse_while(),
            Tok::Break => self.parse_loop_control(StmtKind::Break, "break"),
            Tok::Continue => self.parse_loop_control(StmtKind::Continue, "continue"),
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

        if self.check(&Tok::Assign) {
            if let Some(kind) = reserved_kind(&name) {
                return Err(LogoError::new(
                    format!("'{name}' is a {kind}, so it can't be used as a variable name"),
                    line,
                ));
            }
            self.advance();
            let expr = self.parse_expr()?;
            self.end_of_statement()?;
            return Ok(Stmt {
                line,
                kind: StmtKind::Assign { name, expr },
            });
        }

        if let Some(kind) = self.parse_command(&name)? {
            self.end_of_statement()?;
            return Ok(Stmt { line, kind });
        }

        if let Some(kind) = reserved_kind(&name) {
            let call = function_call_example(&name);
            return Err(LogoError::new(
                format!(
                    "'{name}' is a {kind} that returns a value - use it in an expression, e.g. x = {call}"
                ),
                line,
            ));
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
            "color" => Color(self.parse_color_arg()?),
            "rgb" => {
                let mut a = self.parse_paren_args(3)?;
                let b = a.pop().unwrap();
                let g = a.pop().unwrap();
                let r = a.pop().unwrap();
                Rgb(r, g, b)
            }
            "print" | "printsep" => self.parse_print(name == "printsep")?,
            _ if is_shape_command(name) => self.parse_shape_command(name)?,
            _ => return Ok(None),
        };
        Ok(Some(kind))
    }

    fn parse_print(&mut self, spaced: bool) -> Result<StmtKind> {
        let args = if spaced {
            self.expect(
                Tok::LParen,
                "'(' - 'printsep' needs at least two values in parentheses, e.g. printsep(3, 4)",
            )?;
            let args = self.parse_positional_args()?;
            let close = self.expect(Tok::RParen, "')'")?;
            if args.len() < 2 {
                return Err(LogoError::new(
                    "'printsep' needs at least two arguments, e.g. printsep(3, 4) \
                     (use 'print' for one value)",
                    close.line,
                ));
            }
            args
        } else if self.print_has_arg_list() {
            self.parse_call_args()?
        } else {
            vec![self.parse_expr()?]
        };
        Ok(StmtKind::Print { args, spaced })
    }

    /// A single argument is parsed as an expression so `print (2 + 3) * 4` still works.
    fn print_has_arg_list(&self) -> bool {
        if !self.check(&Tok::LParen) {
            return false;
        }
        let tokens = &self.tokens[self.pos + 1..];
        if matches!(tokens.first().map(|t| &t.tok), Some(Tok::RParen)) {
            return true;
        }
        let mut depth = 0;
        for token in tokens {
            match token.tok {
                Tok::Comma if depth == 0 => return true,
                Tok::RParen if depth == 0 => break,
                Tok::LParen => depth += 1,
                Tok::RParen => depth -= 1,
                Tok::Newline | Tok::Eof => break,
                _ => {}
            }
        }
        false
    }

    /// The single expression after a one-argument command like `fd`.
    fn parse_command_arg(&mut self, name: &str) -> Result<Expr> {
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

    /// `color <expr>` or `color(<expr>)`, e.g. `color "red"`, `color c`, or `color str(...)`.
    fn parse_color_arg(&mut self) -> Result<Expr> {
        let hint = |line| {
            LogoError::new(
                "color needs a color name as text, e.g. color \"red\" \
                 (for red, green and blue numbers, use rgb(100, 234, 17))",
                line,
            )
        };
        if self.check(&Tok::Newline) || self.at_end() || self.print_has_arg_list() {
            return Err(hint(self.peek().line));
        }
        let expr = self.parse_expr()?;
        if matches!(self.peek().tok, Tok::Number(_)) {
            return Err(hint(self.peek().line));
        }
        Ok(expr)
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

    fn parse_shape_command(&mut self, name: &str) -> Result<StmtKind> {
        let expected = if name.ends_with("rectangle") { 4 } else { 3 };
        let open = self.expect(
            Tok::LParen,
            "'(' - commands with several values need parentheses, e.g. square(0, 0, 10)",
        )?;
        let args = self.parse_positional_args()?;
        let rotation = if self.eat(&Tok::Comma) {
            let (option, line) = self.expect_name("an option name")?;
            if option != "rotate" || !is_rectangle_command(name) {
                return Err(LogoError::new(
                    format!("'{name}' has no '{option}' option"),
                    line,
                ));
            }
            self.expect(Tok::Assign, "'='")?;
            Some(self.parse_expr()?)
        } else {
            None
        };
        self.expect(Tok::RParen, "')'")?;
        if args.len() != expected {
            return Err(LogoError::new(
                format!("'{name}' expects {expected} arguments, got {}", args.len()),
                open.line,
            ));
        }
        Ok(StmtKind::Shape {
            name: name.to_string(),
            args,
            rotation,
        })
    }

    // Stop before a comma followed by a named option (used by shape commands with `rotate=`).
    fn parse_positional_args(&mut self) -> Result<Vec<Expr>> {
        let mut args = Vec::new();
        if !self.check(&Tok::RParen) {
            args.push(self.parse_expr()?);
            while self.check(&Tok::Comma) {
                if matches!(
                    self.tokens.get(self.pos + 1..self.pos + 3),
                    Some([
                        Token {
                            tok: Tok::Name(_),
                            ..
                        },
                        Token {
                            tok: Tok::Assign,
                            ..
                        }
                    ])
                ) {
                    break;
                }
                self.advance();
                args.push(self.parse_expr()?);
            }
        }
        Ok(args)
    }

    fn parse_callable_header(
        &mut self,
        keyword: &str,
        what: &str,
    ) -> Result<(String, Vec<String>)> {
        let (name, name_line) = self.expect_name(&format!("a {what} name after '{keyword}'"))?;
        // A procedure or function with such a name could never be called: the command or built-in
        // function wins.
        if let Some(kind) = reserved_kind(&name) {
            return Err(LogoError::new(
                format!(
                    "'{name}' is already a {kind}, so it can't be the name of a {what} - \
                     choose another name"
                ),
                name_line,
            ));
        }
        self.expect(Tok::LParen, "'('")?;
        let mut params = Vec::new();
        if !self.check(&Tok::RParen) {
            params.push(self.parse_param_name()?);
            while self.eat(&Tok::Comma) {
                params.push(self.parse_param_name()?);
            }
        }
        self.expect(Tok::RParen, "')'")?;
        self.expect(Tok::Colon, "':'")?;
        Ok((name, params))
    }

    fn parse_param_name(&mut self) -> Result<String> {
        let (param, line) = self.expect_name("a parameter name")?;
        if let Some(kind) = reserved_kind(&param) {
            return Err(LogoError::new(
                format!("'{param}' is a {kind}, so it can't be used as a parameter name"),
                line,
            ));
        }
        Ok(param)
    }

    fn parse_body_in_context(&mut self, context: BlockContext) -> Result<Vec<Stmt>> {
        let prev_context = self.context;
        let prev_loop_depth = self.loop_depth;
        self.context = context;
        self.loop_depth = 0;
        let body = self.parse_block();
        self.context = prev_context;
        self.loop_depth = prev_loop_depth;
        body
    }

    fn parse_loop_block(&mut self) -> Result<Vec<Stmt>> {
        self.loop_depth += 1;
        let body = self.parse_block();
        self.loop_depth -= 1;
        body
    }

    fn parse_loop_control(&mut self, kind: StmtKind, word: &str) -> Result<Stmt> {
        let line = self.advance().line;
        if self.loop_depth == 0 {
            return Err(LogoError::new(
                format!("'{word}' can only be used inside a loop ('repeat', 'for', or 'while')"),
                line,
            ));
        }
        self.end_of_statement()?;
        Ok(Stmt { line, kind })
    }

    fn parse_proc_def(&mut self) -> Result<Stmt> {
        let line = self.advance().line; // 'proc'
        let (name, params) = self.parse_callable_header("proc", "procedure")?;
        let body = self.parse_body_in_context(BlockContext::Proc)?;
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

    fn parse_func_def(&mut self) -> Result<Stmt> {
        let line = self.advance().line; // 'func'
        let (name, params) = self.parse_callable_header("func", "function")?;
        let body = self.parse_body_in_context(BlockContext::Func)?;
        Ok(Stmt {
            line,
            kind: StmtKind::FuncDef(Arc::new(FuncDef {
                name,
                params,
                body,
                line,
            })),
        })
    }

    fn parse_return(&mut self) -> Result<Stmt> {
        let line = self.advance().line; // 'return'
        let value = match self.context {
            BlockContext::TopLevel => {
                return Err(LogoError::new(
                    "'return' can only be used inside a 'func' or 'proc'",
                    line,
                ));
            }
            BlockContext::Proc => {
                if !self.check(&Tok::Newline) && !self.at_end() {
                    return Err(LogoError::new(
                        "a 'proc' cannot return a value - use bare 'return' to exit early, or \
                         define it with 'func' to return a value",
                        line,
                    ));
                }
                None
            }
            BlockContext::Func => {
                if self.check(&Tok::Newline) || self.at_end() {
                    return Err(LogoError::new(
                        "'return' inside a 'func' needs a value, e.g. return x * x",
                        line,
                    ));
                }
                Some(self.parse_expr()?)
            }
        };
        self.end_of_statement()?;
        Ok(Stmt {
            line,
            kind: StmtKind::Return(value),
        })
    }

    fn parse_repeat(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let count = self.parse_expr()?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_loop_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::Repeat { count, body },
        })
    }

    fn parse_for(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let (variable, name_line) = self.expect_name("a loop variable after 'for'")?;
        if let Some(kind) = reserved_kind(&variable) {
            return Err(LogoError::new(
                format!("'{variable}' is a {kind}, so it can't be used as a variable name"),
                name_line,
            ));
        }
        self.expect(Tok::Name("from".into()), "'from' after the loop variable")?;
        let start = self.parse_expr()?;
        self.expect(Tok::Name("to".into()), "'to' after the starting value")?;
        let end = self.parse_expr()?;
        let step = if self.eat(&Tok::Name("step".into())) {
            Some(self.parse_expr()?)
        } else {
            None
        };
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_loop_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::For {
                variable,
                start,
                end,
                step,
                body,
            },
        })
    }

    fn parse_if(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let cond = self.parse_expr()?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_block()?;
        let mut branches = vec![(cond, body)];
        let mut else_body = Vec::new();
        while self.check(&Tok::Elif) {
            self.advance();
            let c = self.parse_expr()?;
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
        let cond = self.parse_expr()?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_loop_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::While { cond, body },
        })
    }

    fn parse_record(&mut self) -> Result<Stmt> {
        let line = self.advance().line;
        let filename = self.parse_expr()?;
        self.expect(Tok::Colon, "':'")?;
        let body = self.parse_block()?;
        Ok(Stmt {
            line,
            kind: StmtKind::Record { filename, body },
        })
    }

    // ---- expressions ---------------------------------------------------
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
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr> {
        let mut left = self.parse_and()?;
        let mut count = 0;
        while self.eat(&Tok::Or) {
            count += 1;
            self.chain_check(count)?;
            let right = self.parse_and()?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr> {
        let mut left = self.parse_not()?;
        let mut count = 0;
        while self.eat(&Tok::And) {
            count += 1;
            self.chain_check(count)?;
            let right = self.parse_not()?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<Expr> {
        if self.eat(&Tok::Not) {
            let inner = self.guarded(|p| p.parse_not())?;
            return Ok(Expr::Not(Box::new(inner)));
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expr> {
        let left = self.parse_add()?;
        let op = match self.peek().tok {
            Tok::Lt => CmpOp::Lt,
            Tok::Gt => CmpOp::Gt,
            Tok::Le => CmpOp::Le,
            Tok::Ge => CmpOp::Ge,
            Tok::EqEq => CmpOp::Eq,
            Tok::Ne => CmpOp::Ne,
            _ => return Ok(left),
        };
        let line = self.advance().line;
        let right = self.parse_add()?;
        Ok(Expr::Compare {
            op,
            left: Box::new(left),
            right: Box::new(right),
            line,
        })
    }

    fn parse_add(&mut self) -> Result<Expr> {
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
        let line = self.advance().line;
        let operand = self.guarded(|p| p.parse_unary())?;
        Ok(Expr::Unary {
            neg,
            operand: Box::new(operand),
            line,
        })
    }

    fn parse_atom(&mut self) -> Result<Expr> {
        let tok = self.peek().clone();
        match tok.tok {
            Tok::Number(n) => {
                self.advance();
                Ok(Expr::Num(n))
            }
            Tok::Bool(b) => {
                self.advance();
                Ok(Expr::Bool(b))
            }
            Tok::Str(text) => {
                self.advance();
                Ok(Expr::Text(text))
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
                    let args = self.guarded(|p| p.parse_call_args())?;
                    if name == "str" {
                        return Ok(Expr::StrCall(args));
                    }
                    if let Some(func) = Func::from_name(&name) {
                        return Ok(Expr::Call {
                            func,
                            args,
                            line: tok.line,
                        });
                    }
                    if is_command(&name) {
                        return Err(LogoError::new(
                            format!("'{name}' is a command and does not return a value"),
                            tok.line,
                        ));
                    }
                    return Ok(Expr::UserCall {
                        name,
                        args,
                        line: tok.line,
                    });
                }
                if let Some(kind) = reserved_kind(&name) {
                    let message = if is_command(&name) {
                        format!("'{name}' is a {kind}, so it can't be used as a variable")
                    } else {
                        let call = function_call_example(&name);
                        format!("'{name}' is a {kind} - call it with parentheses, e.g. {call}")
                    };
                    return Err(LogoError::new(message, tok.line));
                }
                Ok(Expr::Var {
                    name,
                    line: tok.line,
                })
            }
            other => Err(LogoError::new(
                format!(
                    "expected a value (number, True/False, or variable) but found {}",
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
    fn rotate_only_works_as_the_final_option_of_square_and_rectangle_commands() {
        for source in [
            "circle(0, 0, 10, rotate=30)",
            "point(0, 0, 10, rotate=30)",
            "square(0, 0, 10, turn=30)",
            "filledsquare(0, 0, 10, rotate=30, rotate=40)",
            "filledrectangle(0, 0, 10, rotate=30, 20)",
            "square(0, 0, 10, rotate=)",
        ] {
            assert!(parse(source).is_err(), "{source}");
        }
        assert!(parse("rotate = 10\nsquare(0, 0, rotate, rotate=rotate)").is_ok());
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
        assert_eq!(
            stmts("color \"red\""),
            vec![StmtKind::Color(Expr::Text("red".into()))]
        );
        assert_eq!(
            stmts("color(\"red\")"),
            vec![StmtKind::Color(Expr::Text("red".into()))]
        );
        assert_eq!(
            stmts("color (\"light blue\")"),
            vec![StmtKind::Color(Expr::Text("light blue".into()))]
        );
        assert!(matches!(
            &stmts("color c")[0],
            StmtKind::Color(Expr::Var { name, .. }) if name == "c"
        ));
        assert!(matches!(
            &stmts("color(c)")[0],
            StmtKind::Color(Expr::Var { name, .. }) if name == "c"
        ));
        assert!(matches!(
            &stmts("color str(\"light \", \"blue\")")[0],
            StmtKind::Color(Expr::StrCall(args)) if args.len() == 2
        ));
        assert!(matches!(
            &stmts("color(str(\"light \", \"blue\"))")[0],
            StmtKind::Color(Expr::StrCall(args)) if args.len() == 2
        ));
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
        // `color` wants a single text expression; multiple numbers (the old way) point to rgb()
        for bad in [
            "color 100 234 17",
            "color(100, 234, 17)",
            "color(\"red\", \"blue\")",
            "color()",
            "color",
        ] {
            let e = parse(bad).unwrap_err();
            assert!(
                e.message.contains("color name as text"),
                "{bad}: {}",
                e.message
            );
            assert!(
                e.message.contains("rgb(100, 234, 17)"),
                "{bad}: {}",
                e.message
            );
        }
        assert!(parse("color(\"red\"").is_err());
        assert!(parse("color \"red\")").is_err());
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
    fn printsep_requires_at_least_two_arguments() {
        assert!(matches!(
            &stmts("printsep(1, 2)")[0],
            StmtKind::Print { args, spaced: true } if args.len() == 2
        ));
        assert!(matches!(
            &stmts("printsep(\"a\", 2, 3)")[0],
            StmtKind::Print { args, spaced: true } if args.len() == 3
        ));
        for bad in ["printsep()", "printsep(1)", "printsep(\"hi\")"] {
            let e = parse(bad).unwrap_err();
            assert!(e.message.contains("at least two"), "{bad}: {}", e.message);
        }
        for bad in ["printsep 1", "printsep \"hi\"", "printsep"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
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
    fn for_headers_accept_expressions_and_contextual_keywords() {
        let kinds = stmts("for i from from + 1 to to step step:\n  print i\n");
        assert!(matches!(
            &kinds[0],
            StmtKind::For { variable, step: Some(Expr::Var { name, .. }), body, .. }
                if variable == "i" && name == "step" && body.len() == 1
        ));
        assert!(parse("from = 1\nto = 10\nstep = 2\n").is_ok());
        for (src, message) in [
            ("for i 1 to 3:\n  print i", "'from'"),
            ("for i from 1 3:\n  print i", "'to'"),
            ("for i from 1 to 3 step:\n  print i", "expected a value"),
            (
                "for fd from 1 to 3:\n  print fd",
                "can't be used as a variable",
            ),
        ] {
            let error = parse(src).unwrap_err();
            assert_eq!(error.line, 1);
            assert!(error.message.contains(message), "{src}: {error}");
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
            matches!(&k[0], StmtKind::Record { filename: Expr::Text(filename), body } if filename == "a.svg" && body.len() == 1)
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
    fn procedures_and_functions_cannot_take_the_name_of_a_command_or_math_function() {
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
            "printsep",
            "square",
            "filledsquare",
            "rectangle",
            "filledrectangle",
            "circle",
            "filledcircle",
            "point",
        ] {
            for def in [
                format!("proc {name}(n):\n  fd n\n"),
                format!("func {name}(n):\n  return n\n"),
            ] {
                let e = parse(&def).unwrap_err();
                assert!(
                    e.message.contains("already a command"),
                    "{def}: {}",
                    e.message
                );
                assert_eq!(e.line, 1);
            }
            let e = parse(&format!("{name} = 1\n")).unwrap_err();
            assert!(
                e.message.contains("can't be used as a variable"),
                "{name}: {}",
                e.message
            );
            for bad_param in [
                format!("proc f({name}):\n  print 1\n"),
                format!("func f({name}):\n  return 1\n"),
            ] {
                let e = parse(&bad_param).unwrap_err();
                assert!(
                    e.message.contains("can't be used as a parameter"),
                    "{bad_param}: {}",
                    e.message
                );
            }
            let e = parse(&format!("for {name} from 1 to 3:\n  print 1\n")).unwrap_err();
            assert!(
                e.message.contains("can't be used as a variable"),
                "{name}: {}",
                e.message
            );
            let e = parse(&format!("print {name}\n")).unwrap_err();
            assert!(
                e.message.contains("can't be used as a variable"),
                "{name}: {}",
                e.message
            );
        }
        for name in [
            "sin", "cos", "tan", "asin", "acos", "atan", "sqrt", "abs", "floor", "ceil", "round",
            "log", "exp", "pow", "mod", "min", "max", "random", "randint", "xcoor", "ycoor",
            "heading", "str",
        ] {
            let expected_kind = if matches!(
                name,
                "str" | "random" | "randint" | "xcoor" | "ycoor" | "heading"
            ) {
                "built-in function"
            } else {
                "math function"
            };
            for def in [
                format!("proc {name}(n):\n  fd n\n"),
                format!("func {name}(n):\n  return n\n"),
            ] {
                let e = parse(&def).unwrap_err();
                assert!(
                    e.message.contains(&format!("already a {expected_kind}")),
                    "{def}: {}",
                    e.message
                );
            }
            let e = parse(&format!("{name} = 1\n")).unwrap_err();
            assert!(
                e.message.contains("can't be used as a variable"),
                "{name}: {}",
                e.message
            );
            let e = parse(&format!("proc f({name}):\n  print 1\n")).unwrap_err();
            assert!(
                e.message.contains("can't be used as a parameter"),
                "{name}: {}",
                e.message
            );
            let e = parse(&format!("for {name} from 1 to 3:\n  print 1\n")).unwrap_err();
            assert!(
                e.message.contains("can't be used as a variable"),
                "{name}: {}",
                e.message
            );
            let e = parse(&format!("print {name}\n")).unwrap_err();
            assert!(e.message.contains("parentheses"), "{name}: {}", e.message);
            let e = parse(&format!("{name}()\n")).unwrap_err();
            assert!(
                e.message.contains("returns a value"),
                "{name}(): {}",
                e.message
            );
        }
        for kw in [
            "proc", "func", "return", "repeat", "for", "if", "elif", "else", "while", "break",
            "continue", "record", "and", "or", "not", "True", "False",
        ] {
            assert!(parse(&format!("{kw} = 1\n")).is_err(), "{kw} = 1");
            assert!(
                parse(&format!("proc {kw}():\n  pu\n")).is_err(),
                "proc {kw}"
            );
            assert!(
                parse(&format!("func {kw}():\n  return 1\n")).is_err(),
                "func {kw}"
            );
            assert!(
                parse(&format!("proc f({kw}):\n  pu\n")).is_err(),
                "param {kw}"
            );
            assert!(
                parse(&format!("for {kw} from 1 to 3:\n  pu\n")).is_err(),
                "for {kw}"
            );
        }
        // ordinary names, and the old names of renamed commands, are fine
        assert!(parse("proc draw_square(n):\n  fd n\n").is_ok());
        assert!(parse("func sq(n):\n  return n * n\n").is_ok());
        assert!(parse("proc forward(n):\n  fd n\n").is_ok());
        assert!(parse("func forward(n):\n  return n\n").is_ok());
        assert!(is_command("square") && is_command("circle") && is_command("point"));
        assert!(!is_command("forward") && !is_command("sqrt"));
        assert!(is_command("fd") && is_command("color") && is_command("pu"));
    }

    #[test]
    fn func_and_return_parsing() {
        let k = stmts("func sq(x):\n  return x * x\ny = sq(4)\n");
        match &k[0] {
            StmtKind::FuncDef(f) => {
                assert_eq!(f.name, "sq");
                assert_eq!(f.params, vec!["x"]);
                assert!(matches!(f.body[0].kind, StmtKind::Return(Some(_))));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(
            &k[1],
            StmtKind::Assign {
                expr: Expr::UserCall { name, args, .. },
                ..
            } if name == "sq" && args.len() == 1
        ));

        // bare return inside proc is allowed
        assert!(parse("proc stop(n):\n  if n < 0:\n    return\n  fd n\n").is_ok());
        // return outside proc/func is rejected
        assert!(parse("return\n").is_err());
        assert!(parse("return 1\n").is_err());
        // return with value inside proc is rejected
        assert!(parse("proc p(x):\n  return x\n").is_err());
        // bare return inside func is rejected
        assert!(parse("func f(x):\n  return\n").is_err());
        // nested proc inside func and func inside proc track their own return rules
        assert!(parse("func f(x):\n  proc p():\n    return\n  return x\n").is_ok());
        assert!(parse("func f(x):\n  proc p():\n    return 1\n  return x\n").is_err());
        assert!(parse("proc p(x):\n  func f(y):\n    return y\n  return\n").is_ok());
        assert!(parse("proc p(x):\n  func f(y):\n    return\n  return\n").is_err());
    }

    #[test]
    fn break_and_continue_parsing() {
        // allowed in repeat, for, while (including nested if/record and loops inside proc/func)
        assert!(parse("repeat 5:\n  break\n").is_ok());
        assert!(parse("repeat 5:\n  continue\n").is_ok());
        assert!(
            parse("for i from 1 to 5:\n  if i == 3:\n    break\n  else:\n    continue\n").is_ok()
        );
        assert!(parse("while True:\n  record \"a.svg\":\n    break\n").is_ok());
        assert!(parse("proc p():\n  repeat 3:\n    break\n").is_ok());
        assert!(parse("func f():\n  for i from 1 to 5:\n    if i == 2:\n      continue\n    if i == 4:\n      break\n  return 1\n").is_ok());

        // rejected outside loops, including inside proc/func declared within a loop
        for (src, word) in [
            ("break\n", "break"),
            ("continue\n", "continue"),
            ("if True:\n  break\n", "break"),
            ("proc p():\n  continue\n", "continue"),
            ("func f():\n  break\n  return 1\n", "break"),
            ("repeat 3:\n  proc p():\n    break\n", "break"),
            (
                "while True:\n  func f():\n    continue\n    return 1\n",
                "continue",
            ),
        ] {
            let e = parse(src).unwrap_err();
            assert!(
                e.message
                    .contains(&format!("'{word}' can only be used inside a loop")),
                "{src}: {}",
                e.message
            );
        }

        // trailing tokens after break/continue are rejected
        assert!(parse("repeat 3:\n  break 1\n").is_err());
        assert!(parse("repeat 3:\n  continue 1\n").is_err());
        assert!(parse("repeat 3:\n  break()\n").is_err());

        // 0-arg built-in functions hint empty parens when referenced without parens
        for name in ["random", "xcoor", "ycoor", "heading"] {
            let e = parse(&format!("print {name}\n")).unwrap_err();
            assert!(
                e.message.contains(&format!("{name}()")),
                "{name}: {}",
                e.message
            );
        }
    }

    #[test]
    fn friendly_errors() {
        let e = parse("fd").unwrap_err();
        assert!(e.message.contains("needs a number"));
        let e = parse("pensize = 3").unwrap_err();
        assert!(e.message.contains("can't be used as a variable"));
        let e = parse("foo").unwrap_err();
        assert!(e.message.contains("unknown command 'foo'"));
        let e = parse("x = fd(3)").unwrap_err();
        assert!(e.message.contains("does not return a value"));
        let e = parse("x = square(0, 0, 10)").unwrap_err();
        assert!(e.message.contains("does not return a value"));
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
        let src = format!("x = {}1{}", "f(".repeat(5000), ")".repeat(5000));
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
        let src = format!("x = True{}", " and True".repeat(5000));
        assert!(parse(&src).unwrap_err().message.contains("too long"));
        let src = format!("x = True{}", " or False".repeat(5000));
        assert!(parse(&src).unwrap_err().message.contains("too long"));
        let src = format!("x = {}True", "not ".repeat(5000));
        assert!(
            parse(&src)
                .unwrap_err()
                .message
                .contains("nested too deeply")
        );
    }

    #[test]
    fn boolean_expressions_and_precedence() {
        // `and` binds tighter than `or`, `not` binds tighter than `and`
        match &stmts("x = True or False and not False")[0] {
            StmtKind::Assign {
                expr: Expr::Or(left, right),
                ..
            } => {
                assert_eq!(**left, Expr::Bool(true));
                assert!(matches!(
                    **right,
                    Expr::And(ref a, ref b)
                        if **a == Expr::Bool(false) && matches!(**b, Expr::Not(_))
                ));
            }
            other => panic!("unexpected {other:?}"),
        }

        // Parenthesized boolean expressions work in conditions, assignments, and print
        assert!(parse("if (a < 1 or b < 2) and not done:\n  fd 1\n").is_ok());
        assert!(parse("ok = (1 < 2) == True\nprint (not ok) or True\n").is_ok());

        // True / False are keywords, not variable or procedure names
        assert!(parse("True = 1\n").is_err());
        assert!(parse("False = 0\n").is_err());
        assert!(parse("proc True():\n  fd 1\n").is_err());
        assert!(parse("func False():\n  return 0\n").is_err());
    }
}
