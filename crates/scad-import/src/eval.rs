use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::ast::*;
use crate::diag::Diag;
use crate::diagnostics::Warning;
use crate::libraries::{self, Library};
use crate::shape::{self, Shape};
use crate::value::{range_values, Closure, Env, Value};

pub(crate) const MAX_DEPTH: usize = 2_000;

const MAX_INCLUDE_DEPTH: usize = 64;

pub struct Imported {
    pub shape: Shape,
    pub warnings: Vec<Warning>,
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

struct Definitions {
    modules: RefCell<HashMap<String, Rc<UserModule>>>,
    functions: RefCell<HashMap<String, Rc<UserFunction>>>,
}

impl Definitions {
    fn new() -> Rc<Definitions> {
        Rc::new(Definitions {
            modules: RefCell::new(HashMap::new()),
            functions: RefCell::new(HashMap::new()),
        })
    }
}

struct Frame {
    children: Vec<Stmt>,
    env: Env,
    parent: Option<Rc<Frame>>,
    definitions: Vec<Rc<Definitions>>,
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

enum RootResolution {
    Default,
    Override(Shape),
}

pub struct Evaluator {
    base_dir: PathBuf,
    include_stack: Vec<PathBuf>,
    libraries: BTreeSet<Library>,
    pub(crate) warnings: Vec<Warning>,
    frames: Vec<Rc<Frame>>,
    definitions: Vec<Rc<Definitions>>,
    root_resolution: RootResolution,
    depth: usize,
}

impl Evaluator {
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: base_dir.into(),
            include_stack: Vec::new(),
            libraries: BTreeSet::new(),
            warnings: Vec::new(),
            frames: Vec::new(),
            definitions: vec![Definitions::new()],
            root_resolution: RootResolution::Default,
            depth: 0,
        }
    }

    pub fn run(mut self, program: &Program) -> Result<Imported, Diag> {
        let env = Env::root();
        for (name, value) in default_special_vars() {
            env.set(&name, value);
        }
        let file = self.current_definitions();
        self.register_definitions(&program.stmts, &env, &file);
        let shapes = self.eval_stmts(&program.stmts, &env)?;
        let shape = match self.root_resolution {
            RootResolution::Override(root) => root,
            RootResolution::Default => shape::union_all(shapes).ok_or_else(|| {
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

    fn if_branch<'a>(
        &mut self,
        cond: &Expr,
        then: &'a [Stmt],
        els: Option<&'a Vec<Stmt>>,
        env: &Env,
    ) -> Result<Option<&'a [Stmt]>, Diag> {
        Ok(if self.eval_expr(cond, env)?.truthy() {
            Some(then)
        } else {
            els.map(Vec::as_slice)
        })
    }

    pub(crate) fn eval_slots(
        &mut self,
        stmts: &[Stmt],
        env: &Env,
    ) -> Result<Vec<Option<Shape>>, Diag> {
        let mut out = Vec::new();
        self.collect_slots(stmts, env, &mut out)?;
        Ok(out)
    }

    fn collect_slots(
        &mut self,
        stmts: &[Stmt],
        env: &Env,
        out: &mut Vec<Option<Shape>>,
    ) -> Result<(), Diag> {
        for stmt in stmts {
            match &stmt.node {
                StmtKind::Call { modifier, .. } if modifier.drops() => {}
                StmtKind::Call { .. } | StmtKind::For { .. } | StmtKind::Let { .. } => {
                    out.push(self.eval_stmt(stmt, env)?);
                }
                StmtKind::If { cond, then, els } => {
                    if let Some(body) = self.if_branch(cond, then, els.as_ref(), env)? {
                        let scope = env.child();
                        let shapes = self.eval_scoped(body, &scope)?;
                        out.push(shape::union_all(shapes));
                    }
                }
                StmtKind::Block(body) => {
                    let scope = env.child();
                    let definitions = Definitions::new();
                    self.register_definitions(body, &scope, &definitions);
                    self.definitions.push(definitions);
                    let result = self.collect_slots(body, &scope, out);
                    self.definitions.pop();
                    result?;
                }
                _ => {
                    if let Some(shape) = self.eval_stmt(stmt, env)? {
                        out.push(Some(shape));
                    }
                }
            }
        }
        Ok(())
    }

    fn eval_stmt(&mut self, stmt: &Stmt, env: &Env) -> Result<Option<Shape>, Diag> {
        match &stmt.node {
            StmtKind::Empty => Ok(None),
            StmtKind::Assign { name, value } => {
                let v = self.eval_expr(value, env)?;
                env.set(name, v);
                Ok(None)
            }
            StmtKind::ModuleDef { .. } | StmtKind::FunctionDef { .. } => {
                let definitions = self.current_definitions();
                self.register_definitions(std::slice::from_ref(stmt), env, &definitions);
                Ok(None)
            }
            StmtKind::Block(body) => {
                let scope = env.child();
                Ok(shape::union_all(self.eval_scoped(body, &scope)?))
            }
            StmtKind::If { cond, then, els } => {
                let branch = self.if_branch(cond, then, els.as_ref(), env)?;
                match branch {
                    Some(body) => {
                        let scope = env.child();
                        Ok(shape::union_all(self.eval_scoped(body, &scope)?))
                    }
                    None => Ok(None),
                }
            }
            StmtKind::For {
                bindings,
                body,
                intersect,
            } => self.eval_for(bindings, body, *intersect, env),
            StmtKind::Let { bindings, body } => {
                let scope = env.child();
                self.bind_let(bindings, &scope)?;
                Ok(shape::union_all(self.eval_scoped(body, &scope)?))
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
                        self.root_resolution = RootResolution::Override(s.clone());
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

        let definitions = self.current_definitions();
        self.register_definitions(&program.stmts, env, &definitions);
        let result = if definitions_only {
            Ok(None)
        } else {
            Ok(shape::union_all(self.eval_stmts(&program.stmts, env)?))
        };

        self.base_dir = old_dir;
        self.include_stack.pop();
        result
    }

    fn eval_scoped(&mut self, stmts: &[Stmt], env: &Env) -> Result<Vec<Shape>, Diag> {
        let definitions = Definitions::new();
        self.register_definitions(stmts, env, &definitions);
        self.definitions.push(definitions);
        let result = self.eval_stmts(stmts, env);
        self.definitions.pop();
        result
    }

    fn current_definitions(&self) -> Rc<Definitions> {
        Rc::clone(
            self.definitions
                .last()
                .expect("the evaluator always has a definition scope"),
        )
    }

    fn register_definitions(&mut self, stmts: &[Stmt], env: &Env, definitions: &Rc<Definitions>) {
        for stmt in stmts {
            match &stmt.node {
                StmtKind::ModuleDef { name, params, body } => {
                    definitions.modules.borrow_mut().insert(
                        name.clone(),
                        Rc::new(UserModule {
                            params: params.clone(),
                            body: body.clone(),
                            env: env.clone(),
                        }),
                    );
                }
                StmtKind::FunctionDef { name, params, body } => {
                    definitions.functions.borrow_mut().insert(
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

    fn find_module(&self, name: &str) -> Option<Rc<UserModule>> {
        self.definitions
            .iter()
            .rev()
            .find_map(|definitions| definitions.modules.borrow().get(name).cloned())
    }

    fn find_function(&self, name: &str) -> Option<Rc<UserFunction>> {
        self.definitions
            .iter()
            .rev()
            .find_map(|definitions| definitions.functions.borrow().get(name).cloned())
    }

    fn may_be_undefined(&self, name: &str) -> bool {
        self.libraries.is_empty()
            && !crate::bosl2::is_bosl2(name)
            && !matches!(
                name,
                "minkowski"
                    | "surface"
                    | "import"
                    | "import_stl"
                    | "import_dxf"
                    | "import_off"
                    | "import_obj"
            )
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
    ) -> Result<Option<Shape>, Diag> {
        let mut results: Vec<Option<Shape>> = Vec::new();
        self.for_product(bindings, 0, env, &mut |this, scope| {
            results.push(shape::union_all(this.eval_scoped(body, scope)?));
            Ok(())
        })?;
        if intersect {
            Ok(shape::intersection_slots(results))
        } else {
            Ok(shape::union_all(results.into_iter().flatten().collect()))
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
                    UnOp::Neg => self.negate(&v, expr.pos),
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
                Ok(self.index_value(&b, &i))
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
            BinOp::Add => self.arith(&a, &b, pos, "add", add_values),
            BinOp::Sub => self.arith(&a, &b, pos, "subtract", sub_values),
            BinOp::Mul => self.arith(&a, &b, pos, "multiply", mul_values),
            BinOp::Div => self.arith(&a, &b, pos, "divide", div_values),
            BinOp::Mod => self.arith(&a, &b, pos, "take the modulo of", mod_values),
            BinOp::Pow => self.arith(&a, &b, pos, "raise to a power", pow_values),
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
        verb: &str,
        f: fn(&Value, &Value) -> Value,
    ) -> Result<Value, Diag> {
        if a.is_undef() || b.is_undef() {
            return Err(Diag::eval(
                pos,
                format!(
                    "cannot {verb} an undefined value (a variable may be misspelled or not defined)"
                ),
            ));
        }
        Ok(f(a, b))
    }

    fn negate(&self, v: &Value, pos: Pos) -> Result<Value, Diag> {
        if v.is_undef() {
            return Err(Diag::eval(
                pos,
                "cannot negate an undefined value (a variable may be misspelled or not defined)",
            ));
        }
        Ok(negate_value(v))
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

    fn lookup(&mut self, env: &Env, name: &str, pos: Pos) -> Value {
        if let Some(v) = env.get(name) {
            return v;
        }
        self.warn(
            pos,
            format!("`{name}` is undefined; treating it as `undef`"),
        );
        Value::Undef
    }

    fn index_value(&self, base: &Value, index: &Value) -> Value {
        self.index_one(base, index)
    }

    fn index_one(&self, base: &Value, index: &Value) -> Value {
        let Some(number) = index.strict_num() else {
            return Value::Undef;
        };
        if !number.is_finite() {
            return Value::Undef;
        }
        let i = number.trunc();
        if i < 0.0 {
            return Value::Undef;
        }
        match base {
            Value::List(items) => items.get(i as usize).cloned().unwrap_or(Value::Undef),
            Value::Vnf(v) => self.index_one(&v.list, index),
            Value::Path(p) => self.index_one(&p.list, index),
            Value::Str(s) => s
                .chars()
                .nth(i as usize)
                .map(|c| Value::Str(Rc::from(c.to_string().as_str())))
                .unwrap_or(Value::Undef),
            Value::Range { start, step, end } => self.index_one(
                &Value::list(range_values(*start, *step, *end)),
                &Value::Num(i),
            ),
            _ => Value::Undef,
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
            self.warn(
                pos,
                format!(
                    "{} extra positional argument(s) ignored",
                    eargs.positional.len() - next
                ),
            );
        }
        for name in eargs.named.keys() {
            if !params.iter().any(|p| &p.name == name) {
                self.warn(pos, format!("unknown named argument `{name}` ignored"));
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
        if let Some(f) = self.find_function(name) {
            let scope = self.bind_params(&f.params, eargs, &f.env, pos)?;
            return self.eval_expr_guarded(&f.body, &scope, pos);
        }
        if let Some(Value::Function(closure)) = env.get(name) {
            let scope = self.bind_params(&closure.params, eargs, &closure.env, pos)?;
            return self.eval_expr_guarded(&closure.body, &scope, pos);
        }
        crate::builtins::call_function(self, name, &eargs, pos, env)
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

        if let Some(m) = self.find_module(name) {
            return self.call_user_module(&m, eargs, children, pos, env);
        }
        match crate::builtins::call_module(self, name, &eargs, children, pos, env) {
            Err(d)
                if d == crate::builtins::unsupported_module(name, pos)
                    && self.may_be_undefined(name) =>
            {
                Err(undefined_module(name, pos))
            }
            other => other,
        }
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
        let parent = self.frames.last().cloned();
        self.frames.push(Rc::new(Frame {
            children: children.to_vec(),
            env: env.clone(),
            parent,
            definitions: self.definitions.clone(),
        }));
        let result = self.eval_scoped(&m.body, &scope);
        self.frames.pop();
        self.depth -= 1;
        Ok(shape::union_all(result?))
    }

    pub(crate) fn call_children(&mut self, eargs: &EArgs, pos: Pos) -> Result<Option<Shape>, Diag> {
        let Some(frame) = self.frames.last().cloned() else {
            return Err(Diag::eval(pos, "`children()` used outside of a module"));
        };
        let all = &frame.children;
        let selected: Vec<Stmt> = match eargs.get("index", 0) {
            None => all.clone(),
            Some(Value::List(items)) => items
                .iter()
                .filter_map(|v| v.as_num().map(|n| n as usize))
                .filter_map(|i| all.get(i).cloned())
                .collect(),
            Some(v) => match v.as_num() {
                Some(n) if n >= 0.0 => all.get(n as usize).cloned().into_iter().collect(),
                _ => Vec::new(),
            },
        };
        let saved_frames = std::mem::replace(&mut self.frames, frame_chain(frame.parent.as_ref()));
        let saved_definitions = std::mem::replace(&mut self.definitions, frame.definitions.clone());
        let result = self.eval_stmts(&selected, &frame.env);
        self.frames = saved_frames;
        self.definitions = saved_definitions;
        Ok(shape::union_all(result?))
    }

    pub(crate) fn child_slots(
        &mut self,
        children: &[Stmt],
        env: &Env,
    ) -> Result<Vec<Option<Shape>>, Diag> {
        self.eval_slots(children, env)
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

    pub(crate) fn warn(&mut self, pos: Pos, message: impl Into<String>) {
        let warning = Warning::new(pos, message);
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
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
            return Err(Diag::eval(
                pos,
                format!(
                    "cannot read `{field}` of a {}; a vector is needed",
                    base.type_name()
                ),
            ));
        };
        let Some(value) = items.get(index).cloned() else {
            return Ok(Value::Undef);
        };
        if value.is_undef() {
            return Ok(Value::Undef);
        }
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

fn frame_chain(top: Option<&Rc<Frame>>) -> Vec<Rc<Frame>> {
    let mut chain = Vec::new();
    let mut current = top.cloned();
    while let Some(frame) = current {
        current = frame.parent.clone();
        chain.push(frame);
    }
    chain.reverse();
    chain
}

fn undefined_module(name: &str, pos: Pos) -> Diag {
    Diag::eval(
        pos,
        format!(
            "`{name}()` is not defined; no module of that name is in scope here (OpenSCAD ignores \
             an unknown module and renders nothing in its place)"
        ),
    )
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

fn add_values(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => Value::Num(x + y),
        (Value::List(xs), Value::List(ys)) => Value::list(
            xs.iter()
                .zip(ys.iter())
                .map(|(x, y)| add_values(x, y))
                .collect(),
        ),
        _ => Value::Undef,
    }
}

fn sub_values(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => Value::Num(x - y),
        (Value::List(xs), Value::List(ys)) => Value::list(
            xs.iter()
                .zip(ys.iter())
                .map(|(x, y)| sub_values(x, y))
                .collect(),
        ),
        _ => Value::Undef,
    }
}

fn mul_values(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => Value::Num(x * y),
        (Value::List(_), Value::Num(y)) => multiply_by_number(a, *y),
        (Value::Num(x), Value::List(_)) => multiply_by_number(b, *x),
        (Value::List(xs), Value::List(ys)) => vector_product(xs, ys),
        _ => Value::Undef,
    }
}

fn div_values(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => Value::Num(x / y),
        (Value::List(_), Value::Num(y)) => divide_by_number(a, *y),
        (Value::Num(x), Value::List(_)) => number_divided_by(*x, b),
        _ => Value::Undef,
    }
}

fn mod_values(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => Value::Num(x % y),
        _ => Value::Undef,
    }
}

fn pow_values(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => Value::Num(x.powf(*y)),
        _ => Value::Undef,
    }
}

fn negate_value(v: &Value) -> Value {
    match v {
        Value::Num(n) => Value::Num(-n),
        Value::List(items) => Value::list(items.iter().map(negate_value).collect()),
        _ => Value::Undef,
    }
}

fn multiply_by_number(v: &Value, k: f64) -> Value {
    match v {
        Value::Num(n) => Value::Num(n * k),
        Value::List(items) => Value::list(items.iter().map(|i| multiply_by_number(i, k)).collect()),
        _ => Value::Undef,
    }
}

fn divide_by_number(v: &Value, k: f64) -> Value {
    match v {
        Value::Num(n) => Value::Num(n / k),
        Value::List(items) => Value::list(items.iter().map(|i| divide_by_number(i, k)).collect()),
        _ => Value::Undef,
    }
}

fn number_divided_by(n: f64, v: &Value) -> Value {
    match v {
        Value::Num(d) => Value::Num(n / d),
        Value::List(items) => Value::list(items.iter().map(|i| number_divided_by(n, i)).collect()),
        _ => Value::Undef,
    }
}

enum ElementKind {
    Number,
    Vector,
    Other,
}

fn element_kind(v: &Value) -> ElementKind {
    match v {
        Value::Num(_) => ElementKind::Number,
        Value::List(_) => ElementKind::Vector,
        _ => ElementKind::Other,
    }
}

fn row_of(v: &Value) -> Option<&[Value]> {
    match v {
        Value::List(items) => Some(items.as_slice()),
        _ => None,
    }
}

fn vector_product(xs: &[Value], ys: &[Value]) -> Value {
    if xs.is_empty() || ys.is_empty() {
        return Value::Undef;
    }
    match (element_kind(&xs[0]), element_kind(&ys[0])) {
        (ElementKind::Number, ElementKind::Number) => {
            if xs.len() == ys.len() {
                dot_product(xs, ys)
            } else {
                Value::Undef
            }
        }
        (ElementKind::Number, ElementKind::Vector) => {
            if xs.len() == ys.len() {
                vector_times_matrix(xs, ys)
            } else {
                Value::Undef
            }
        }
        (ElementKind::Vector, ElementKind::Number) => match row_of(&xs[0]) {
            Some(row) if row.len() == ys.len() => matrix_times_vector(xs, ys),
            _ => Value::Undef,
        },
        (ElementKind::Vector, ElementKind::Vector) => match row_of(&xs[0]) {
            Some(row) if row.len() == ys.len() => matrix_times_matrix(xs, ys),
            _ => Value::Undef,
        },
        _ => Value::Undef,
    }
}

fn dot_product(xs: &[Value], ys: &[Value]) -> Value {
    let mut total = 0.0;
    for (x, y) in xs.iter().zip(ys.iter()) {
        match (x.strict_num(), y.strict_num()) {
            (Some(a), Some(b)) => total += a * b,
            _ => return Value::Undef,
        }
    }
    Value::Num(total)
}

fn matrix_times_vector(matrix: &[Value], vector: &[Value]) -> Value {
    let mut out = Vec::with_capacity(matrix.len());
    for row in matrix {
        let Some(cells) = row_of(row) else {
            return Value::Undef;
        };
        if cells.len() != vector.len() {
            return Value::Undef;
        }
        let mut total = 0.0;
        for (cell, v) in cells.iter().zip(vector.iter()) {
            match (cell.strict_num(), v.strict_num()) {
                (Some(c), Some(n)) => total += c * n,
                _ => return Value::Undef,
            }
        }
        out.push(Value::Num(total));
    }
    Value::list(out)
}

fn vector_times_matrix(vector: &[Value], matrix: &[Value]) -> Value {
    let Some(first) = matrix.first().and_then(row_of) else {
        return Value::Undef;
    };
    let width = first.len();
    let mut out = Vec::with_capacity(width);
    for i in 0..width {
        let mut total = 0.0;
        for (v, row) in vector.iter().zip(matrix.iter()) {
            let Some(cells) = row_of(row) else {
                return Value::Undef;
            };
            if cells.len() != width {
                return Value::Undef;
            }
            match (v.strict_num(), cells[i].strict_num()) {
                (Some(n), Some(c)) => total += n * c,
                _ => return Value::Undef,
            }
        }
        out.push(Value::Num(total));
    }
    Value::list(out)
}

fn matrix_times_matrix(matrix: &[Value], right: &[Value]) -> Value {
    let mut out = Vec::with_capacity(matrix.len());
    for row in matrix {
        let Some(cells) = row_of(row) else {
            return Value::Undef;
        };
        if cells.len() != right.len() {
            return Value::Undef;
        }
        let product = vector_times_matrix(cells, right);
        if product.is_undef() {
            return Value::Undef;
        }
        out.push(product);
    }
    Value::list(out)
}

fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Undef, Value::Undef) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b))
        }
        (Value::Range { .. } | Value::Vnf(_) | Value::Path(_), _)
        | (_, Value::Range { .. } | Value::Vnf(_) | Value::Path(_)) => {
            match (a.as_list(), b.as_list()) {
                (Some(x), Some(y)) => {
                    x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b))
                }
                _ => false,
            }
        }
        _ => match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}
