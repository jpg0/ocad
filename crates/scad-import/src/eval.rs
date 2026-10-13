use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::ast::*;
use crate::diag::Diag;
use crate::libraries::{self, Library};
use crate::shape::{self, Shape};
use crate::value::{range_values, Closure, Env, Value};

pub(crate) const MAX_DEPTH: usize = 2_000;

const MAX_INCLUDE_DEPTH: usize = 64;

pub struct Imported {
    pub shape: Shape,
    pub warnings: Vec<String>,
}

pub(crate) struct UserModule {
    pub(crate) params: Vec<Param>,
    pub(crate) body: Vec<Stmt>,
    pub(crate) env: Env,
}

pub(crate) struct UserFunction {
    pub(crate) params: Vec<Param>,
    pub(crate) body: Expr,
    pub(crate) env: Env,
}

struct Frame {
    children: Vec<Stmt>,
    env: Env,
}

pub(crate) struct EArgs {
    pub(crate) positional: Vec<Value>,
    pub(crate) named: HashMap<String, Value>,
}

impl EArgs {
    pub(crate) fn named(&self, name: &str) -> Option<&Value> {
        self.named.get(name)
    }

    pub(crate) fn pos(&self, i: usize) -> Option<&Value> {
        self.positional.get(i)
    }

    pub(crate) fn get(&self, name: &str, i: usize) -> Option<&Value> {
        self.named(name).or_else(|| self.pos(i))
    }

    pub(crate) fn num(&self, name: &str, i: usize) -> Option<f64> {
        self.get(name, i).and_then(Value::as_num)
    }
}

pub struct Evaluator {
    pub(crate) modules: HashMap<String, Rc<UserModule>>,
    pub(crate) functions: HashMap<String, Rc<UserFunction>>,
    base_dir: PathBuf,
    include_stack: Vec<PathBuf>,
    libraries: BTreeSet<Library>,
    pub(crate) warnings: Vec<String>,
    frames: Vec<Frame>,
    root_override: Option<Shape>,
    depth: usize,
}

impl Evaluator {
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            modules: HashMap::new(),
            functions: HashMap::new(),
            base_dir: base_dir.into(),
            include_stack: Vec::new(),
            libraries: BTreeSet::new(),
            warnings: Vec::new(),
            frames: Vec::new(),
            root_override: None,
            depth: 0,
        }
    }

    pub fn run(mut self, program: &Program) -> Result<Imported, Diag> {
        let env = Env::root();
        for (name, value) in default_special_vars() {
            env.set(&name, value);
        }
        self.register_definitions(&program.stmts, &env);
        let shapes = self.eval_stmts(&program.stmts, &env)?;
        let shape = match self.root_override.take() {
            Some(root) => root,
            None => shape::union_all(shapes).ok_or_else(|| {
                Diag::eval(
                    Pos::default(),
                    "the model produced no geometry (no cube/sphere/cylinder/… was instantiated)",
                )
            })?,
        };
        Ok(Imported {
            shape,
            warnings: self.warnings,
        })
    }

    pub(crate) fn eval_stmts(&mut self, stmts: &[Stmt], env: &Env) -> Result<Vec<Shape>, Diag> {
        let mut out = Vec::new();
        for stmt in stmts {
            if let Some(s) = self.eval_stmt(stmt, env)? {
                out.push(s);
            }
        }
        Ok(out)
    }

    fn eval_stmt(&mut self, stmt: &Stmt, env: &Env) -> Result<Option<Shape>, Diag> {
        match &stmt.node {
            StmtKind::Empty => Ok(None),
            StmtKind::Assign { name, value } => {
                let v = self.eval_expr(value, env)?;
                env.set(name, v);
                Ok(None)
            }
            StmtKind::ModuleDef { name, params, body } => {
                self.modules.insert(
                    name.clone(),
                    Rc::new(UserModule {
                        params: params.clone(),
                        body: body.clone(),
                        env: env.clone(),
                    }),
                );
                Ok(None)
            }
            StmtKind::FunctionDef { name, params, body } => {
                self.functions.insert(
                    name.clone(),
                    Rc::new(UserFunction {
                        params: params.clone(),
                        body: body.clone(),
                        env: env.clone(),
                    }),
                );
                Ok(None)
            }
            StmtKind::Block(body) => {
                let scope = env.child();
                Ok(shape::union_all(self.eval_stmts(body, &scope)?))
            }
            StmtKind::If { cond, then, els } => {
                let branch = if self.eval_expr(cond, env)?.truthy() {
                    Some(then)
                } else {
                    els.as_ref()
                };
                match branch {
                    Some(body) => {
                        let scope = env.child();
                        Ok(shape::union_all(self.eval_stmts(body, &scope)?))
                    }
                    None => Ok(None),
                }
            }
            StmtKind::For {
                bindings,
                body,
                intersect,
            } => self.eval_for(bindings, body, *intersect, env).map(Some),
            StmtKind::Let { bindings, body } => {
                let scope = env.child();
                self.bind_let(bindings, &scope)?;
                Ok(shape::union_all(self.eval_stmts(body, &scope)?))
            }
            StmtKind::Include(path) => self.eval_include(path, stmt.pos, env, false),
            StmtKind::Use(path) => self.eval_include(path, stmt.pos, env, true),
            StmtKind::Call {
                modifier,
                name,
                args,
                children,
            } => {
                if modifier.drops() {
                    return Ok(None);
                }
                let shape = self.call_module(name, args, children, stmt.pos, env)?;
                if modifier.root {
                    if let Some(s) = &shape {
                        self.root_override = Some(s.clone());
                    }
                }
                Ok(shape)
            }
        }
    }

    fn eval_include(
        &mut self,
        path: &str,
        pos: Pos,
        env: &Env,
        definitions_only: bool,
    ) -> Result<Option<Shape>, Diag> {
        if let Some(library) = libraries::identify(path) {
            self.enable_library(library, env);
            return Ok(None);
        }

        let file = self.resolve_include(path, pos)?;
        let text = std::fs::read_to_string(&file)
            .map_err(|e| Diag::eval(pos, format!("cannot read {}: {e}", file.display())))?;
        let program = crate::parser::parse(&text)?;

        self.include_stack.push(file.clone());
        let old_dir = std::mem::replace(
            &mut self.base_dir,
            file.parent().map(Path::to_path_buf).unwrap_or_default(),
        );

        self.register_definitions(&program.stmts, env);
        let result = if definitions_only {
            Ok(None)
        } else {
            Ok(shape::union_all(self.eval_stmts(&program.stmts, env)?))
        };

        self.base_dir = old_dir;
        self.include_stack.pop();
        result
    }

    fn register_definitions(&mut self, stmts: &[Stmt], env: &Env) {
        for stmt in stmts {
            match &stmt.node {
                StmtKind::ModuleDef { name, params, body } => {
                    self.modules.insert(
                        name.clone(),
                        Rc::new(UserModule {
                            params: params.clone(),
                            body: body.clone(),
                            env: env.clone(),
                        }),
                    );
                }
                StmtKind::FunctionDef { name, params, body } => {
                    self.functions.insert(
                        name.clone(),
                        Rc::new(UserFunction {
                            params: params.clone(),
                            body: body.clone(),
                            env: env.clone(),
                        }),
                    );
                }
                _ => {}
            }
        }
    }

    fn enable_library(&mut self, library: Library, env: &Env) {
        if !self.libraries.insert(library) {
            return;
        }
        for (name, vector) in libraries::constants(library) {
            env.set(
                name,
                Value::List(Rc::new(vector.iter().map(|c| Value::Num(*c)).collect())),
            );
        }
    }

    fn eval_for(
        &mut self,
        bindings: &[Binding],
        body: &[Stmt],
        intersect: bool,
        env: &Env,
    ) -> Result<Shape, Diag> {
        let mut results: Vec<Shape> = Vec::new();
        self.for_product(bindings, 0, env, &mut |this, scope| {
            if let Some(s) = shape::union_all(this.eval_stmts(body, scope)?) {
                results.push(s);
            }
            Ok(())
        })?;
        if intersect {
            shape::intersection_all(results).ok_or_else(|| {
                Diag::eval(Pos::default(), "`intersection_for` produced no geometry")
            })
        } else {
            shape::union_all(results)
                .ok_or_else(|| Diag::eval(Pos::default(), "`for` produced no geometry"))
        }
    }

    fn for_product<F>(
        &mut self,
        bindings: &[Binding],
        index: usize,
        env: &Env,
        f: &mut F,
    ) -> Result<(), Diag>
    where
        F: FnMut(&mut Self, &Env) -> Result<(), Diag>,
    {
        if index == bindings.len() {
            return f(self, env);
        }
        let b = &bindings[index];
        let value = self.eval_expr(&b.value, env)?;
        let items = value.as_list().unwrap_or_else(|| vec![value.clone()]);
        for item in items {
            let scope = env.child();
            scope.set(&b.name, item);
            self.for_product(bindings, index + 1, &scope, f)?;
        }
        Ok(())
    }

    fn bind_let(&mut self, bindings: &[Binding], scope: &Env) -> Result<(), Diag> {
        for b in bindings {
            let v = self.eval_expr(&b.value, scope)?;
            scope.set(&b.name, v);
        }
        Ok(())
    }

    pub(crate) fn eval_expr(&mut self, expr: &Expr, env: &Env) -> Result<Value, Diag> {
        match &expr.node {
            ExprKind::Num(n) => Ok(Value::Num(*n)),
            ExprKind::Str(s) => Ok(Value::Str(Rc::from(s.as_str()))),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Undef => Ok(Value::Undef),
            ExprKind::Ident(name) => Ok(self.lookup(env, name, expr.pos)),
            ExprKind::List(elems) => Ok(Value::list(self.eval_list_elems(elems, env)?)),
            ExprKind::Range { start, step, end } => {
                let s = self.expect_num(start, env, "range start")?;
                let e = self.expect_num(end, env, "range end")?;
                let st = match step {
                    Some(step) => {
                        let v = self.expect_num(step, env, "range step")?;
                        if v == 0.0 {
                            return Err(Diag::eval(expr.pos, "a range step cannot be 0"));
                        }
                        v
                    }
                    None => 1.0,
                };
                Ok(Value::Range {
                    start: s,
                    step: st,
                    end: e,
                })
            }
            ExprKind::Unary { op, expr: inner } => {
                let v = self.eval_expr(inner, env)?;
                match op {
                    UnOp::Neg => Ok(Value::Num(-self.expect_num_value(v, expr.pos)?)),
                    UnOp::Not => Ok(Value::Bool(!v.truthy())),
                }
            }
            ExprKind::Binary { op, lhs, rhs } => self.eval_binary(*op, lhs, rhs, expr.pos, env),
            ExprKind::Ternary { cond, then, els } => {
                if self.eval_expr(cond, env)?.truthy() {
                    self.eval_expr(then, env)
                } else {
                    self.eval_expr(els, env)
                }
            }
            ExprKind::Index { base, index } => {
                let b = self.eval_expr(base, env)?;
                let i = self.eval_expr(index, env)?;
                self.index_value(&b, &i, expr.pos)
            }
            ExprKind::Member { base, field } => {
                let b = self.eval_expr(base, env)?;
                self.member_value(&b, field, expr.pos)
            }
            ExprKind::Call { name, args } => self.call_function(name, args, expr.pos, env),
            ExprKind::Let { bindings, body } => {
                let scope = env.child();
                self.bind_let(bindings, &scope)?;
                self.eval_expr(body, &scope)
            }
            ExprKind::Function { params, body } => Ok(Value::Function(Rc::new(Closure {
                params: params.clone(),
                body: (**body).clone(),
                env: env.clone(),
            }))),
        }
    }

    fn eval_list_elems(&mut self, elems: &[ListElem], env: &Env) -> Result<Vec<Value>, Diag> {
        let mut out = Vec::new();
        for e in elems {
            match e {
                ListElem::Expr(x) => out.push(self.eval_expr(x, env)?),
                ListElem::Each(x) => {
                    let v = self.eval_expr(x, env)?;
                    match v.as_list() {
                        Some(items) => out.extend(items),
                        None => out.push(v),
                    }
                }
                ListElem::For { bindings, body } => {
                    let mut produced = Vec::new();
                    self.for_product(bindings, 0, env, &mut |this, scope| {
                        produced.extend(this.eval_list_elems(body, scope)?);
                        Ok(())
                    })?;
                    out.extend(produced);
                }
                ListElem::If { cond, then, els } => {
                    let branch = if self.eval_expr(cond, env)?.truthy() {
                        then
                    } else {
                        els
                    };
                    out.extend(self.eval_list_elems(branch, env)?);
                }
                ListElem::Let { bindings, body } => {
                    let scope = env.child();
                    self.bind_let(bindings, &scope)?;
                    out.extend(self.eval_list_elems(body, &scope)?);
                }
            }
        }
        Ok(out)
    }

    fn eval_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        pos: Pos,
        env: &Env,
    ) -> Result<Value, Diag> {
        if op == BinOp::And {
            return Ok(Value::Bool(
                self.eval_expr(lhs, env)?.truthy() && self.eval_expr(rhs, env)?.truthy(),
            ));
        }
        if op == BinOp::Or {
            return Ok(Value::Bool(
                self.eval_expr(lhs, env)?.truthy() || self.eval_expr(rhs, env)?.truthy(),
            ));
        }
        let a = self.eval_expr(lhs, env)?;
        let b = self.eval_expr(rhs, env)?;
        match op {
            BinOp::Add => self.arith(&a, &b, pos, |x, y| x + y, "add"),
            BinOp::Sub => self.arith(&a, &b, pos, |x, y| x - y, "subtract"),
            BinOp::Mul => self.arith(&a, &b, pos, |x, y| x * y, "multiply"),
            BinOp::Div => {
                let (x, y) = self.two_nums(&a, &b, pos, "divide")?;
                Ok(Value::Num(x / y))
            }
            BinOp::Mod => {
                let (x, y) = self.two_nums(&a, &b, pos, "take the modulo of")?;
                Ok(Value::Num(x % y))
            }
            BinOp::Pow => {
                let (x, y) = self.two_nums(&a, &b, pos, "raise to a power")?;
                Ok(Value::Num(x.powf(y)))
            }
            BinOp::Eq => Ok(Value::Bool(value_eq(&a, &b))),
            BinOp::Ne => Ok(Value::Bool(!value_eq(&a, &b))),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let (x, y) = self.two_nums(&a, &b, pos, "compare")?;
                Ok(Value::Bool(match op {
                    BinOp::Lt => x < y,
                    BinOp::Le => x <= y,
                    BinOp::Gt => x > y,
                    _ => x >= y,
                }))
            }
            BinOp::And | BinOp::Or => unreachable!("handled above"),
        }
    }

    fn arith(
        &self,
        a: &Value,
        b: &Value,
        pos: Pos,
        f: fn(f64, f64) -> f64,
        verb: &str,
    ) -> Result<Value, Diag> {
        match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => Ok(Value::Num(f(x, y))),
            _ => {
                let (va, vb) = vectorise(a, b);
                match (va, vb) {
                    (Some(xs), Some(ys)) if xs.len() == ys.len() => Ok(Value::list(
                        xs.iter()
                            .zip(&ys)
                            .map(|(x, y)| Value::Num(f(*x, *y)))
                            .collect(),
                    )),
                    (Some(xs), None) => match b.as_num() {
                        Some(y) => Ok(Value::list(
                            xs.iter().map(|x| Value::Num(f(*x, y))).collect(),
                        )),
                        None => Err(arith_error(pos, a, b, verb)),
                    },
                    (None, Some(ys)) => match a.as_num() {
                        Some(x) => Ok(Value::list(
                            ys.iter().map(|y| Value::Num(f(x, *y))).collect(),
                        )),
                        None => Err(arith_error(pos, a, b, verb)),
                    },
                    _ => Err(arith_error(pos, a, b, verb)),
                }
            }
        }
    }

    fn two_nums(&self, a: &Value, b: &Value, pos: Pos, verb: &str) -> Result<(f64, f64), Diag> {
        match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => Ok((x, y)),
            _ => Err(Diag::eval(
                pos,
                format!("cannot {verb} {} and {}", a.type_name(), b.type_name()),
            )),
        }
    }

    fn expect_num(&mut self, e: &Expr, env: &Env, what: &str) -> Result<f64, Diag> {
        let v = self.eval_expr(e, env)?;
        v.as_num().ok_or_else(|| {
            Diag::eval(
                e.pos,
                format!("{what} must be a number, got {}", v.type_name()),
            )
        })
    }

    pub(crate) fn expect_num_value(&self, v: Value, pos: Pos) -> Result<f64, Diag> {
        v.as_num()
            .ok_or_else(|| Diag::eval(pos, format!("expected a number, got {}", v.type_name())))
    }

    fn lookup(&mut self, env: &Env, name: &str, pos: Pos) -> Value {
        if let Some(v) = env.get(name) {
            return v;
        }
        self.warn(format!(
            "{pos}: `{name}` is undefined; treating it as `undef`"
        ));
        Value::Undef
    }

    fn index_value(&self, base: &Value, index: &Value, pos: Pos) -> Result<Value, Diag> {
        if let Value::List(idx) = index {
            let mut out = Vec::new();
            for i in idx.iter() {
                out.push(self.index_one(base, i, pos)?);
            }
            return Ok(Value::list(out));
        }
        self.index_one(base, index, pos)
    }

    fn index_one(&self, base: &Value, index: &Value, pos: Pos) -> Result<Value, Diag> {
        match base {
            Value::List(items) => {
                let i = index
                    .as_num()
                    .ok_or_else(|| Diag::eval(pos, "a list index must be a number"))?;
                let len = items.len() as f64;
                let i = if i < 0.0 { i + len } else { i };
                items
                    .get(i as usize)
                    .cloned()
                    .ok_or_else(|| Diag::eval(pos, format!("list index {i} is out of range")))
            }
            Value::Str(s) => {
                let chars: Vec<char> = s.chars().collect();
                let i = index
                    .as_num()
                    .ok_or_else(|| Diag::eval(pos, "a string index must be a number"))?;
                let i = if i < 0.0 { i + chars.len() as f64 } else { i };
                chars
                    .get(i as usize)
                    .map(|c| Value::Str(Rc::from(c.to_string().as_str())))
                    .ok_or_else(|| Diag::eval(pos, "string index is out of range"))
            }
            Value::Range { start, step, end } => {
                self.index_one(&Value::list(range_values(*start, *step, *end)), index, pos)
            }
            other => Err(Diag::eval(
                pos,
                format!("cannot index a {}", other.type_name()),
            )),
        }
    }

    pub(crate) fn eval_args(&mut self, args: &[Arg], env: &Env) -> Result<EArgs, Diag> {
        let mut positional = Vec::new();
        let mut named = HashMap::new();
        for a in args {
            let v = self.eval_expr(&a.value, env)?;
            match &a.name {
                Some(name) => {
                    named.insert(name.clone(), v);
                }
                None => positional.push(v),
            }
        }
        Ok(EArgs { positional, named })
    }

    fn bind_params(
        &mut self,
        params: &[Param],
        eargs: EArgs,
        parent: &Env,
        pos: Pos,
    ) -> Result<Env, Diag> {
        let scope = parent.child();
        let mut next = 0usize;
        for p in params {
            if let Some(v) = eargs.named.get(&p.name) {
                scope.set(&p.name, v.clone());
                continue;
            }
            if let Some(v) = eargs.positional.get(next) {
                scope.set(&p.name, v.clone());
                next += 1;
                continue;
            }
            match &p.default {
                Some(d) => {
                    let v = self.eval_expr(d, &scope)?;
                    scope.set(&p.name, v);
                }
                None => scope.set(&p.name, Value::Undef),
            }
        }
        if next < eargs.positional.len() {
            self.warn(format!(
                "{pos}: {} extra positional argument(s) ignored",
                eargs.positional.len() - next
            ));
        }
        for name in eargs.named.keys() {
            if !params.iter().any(|p| &p.name == name) {
                self.warn(format!("{pos}: unknown named argument `{name}` ignored"));
            }
        }
        Ok(scope)
    }

    fn call_function(
        &mut self,
        name: &str,
        args: &[Arg],
        pos: Pos,
        env: &Env,
    ) -> Result<Value, Diag> {
        let eargs = self.eval_args(args, env)?;
        if let Some(f) = self.functions.get(name).cloned() {
            let scope = self.bind_params(&f.params, eargs, &f.env, pos)?;
            return self.eval_expr_guarded(&f.body, &scope, pos);
        }
        if let Some(Value::Function(closure)) = env.get(name) {
            let scope = self.bind_params(&closure.params, eargs, &closure.env, pos)?;
            return self.eval_expr_guarded(&closure.body, &scope, pos);
        }
        crate::builtins::call_function(self, name, &eargs, pos)
    }

    fn eval_expr_guarded(&mut self, e: &Expr, env: &Env, pos: Pos) -> Result<Value, Diag> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return Err(Diag::eval(
                pos,
                format!("recursion exceeded {MAX_DEPTH} levels (is this a runaway model?)"),
            ));
        }
        let r = self.eval_expr(e, env);
        self.depth -= 1;
        r
    }

    fn call_module(
        &mut self,
        name: &str,
        args: &[Arg],
        children: &[Stmt],
        pos: Pos,
        env: &Env,
    ) -> Result<Option<Shape>, Diag> {
        let eargs = self.eval_args(args, env)?;

        if let Some(m) = self.modules.get(name).cloned() {
            return self.call_user_module(&m, eargs, children, pos, env);
        }
        crate::builtins::call_module(self, name, &eargs, children, pos, env)
    }

    fn call_user_module(
        &mut self,
        m: &UserModule,
        eargs: EArgs,
        children: &[Stmt],
        pos: Pos,
        env: &Env,
    ) -> Result<Option<Shape>, Diag> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return Err(Diag::eval(
                pos,
                format!("recursion exceeded {MAX_DEPTH} levels (is this a runaway model?)"),
            ));
        }
        let scope = self.bind_params(&m.params, eargs, &m.env, pos)?;
        scope.set("$children", Value::Num(children.len() as f64));
        self.frames.push(Frame {
            children: children.to_vec(),
            env: env.clone(),
        });
        let result = self.eval_stmts(&m.body, &scope);
        self.frames.pop();
        self.depth -= 1;
        Ok(shape::union_all(result?))
    }

    pub(crate) fn call_children(&mut self, eargs: &EArgs, pos: Pos) -> Result<Option<Shape>, Diag> {
        let Some(frame) = self.frames.last() else {
            return Err(Diag::eval(pos, "`children()` used outside of a module"));
        };
        let all = frame.children.clone();
        let env = frame.env.clone();
        let selected: Vec<Stmt> = match eargs.get("index", 0) {
            None => all,
            Some(Value::List(items)) => items
                .iter()
                .filter_map(|v| v.as_num().map(|n| n as usize))
                .filter_map(|i| all.get(i).cloned())
                .collect(),
            Some(v) => match v.as_num() {
                Some(n) => all.get(n as usize).cloned().into_iter().collect(),
                None => all,
            },
        };
        Ok(shape::union_all(self.eval_stmts(&selected, &env)?))
    }

    pub(crate) fn child_shapes(
        &mut self,
        children: &[Stmt],
        env: &Env,
    ) -> Result<Vec<Shape>, Diag> {
        self.eval_stmts(children, env)
    }

    fn resolve_include(&mut self, path: &str, pos: Pos) -> Result<PathBuf, Diag> {
        let candidate = Path::new(path);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            let local = self.base_dir.join(candidate);
            if local.exists() {
                local
            } else {
                libraries::search_paths()
                    .into_iter()
                    .map(|dir| dir.join(candidate))
                    .find(|path| path.exists())
                    .unwrap_or(local)
            }
        };
        let canonical = resolved.canonicalize().map_err(|_| {
            Diag::eval(
                pos,
                format!("cannot open `{path}` (searched {})", resolved.display()),
            )
        })?;
        if self.include_stack.contains(&canonical) {
            return Err(Diag::eval(pos, format!("`{path}` includes itself (cycle)")));
        }
        if self.include_stack.len() >= MAX_INCLUDE_DEPTH {
            return Err(Diag::eval(pos, "include nesting is too deep"));
        }
        Ok(canonical)
    }

    pub(crate) fn warn(&mut self, message: String) {
        self.warnings.push(message);
    }

    fn member_value(&self, base: &Value, field: &str, pos: Pos) -> Result<Value, Diag> {
        let index = match field {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "`{other}` is not a vector component; a vector has `x`, `y`, and `z`, and a {} has no members",
                        base.type_name()
                    ),
                ))
            }
        };
        let Value::List(items) = base else {
            if base.is_undef() {
                return self.index_one(base, &Value::Num(index as f64), pos);
            }
            return Err(Diag::eval(
                pos,
                format!(
                    "cannot read `{field}` of a {}; a vector is needed",
                    base.type_name()
                ),
            ));
        };
        let value = items.get(index).cloned().ok_or_else(|| {
            Diag::eval(
                pos,
                format!(
                    "`{field}` needs a vector of at least {} element(s), but this one has {}",
                    index + 1,
                    items.len()
                ),
            )
        })?;
        if value.as_num().is_none() {
            return Err(Diag::eval(
                pos,
                format!(
                    "`{field}` is a {}, not a number; a vector component must be numeric",
                    value.type_name()
                ),
            ));
        }
        Ok(value)
    }
}

fn default_special_vars() -> Vec<(String, Value)> {
    vec![
        ("$fn".to_string(), Value::Num(0.0)),
        ("$fa".to_string(), Value::Num(12.0)),
        ("$fs".to_string(), Value::Num(2.0)),
        ("$t".to_string(), Value::Num(0.0)),
        ("$preview".to_string(), Value::Bool(false)),
        ("$children".to_string(), Value::Num(0.0)),
    ]
}

fn arith_error(pos: Pos, a: &Value, b: &Value, verb: &str) -> Diag {
    if a.is_undef() || b.is_undef() {
        Diag::eval(
            pos,
            format!(
                "cannot {verb} an undefined value (a variable may be misspelled or not defined)"
            ),
        )
    } else {
        Diag::eval(
            pos,
            format!("cannot {verb} {} and {}", a.type_name(), b.type_name()),
        )
    }
}

fn vectorise(a: &Value, b: &Value) -> (Option<Vec<f64>>, Option<Vec<f64>>) {
    (
        match a {
            Value::List(items) => items.iter().map(Value::as_num).collect(),
            _ => None,
        },
        match b {
            Value::List(items) => items.iter().map(Value::as_num).collect(),
            _ => None,
        },
    )
}

fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Undef, Value::Undef) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b))
        }
        (Value::Range { .. }, _) | (_, Value::Range { .. }) => match (a.as_list(), b.as_list()) {
            (Some(x), Some(y)) => {
                x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b))
            }
            _ => false,
        },
        _ => match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}
