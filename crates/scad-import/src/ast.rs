//! The OpenSCAD abstract syntax tree.
//!
//! OpenSCAD is a small imperative language that *instantiates modules* to build
//! geometry (there is no single expression that is "the model"): a program is a
//! sequence of statements, and the geometry they instantiate is implicitly
//! unioned. We therefore parse a program of [`Stmt`]s, where geometry comes from
//! module calls, and evaluate them in order (see [`crate::eval`]).
//!
//! Every node carries a source [`Pos`] so a diagnostic can name a line and
//! column — the Shell surfaces these verbatim.

/// A source position: 1-based line and column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}", self.line, self.col)
    }
}

/// A value with its source position.
#[derive(Clone, Debug)]
pub struct Spanned<T> {
    pub pos: Pos,
    pub node: T,
}

impl<T> Spanned<T> {
    pub fn new(pos: Pos, node: T) -> Self {
        Self { pos, node }
    }
}

pub type Expr = Spanned<ExprKind>;
pub type Stmt = Spanned<StmtKind>;

/// A named argument, with an optional `name =` prefix (`translate(v=[1,2,3])`).
#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
}

/// A formal parameter of a module or function, with an optional default.
#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub default: Option<Expr>,
}

/// The four OpenSCAD modifier characters that prefix a module instantiation.
///
/// They are *not* combinable in the language; the parser keeps the last seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifier {
    /// `*` — disable this subtree (drop it entirely).
    pub disable: bool,
    /// `!` — make this subtree the root of the model.
    pub root: bool,
    /// `#` — debug highlight: still geometry, so we import it unchanged.
    pub highlight: bool,
    /// `%` — background: excluded from the exported model, so we drop it.
    pub background: bool,
}

impl Modifier {
    /// Whether this modifier removes the subtree from the model.
    pub fn drops(&self) -> bool {
        self.disable || self.background
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// One element of a list literal, which may be a comprehension clause.
#[derive(Clone, Debug)]
pub enum ListElem {
    /// A plain element.
    Expr(Expr),
    /// `each expr` — splice the elements of a list into the enclosing list.
    Each(Expr),
    /// `for (bindings) body…`
    For {
        bindings: Vec<Binding>,
        body: Vec<ListElem>,
    },
    /// `if (cond) then… [else …]`
    If {
        cond: Expr,
        then: Vec<ListElem>,
        els: Vec<ListElem>,
    },
    /// `let (bindings) body…`
    Let {
        bindings: Vec<Binding>,
        body: Vec<ListElem>,
    },
}

/// A `name = expr` binding, as used by `for` and `let`.
#[derive(Clone, Debug)]
pub struct Binding {
    pub name: String,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Num(f64),
    Str(String),
    Bool(bool),
    Undef,
    /// A variable or special variable (`$fn`); resolved at evaluation.
    Ident(String),
    /// `[a, b, …]`, possibly with comprehension clauses.
    List(Vec<ListElem>),
    /// `[start : end]` or `[start : step : end]`.
    Range {
        start: Box<Expr>,
        step: Option<Box<Expr>>,
        end: Box<Expr>,
    },
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        els: Box<Expr>,
    },
    /// `base[index]`
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    /// `name(args)` — a built-in or user-defined function, or a value of
    /// function type held in a variable.
    Call {
        name: String,
        args: Vec<Arg>,
    },
    /// `let (bindings) body`
    Let {
        bindings: Vec<Binding>,
        body: Box<Expr>,
    },
    /// `function (params) body`
    Function {
        params: Vec<Param>,
        body: Box<Expr>,
    },
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    /// `name = expr;`
    Assign { name: String, value: Expr },
    /// `module name(params) body`
    ModuleDef {
        name: String,
        params: Vec<Param>,
        body: Vec<Stmt>,
    },
    /// `function name(params) = expr;`
    FunctionDef {
        name: String,
        params: Vec<Param>,
        body: Expr,
    },
    /// `modifier* name(args) children` — the one geometry-producing statement.
    Call {
        modifier: Modifier,
        name: String,
        args: Vec<Arg>,
        children: Vec<Stmt>,
    },
    /// `{ … }`
    Block(Vec<Stmt>),
    /// `if (cond) then [else els]`
    If {
        cond: Expr,
        then: Vec<Stmt>,
        els: Option<Vec<Stmt>>,
    },
    /// `for (bindings) body`, or `intersection_for` when `intersect`.
    For {
        bindings: Vec<Binding>,
        body: Vec<Stmt>,
        intersect: bool,
    },
    /// `let (bindings) body` as a statement.
    Let {
        bindings: Vec<Binding>,
        body: Vec<Stmt>,
    },
    /// `include <path>` — inline the file's statements and definitions.
    Include(String),
    /// `use <path>` — bring in only the file's modules and functions.
    Use(String),
    /// A lone `;`.
    Empty,
}

/// A whole `.scad` file.
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}
