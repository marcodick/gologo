//! Syntax tree.

use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

/// The built-in math functions. Trig functions work in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sqrt,
    Abs,
    /// `pow(a, b)`: a to the power b, the same as `a ^ b`.
    Pow,
}

impl Func {
    pub fn from_name(name: &str) -> Option<Func> {
        Some(match name {
            "sin" => Func::Sin,
            "cos" => Func::Cos,
            "tan" => Func::Tan,
            "asin" => Func::Asin,
            "acos" => Func::Acos,
            "atan" => Func::Atan,
            "sqrt" => Func::Sqrt,
            "abs" => Func::Abs,
            "pow" => Func::Pow,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Func::Sin => "sin",
            Func::Cos => "cos",
            Func::Tan => "tan",
            Func::Asin => "asin",
            Func::Acos => "acos",
            Func::Atan => "atan",
            Func::Sqrt => "sqrt",
            Func::Abs => "abs",
            Func::Pow => "pow",
        }
    }

    pub fn arity(self) -> usize {
        if self == Func::Pow { 2 } else { 1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    Var {
        name: String,
        line: usize,
    },
    /// Unary minus (`neg == true`) or plus.
    Unary {
        neg: bool,
        operand: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
        line: usize,
    },
    Call {
        func: Func,
        args: Vec<Expr>,
        line: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    Or(Box<Cond>, Box<Cond>),
    And(Box<Cond>, Box<Cond>),
    Not(Box<Cond>),
    Compare {
        op: CmpOp,
        left: Expr,
        right: Expr,
    },
    /// A bare expression used as a condition: true when non-zero.
    Truth(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PrintArg {
    Text(String),
    Value(Expr),
}

#[derive(Debug, PartialEq)]
pub struct ProcDef {
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub line: usize,
    pub kind: StmtKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    PenUp,
    PenDown,
    Home,
    Clear,
    Reset,
    HideTurtle,
    ShowTurtle,
    Instant,
    Forward(Expr),
    Backward(Expr),
    Left(Expr),
    Right(Expr),
    SetHeading(Expr),
    Width(Expr),
    Speed(Expr),
    /// `wait <seconds>`: do nothing for a while (for animations).
    Wait(Expr),
    /// `timelimit <seconds>`: the longest an animation may last before it is sped up.
    TimeLimit(Expr),
    SetXY(Expr, Expr),
    Line(Expr, Expr, Expr, Expr),
    /// `color "red"`
    Color(String),
    /// `rgb(100, 234, 17)`
    Rgb(Expr, Expr, Expr),
    Print(PrintArg),
    Assign {
        name: String,
        expr: Expr,
    },
    ProcDef(Arc<ProcDef>),
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Repeat {
        count: Expr,
        body: Vec<Stmt>,
    },
    If {
        branches: Vec<(Cond, Vec<Stmt>)>,
        else_body: Vec<Stmt>,
    },
    While {
        cond: Cond,
        body: Vec<Stmt>,
    },
    Record {
        filename: String,
        body: Vec<Stmt>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub statements: Vec<Stmt>,
}
