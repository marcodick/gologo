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

/// How many arguments a built-in function accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arity {
    Exact(usize),
    Range(usize, usize),
    AtLeast(usize),
}

impl Arity {
    pub fn matches(self, count: usize) -> bool {
        match self {
            Arity::Exact(n) => count == n,
            Arity::Range(min, max) => (min..=max).contains(&count),
            Arity::AtLeast(min) => count >= min,
        }
    }

    pub fn describe(self) -> String {
        match self {
            Arity::Exact(n) => format!("{n} argument(s)"),
            Arity::Range(min, max) => format!("{min} or {max} argument(s)"),
            Arity::AtLeast(min) => format!("at least {min} argument(s)"),
        }
    }
}

/// Built-in functions that return a number. Trig functions work in degrees.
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
    Floor,
    Ceil,
    Round,
    Log,
    Exp,
    /// `pow(a, b)`: a to the power b, the same as `a ^ b`.
    Pow,
    Mod,
    Min,
    Max,
    Random,
    RandInt,
    XCoor,
    YCoor,
    Heading,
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
            "floor" => Func::Floor,
            "ceil" => Func::Ceil,
            "round" => Func::Round,
            "log" => Func::Log,
            "exp" => Func::Exp,
            "pow" => Func::Pow,
            "mod" => Func::Mod,
            "min" => Func::Min,
            "max" => Func::Max,
            "random" => Func::Random,
            "randint" => Func::RandInt,
            "xcoor" => Func::XCoor,
            "ycoor" => Func::YCoor,
            "heading" => Func::Heading,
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
            Func::Floor => "floor",
            Func::Ceil => "ceil",
            Func::Round => "round",
            Func::Log => "log",
            Func::Exp => "exp",
            Func::Pow => "pow",
            Func::Mod => "mod",
            Func::Min => "min",
            Func::Max => "max",
            Func::Random => "random",
            Func::RandInt => "randint",
            Func::XCoor => "xcoor",
            Func::YCoor => "ycoor",
            Func::Heading => "heading",
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Func::Random | Func::RandInt | Func::XCoor | Func::YCoor | Func::Heading => {
                "built-in function"
            }
            _ => "math function",
        }
    }

    pub fn arity(self) -> Arity {
        match self {
            Func::Random | Func::XCoor | Func::YCoor | Func::Heading => Arity::Exact(0),
            Func::Log => Arity::Range(1, 2),
            Func::Pow | Func::Mod | Func::RandInt => Arity::Exact(2),
            Func::Min | Func::Max => Arity::AtLeast(1),
            Func::Sin
            | Func::Cos
            | Func::Tan
            | Func::Asin
            | Func::Acos
            | Func::Atan
            | Func::Sqrt
            | Func::Abs
            | Func::Floor
            | Func::Ceil
            | Func::Round
            | Func::Exp => Arity::Exact(1),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    Bool(bool),
    Text(String),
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
    StrCall(Vec<Expr>),
    UserCall {
        name: String,
        args: Vec<Expr>,
        line: usize,
    },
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
    /// `color "red"` or `color expr`
    Color(Expr),
    /// `rgb(100, 234, 17)`
    Rgb(Expr, Expr, Expr),
    Print {
        args: Vec<Expr>,
        spaced: bool,
    },
    Assign {
        name: String,
        expr: Expr,
    },
    ProcDef(Arc<ProcDef>),
    FuncDef(Arc<FuncDef>),
    Return(Option<Expr>),
    Break,
    Continue,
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
    For {
        variable: String,
        start: Expr,
        end: Expr,
        step: Option<Expr>,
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
        filename: Expr,
        body: Vec<Stmt>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub statements: Vec<Stmt>,
}
