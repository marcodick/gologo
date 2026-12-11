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
    Mod,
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
            "mod" => Func::Mod,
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
            Func::Mod => "mod",
        }
    }

    pub fn arity(self) -> usize {
        if matches!(self, Func::Pow | Func::Mod) {
            2
        } else {
            1
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    Bool(bool),
    Var {
        name: String,
        line: usize,
    },
    /// Unary minus (`neg == true`) or plus.
    Unary {
        neg: bool,
        operand: Box<Expr>,
        line: usize,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
        line: usize,
    },
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Compare {
        op: CmpOp,
        left: Box<Expr>,
        right: Box<Expr>,
        line: usize,
    },
    Call {
        func: Func,
        args: Vec<Expr>,
        line: usize,
    },
    UserCall {
        name: String,
        args: Vec<Expr>,
        line: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum PrintArg {
    Text(String),
    Value(Expr),
}

pub(crate) fn is_rectangle_command(name: &str) -> bool {
    matches!(
        name,
        "square" | "filledsquare" | "rectangle" | "filledrectangle"
    )
}

pub(crate) fn is_shape_command(name: &str) -> bool {
    is_rectangle_command(name) || matches!(name, "circle" | "filledcircle" | "point")
}

#[derive(Debug, PartialEq)]
pub struct ProcDef {
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    pub line: usize,
}

#[derive(Debug, PartialEq)]
pub struct FuncDef {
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
    Print {
        args: Vec<PrintArg>,
        spaced: bool,
    },
    Assign {
        name: String,
        expr: Expr,
    },
    ProcDef(Arc<ProcDef>),
    FuncDef(Arc<FuncDef>),
    Return(Option<Expr>),
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Shape {
        name: String,
        args: Vec<Expr>,
        rotation: Option<Expr>,
    },
    Repeat {
        count: Expr,
        body: Vec<Stmt>,
    },
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        else_body: Vec<Stmt>,
    },
    While {
        cond: Expr,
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
