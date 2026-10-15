#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

impl Pos {
    pub fn is_present(self) -> bool {
        self.line >= 1 && self.col >= 1
    }
}

impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}", self.line, self.col)
    }
}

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

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub default: Option<Expr>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifier {
    pub disable: bool,
    pub root: bool,
    pub highlight: bool,
    pub background: bool,
}

impl Modifier {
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

#[derive(Clone, Debug)]
pub enum ListElem {
    Expr(Expr),
    Each(Expr),
    For {
        bindings: Vec<Binding>,
        body: Vec<ListElem>,
    },
    If {
        cond: Expr,
        then: Vec<ListElem>,
        els: Vec<ListElem>,
    },
    Let {
        bindings: Vec<Binding>,
        body: Vec<ListElem>,
    },
}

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
    Ident(String),
    List(Vec<ListElem>),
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
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Member {
        base: Box<Expr>,
        field: String,
    },
    Call {
        name: String,
        args: Vec<Arg>,
    },
    Let {
        bindings: Vec<Binding>,
        body: Box<Expr>,
    },
    Function {
        params: Vec<Param>,
        body: Box<Expr>,
    },
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Assign {
        name: String,
        value: Expr,
    },
    ModuleDef {
        name: String,
        params: Vec<Param>,
        body: Vec<Stmt>,
    },
    FunctionDef {
        name: String,
        params: Vec<Param>,
        body: Expr,
    },
    Call {
        modifier: Modifier,
        name: String,
        args: Vec<Arg>,
        children: Vec<Stmt>,
    },
    Block(Vec<Stmt>),
    If {
        cond: Expr,
        then: Vec<Stmt>,
        els: Option<Vec<Stmt>>,
    },
    For {
        bindings: Vec<Binding>,
        body: Vec<Stmt>,
        intersect: bool,
    },
    Let {
        bindings: Vec<Binding>,
        body: Vec<Stmt>,
    },
    Include(String),
    Use(String),
    Empty,
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}
