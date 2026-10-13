use crate::ast::*;
use crate::diag::Diag;
use crate::lexer::{Lexer, Tok};

pub fn parse(src: &str) -> Result<Program, Diag> {
    let toks = tokenize(src)?;
    let mut p = Parser { toks, i: 0 };
    let stmts = p.parse_stmts_until_eof()?;
    Ok(Program { stmts })
}

fn tokenize(src: &str) -> Result<Vec<(Tok, Pos)>, Diag> {
    let mut lx = Lexer::new(src);
    let mut out = Vec::new();
    while let Some(t) = lx.next_token()? {
        out.push(t);
    }
    Ok(out)
}

struct Parser {
    toks: Vec<(Tok, Pos)>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|(t, _)| t)
    }

    fn peek2(&self) -> Option<&Tok> {
        self.toks.get(self.i + 1).map(|(t, _)| t)
    }

    fn pos(&self) -> Pos {
        self.toks
            .get(self.i)
            .map(|(_, p)| *p)
            .or_else(|| self.toks.last().map(|(_, p)| *p))
            .unwrap_or_default()
    }

    fn advance(&mut self) -> Option<(Tok, Pos)> {
        let t = self.toks.get(self.i).cloned();
        if t.is_some() {
            self.i += 1;
        }
        t
    }

    fn eat(&mut self, want: &Tok) -> bool {
        if self.peek() == Some(want) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, want: Tok, ctx: &str) -> Result<(), Diag> {
        if self.peek() == Some(&want) {
            self.advance();
            Ok(())
        } else {
            Err(self.expected(&want.describe(), ctx))
        }
    }

    fn expected(&self, want: &str, ctx: &str) -> Diag {
        let found = match self.peek() {
            Some(t) => t.describe(),
            None => "end of file".to_string(),
        };
        Diag::parse(self.pos(), format!("{ctx}: expected {want}, found {found}"))
    }

    fn is_name(&self) -> Option<String> {
        match self.peek() {
            Some(Tok::Ident(name)) => Some(name.clone()),
            _ => None,
        }
    }

    fn parse_stmts_until_eof(&mut self) -> Result<Vec<Stmt>, Diag> {
        let mut out = Vec::new();
        while self.peek().is_some() {
            out.push(self.parse_stmt()?);
        }
        Ok(out)
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, Diag> {
        self.expect(Tok::LBrace, "block")?;
        let mut out = Vec::new();
        while self.peek() != Some(&Tok::RBrace) {
            if self.peek().is_none() {
                return Err(self.expected("`}`", "block"));
            }
            out.push(self.parse_stmt()?);
        }
        self.advance();
        Ok(out)
    }

    fn parse_body(&mut self) -> Result<Vec<Stmt>, Diag> {
        if self.peek() == Some(&Tok::LBrace) {
            self.parse_block()
        } else {
            Ok(vec![self.parse_stmt()?])
        }
    }

    fn parse_modifiers(&mut self) -> Modifier {
        let mut m = Modifier::default();
        loop {
            match self.peek() {
                Some(Tok::Star) => m.disable = true,
                Some(Tok::Bang) => m.root = true,
                Some(Tok::Hash) => m.highlight = true,
                Some(Tok::Percent) => m.background = true,
                _ => break,
            }
            self.advance();
        }
        m
    }

    fn parse_stmt(&mut self) -> Result<Stmt, Diag> {
        let pos = self.pos();

        match self.peek() {
            Some(Tok::Include(path)) => {
                let path = path.clone();
                self.advance();
                return Ok(Spanned::new(pos, StmtKind::Include(path)));
            }
            Some(Tok::Use(path)) => {
                let path = path.clone();
                self.advance();
                return Ok(Spanned::new(pos, StmtKind::Use(path)));
            }
            _ => {}
        }

        let modifier = self.parse_modifiers();

        match self.peek().cloned() {
            Some(Tok::Semi) => {
                self.advance();
                Ok(Spanned::new(pos, StmtKind::Empty))
            }
            Some(Tok::LBrace) => {
                let body = self.parse_block()?;
                Ok(Spanned::new(pos, StmtKind::Block(body)))
            }
            Some(Tok::Ident(name)) => {
                self.advance();
                self.parse_named_stmt(pos, modifier, name)
            }
            other => {
                let found = other
                    .as_ref()
                    .map(Tok::describe)
                    .unwrap_or_else(|| "end of file".to_string());
                Err(Diag::parse(
                    pos,
                    format!("expected a statement, found {found}"),
                ))
            }
        }
    }

    fn parse_named_stmt(
        &mut self,
        pos: Pos,
        modifier: Modifier,
        name: String,
    ) -> Result<Stmt, Diag> {
        match name.as_str() {
            "module" => {
                let (name, params) = self.parse_def_head("module")?;
                let body = self.parse_body()?;
                Ok(Spanned::new(
                    pos,
                    StmtKind::ModuleDef { name, params, body },
                ))
            }
            "function" => {
                let (name, params) = self.parse_def_head("function")?;
                self.expect(Tok::Assign, "function definition")?;
                let body = self.parse_expr()?;
                self.eat(&Tok::Semi);
                Ok(Spanned::new(
                    pos,
                    StmtKind::FunctionDef { name, params, body },
                ))
            }
            "if" => {
                self.expect(Tok::LParen, "if")?;
                let cond = self.parse_expr()?;
                self.expect(Tok::RParen, "if")?;
                let then = self.parse_body()?;
                let els = if self.is_name().as_deref() == Some("else") {
                    self.advance();
                    Some(self.parse_body()?)
                } else {
                    None
                };
                Ok(Spanned::new(pos, StmtKind::If { cond, then, els }))
            }
            "for" | "intersection_for" => {
                let intersect = name == "intersection_for";
                self.expect(Tok::LParen, "for")?;
                let bindings = self.parse_bindings()?;
                self.expect(Tok::RParen, "for")?;
                let body = self.parse_body()?;
                Ok(Spanned::new(
                    pos,
                    StmtKind::For {
                        bindings,
                        body,
                        intersect,
                    },
                ))
            }
            "let" if self.peek() == Some(&Tok::LParen) => {
                self.advance();
                let bindings = self.parse_bindings()?;
                self.expect(Tok::RParen, "let")?;
                let body = self.parse_body()?;
                Ok(Spanned::new(pos, StmtKind::Let { bindings, body }))
            }
            _ => {
                if self.peek() == Some(&Tok::Assign) {
                    if modifier != Modifier::default() {
                        return Err(Diag::parse(
                            pos,
                            "a modifier (`*`, `!`, `#`, `%`) cannot prefix an assignment",
                        ));
                    }
                    self.advance();
                    let value = self.parse_expr()?;
                    self.eat(&Tok::Semi);
                    Ok(Spanned::new(pos, StmtKind::Assign { name, value }))
                } else if self.peek() == Some(&Tok::LParen) {
                    self.advance();
                    let args = self.parse_args()?;
                    let children = self.parse_children()?;
                    Ok(Spanned::new(
                        pos,
                        StmtKind::Call {
                            modifier,
                            name,
                            args,
                            children,
                        },
                    ))
                } else {
                    Err(self.expected("`=` or `(`", &format!("after `{name}`")))
                }
            }
        }
    }

    fn parse_def_head(&mut self, what: &str) -> Result<(String, Vec<Param>), Diag> {
        let name = match self.peek().cloned() {
            Some(Tok::Ident(n)) => {
                self.advance();
                n
            }
            _ => return Err(self.expected("a name", what)),
        };
        self.expect(Tok::LParen, what)?;
        let params = self.parse_params()?;
        self.expect(Tok::RParen, what)?;
        Ok((name, params))
    }

    fn parse_children(&mut self) -> Result<Vec<Stmt>, Diag> {
        match self.peek() {
            Some(Tok::Semi) => {
                self.advance();
                Ok(Vec::new())
            }
            None | Some(Tok::RBrace) => Ok(Vec::new()),
            _ => self.parse_body(),
        }
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, Diag> {
        let mut out = Vec::new();
        if self.peek() == Some(&Tok::RParen) {
            return Ok(out);
        }
        loop {
            let name = match self.peek().cloned() {
                Some(Tok::Ident(n)) => {
                    self.advance();
                    n
                }
                _ => return Err(self.expected("a parameter name", "parameter list")),
            };
            let default = if self.eat(&Tok::Assign) {
                Some(self.parse_expr()?)
            } else {
                None
            };
            out.push(Param { name, default });
            if !self.eat(&Tok::Comma) {
                break;
            }
            if self.peek() == Some(&Tok::RParen) {
                break;
            }
        }
        Ok(out)
    }

    fn parse_bindings(&mut self) -> Result<Vec<Binding>, Diag> {
        let mut out = Vec::new();
        if self.peek() == Some(&Tok::RParen) {
            return Ok(out);
        }
        loop {
            let name = match self.peek().cloned() {
                Some(Tok::Ident(n)) => {
                    self.advance();
                    n
                }
                _ => return Err(self.expected("a variable name", "binding list")),
            };
            self.expect(Tok::Assign, "binding")?;
            let value = self.parse_expr()?;
            out.push(Binding { name, value });
            if !self.eat(&Tok::Comma) {
                break;
            }
            if self.peek() == Some(&Tok::RParen) {
                break;
            }
        }
        Ok(out)
    }

    fn parse_args(&mut self) -> Result<Vec<Arg>, Diag> {
        let mut out = Vec::new();
        if self.peek() == Some(&Tok::RParen) {
            self.advance();
            return Ok(out);
        }
        loop {
            let name = if matches!(self.peek(), Some(Tok::Ident(_)))
                && self.peek2() == Some(&Tok::Assign)
            {
                let n = self.is_name().unwrap();
                self.advance();
                self.advance();
                Some(n)
            } else {
                None
            };
            let value = self.parse_expr()?;
            out.push(Arg { name, value });
            if !self.eat(&Tok::Comma) {
                break;
            }
            if self.peek() == Some(&Tok::RParen) {
                break;
            }
        }
        self.expect(Tok::RParen, "argument list")?;
        Ok(out)
    }

    fn parse_expr(&mut self) -> Result<Expr, Diag> {
        self.parse_ternary()
    }

    fn parse_ternary(&mut self) -> Result<Expr, Diag> {
        let cond = self.parse_or()?;
        if self.eat(&Tok::Question) {
            let pos = cond.pos;
            let then = self.parse_expr()?;
            self.expect(Tok::Colon, "ternary")?;
            let els = self.parse_ternary()?;
            Ok(Spanned::new(
                pos,
                ExprKind::Ternary {
                    cond: Box::new(cond),
                    then: Box::new(then),
                    els: Box::new(els),
                },
            ))
        } else {
            Ok(cond)
        }
    }

    fn parse_binary(
        &mut self,
        next: fn(&mut Self) -> Result<Expr, Diag>,
        ops: &[(Tok, BinOp)],
    ) -> Result<Expr, Diag> {
        let mut lhs = next(self)?;
        while let Some(op) = self
            .peek()
            .and_then(|t| ops.iter().find(|(tok, _)| tok == t).map(|(_, op)| *op))
        {
            self.advance();
            let rhs = next(self)?;
            let pos = lhs.pos;
            lhs = Spanned::new(
                pos,
                ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
            );
        }
        Ok(lhs)
    }

    fn parse_or(&mut self) -> Result<Expr, Diag> {
        self.parse_binary(Self::parse_and, &[(Tok::OrOr, BinOp::Or)])
    }

    fn parse_and(&mut self) -> Result<Expr, Diag> {
        self.parse_binary(Self::parse_equality, &[(Tok::AndAnd, BinOp::And)])
    }

    fn parse_equality(&mut self) -> Result<Expr, Diag> {
        self.parse_binary(
            Self::parse_comparison,
            &[(Tok::EqEq, BinOp::Eq), (Tok::BangEq, BinOp::Ne)],
        )
    }

    fn parse_comparison(&mut self) -> Result<Expr, Diag> {
        self.parse_binary(
            Self::parse_additive,
            &[
                (Tok::Lt, BinOp::Lt),
                (Tok::Le, BinOp::Le),
                (Tok::Gt, BinOp::Gt),
                (Tok::Ge, BinOp::Ge),
            ],
        )
    }

    fn parse_additive(&mut self) -> Result<Expr, Diag> {
        self.parse_binary(
            Self::parse_multiplicative,
            &[(Tok::Plus, BinOp::Add), (Tok::Minus, BinOp::Sub)],
        )
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, Diag> {
        self.parse_binary(
            Self::parse_unary,
            &[
                (Tok::Star, BinOp::Mul),
                (Tok::Slash, BinOp::Div),
                (Tok::Percent, BinOp::Mod),
            ],
        )
    }

    fn parse_unary(&mut self) -> Result<Expr, Diag> {
        let pos = self.pos();
        let op = match self.peek() {
            Some(Tok::Minus) => Some(UnOp::Neg),
            Some(Tok::Bang) => Some(UnOp::Not),
            _ => None,
        };
        if let Some(op) = op {
            self.advance();
            let expr = self.parse_unary()?;
            Ok(Spanned::new(
                pos,
                ExprKind::Unary {
                    op,
                    expr: Box::new(expr),
                },
            ))
        } else if self.eat(&Tok::Plus) {
            self.parse_unary()
        } else {
            self.parse_power()
        }
    }

    fn parse_power(&mut self) -> Result<Expr, Diag> {
        let base = self.parse_postfix()?;
        if self.eat(&Tok::Caret) {
            let pos = base.pos;
            let exp = self.parse_unary()?;
            Ok(Spanned::new(
                pos,
                ExprKind::Binary {
                    op: BinOp::Pow,
                    lhs: Box::new(base),
                    rhs: Box::new(exp),
                },
            ))
        } else {
            Ok(base)
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, Diag> {
        let mut base = self.parse_primary()?;
        loop {
            if self.eat(&Tok::LBracket) {
                let pos = base.pos;
                let index = self.parse_expr()?;
                self.expect(Tok::RBracket, "index")?;
                base = Spanned::new(
                    pos,
                    ExprKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                );
            } else if self.eat(&Tok::Dot) {
                let pos = base.pos;
                let field = match self.peek().cloned() {
                    Some(Tok::Ident(name)) if !is_keyword(&name) => {
                        self.advance();
                        name
                    }
                    _ => return Err(self.expected("a field name", "member access")),
                };
                base = Spanned::new(
                    pos,
                    ExprKind::Member {
                        base: Box::new(base),
                        field,
                    },
                );
            } else {
                break;
            }
        }
        Ok(base)
    }

    fn parse_primary(&mut self) -> Result<Expr, Diag> {
        let pos = self.pos();
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.advance();
                Ok(Spanned::new(pos, ExprKind::Num(n)))
            }
            Some(Tok::Str(s)) => {
                self.advance();
                Ok(Spanned::new(pos, ExprKind::Str(s)))
            }
            Some(Tok::LParen) => {
                self.advance();
                let e = self.parse_expr()?;
                self.expect(Tok::RParen, "parenthesized expression")?;
                Ok(e)
            }
            Some(Tok::LBracket) => self.parse_bracket(pos),
            Some(Tok::Ident(name)) => {
                self.advance();
                self.parse_named_expr(pos, name)
            }
            other => {
                let found = other
                    .as_ref()
                    .map(Tok::describe)
                    .unwrap_or_else(|| "end of file".to_string());
                Err(Diag::parse(
                    pos,
                    format!("expected an expression, found {found}"),
                ))
            }
        }
    }

    fn parse_named_expr(&mut self, pos: Pos, name: String) -> Result<Expr, Diag> {
        match name.as_str() {
            "true" => Ok(Spanned::new(pos, ExprKind::Bool(true))),
            "false" => Ok(Spanned::new(pos, ExprKind::Bool(false))),
            "undef" => Ok(Spanned::new(pos, ExprKind::Undef)),
            "function" if self.peek() == Some(&Tok::LParen) => {
                self.advance();
                let params = self.parse_params()?;
                self.expect(Tok::RParen, "function literal")?;
                let body = self.parse_expr()?;
                Ok(Spanned::new(
                    pos,
                    ExprKind::Function {
                        params,
                        body: Box::new(body),
                    },
                ))
            }
            "let" if self.peek() == Some(&Tok::LParen) => {
                self.advance();
                let bindings = self.parse_bindings()?;
                self.expect(Tok::RParen, "let")?;
                let body = self.parse_expr()?;
                Ok(Spanned::new(
                    pos,
                    ExprKind::Let {
                        bindings,
                        body: Box::new(body),
                    },
                ))
            }
            _ if self.peek() == Some(&Tok::LParen) => {
                self.advance();
                let args = self.parse_args()?;
                Ok(Spanned::new(pos, ExprKind::Call { name, args }))
            }
            _ => Ok(Spanned::new(pos, ExprKind::Ident(name))),
        }
    }

    fn parse_bracket(&mut self, pos: Pos) -> Result<Expr, Diag> {
        self.expect(Tok::LBracket, "list")?;
        if self.peek() == Some(&Tok::RBracket) {
            self.advance();
            return Ok(Spanned::new(pos, ExprKind::List(Vec::new())));
        }
        if self.starts_comprehension() {
            let elems = self.parse_list_elems()?;
            self.expect(Tok::RBracket, "list")?;
            return Ok(Spanned::new(pos, ExprKind::List(elems)));
        }
        let first = self.parse_expr()?;
        if self.eat(&Tok::Colon) {
            let second = self.parse_expr()?;
            if self.eat(&Tok::Colon) {
                let third = self.parse_expr()?;
                self.expect(Tok::RBracket, "range")?;
                return Ok(Spanned::new(
                    pos,
                    ExprKind::Range {
                        start: Box::new(first),
                        step: Some(Box::new(second)),
                        end: Box::new(third),
                    },
                ));
            }
            self.expect(Tok::RBracket, "range")?;
            return Ok(Spanned::new(
                pos,
                ExprKind::Range {
                    start: Box::new(first),
                    step: None,
                    end: Box::new(second),
                },
            ));
        }
        let mut elems = vec![ListElem::Expr(first)];
        while self.eat(&Tok::Comma) {
            if self.peek() == Some(&Tok::RBracket) {
                break;
            }
            elems.push(self.parse_list_elem()?);
        }
        self.expect(Tok::RBracket, "list")?;
        Ok(Spanned::new(pos, ExprKind::List(elems)))
    }

    fn starts_comprehension(&self) -> bool {
        match self.is_name().as_deref() {
            Some("each") => true,
            Some("for") | Some("if") | Some("let") => self.peek2() == Some(&Tok::LParen),
            _ => false,
        }
    }

    fn parse_list_elems(&mut self) -> Result<Vec<ListElem>, Diag> {
        let mut out = Vec::new();
        if self.peek() == Some(&Tok::RBracket) {
            return Ok(out);
        }
        loop {
            out.push(self.parse_list_elem()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
            if self.peek() == Some(&Tok::RBracket) {
                break;
            }
        }
        Ok(out)
    }

    fn parse_list_elem(&mut self) -> Result<ListElem, Diag> {
        if self.is_name().as_deref() == Some("each") {
            self.advance();
            return Ok(ListElem::Each(self.parse_expr()?));
        }
        if self.is_name().as_deref() == Some("for") && self.peek2() == Some(&Tok::LParen) {
            self.advance();
            self.advance();
            let bindings = self.parse_bindings()?;
            self.expect(Tok::RParen, "list comprehension for")?;
            let body = vec![self.parse_list_elem()?];
            return Ok(ListElem::For { bindings, body });
        }
        if self.is_name().as_deref() == Some("if") && self.peek2() == Some(&Tok::LParen) {
            self.advance();
            self.advance();
            let cond = self.parse_expr()?;
            self.expect(Tok::RParen, "list comprehension if")?;
            let then = vec![self.parse_list_elem()?];
            let els = if self.is_name().as_deref() == Some("else") {
                self.advance();
                vec![self.parse_list_elem()?]
            } else {
                Vec::new()
            };
            return Ok(ListElem::If { cond, then, els });
        }
        if self.is_name().as_deref() == Some("let") && self.peek2() == Some(&Tok::LParen) {
            self.advance();
            self.advance();
            let bindings = self.parse_bindings()?;
            self.expect(Tok::RParen, "list comprehension let")?;
            let body = vec![self.parse_list_elem()?];
            return Ok(ListElem::Let { bindings, body });
        }
        Ok(ListElem::Expr(self.parse_expr()?))
    }
}

fn is_keyword(name: &str) -> bool {
    matches!(
        name,
        "module"
            | "function"
            | "if"
            | "else"
            | "for"
            | "intersection_for"
            | "let"
            | "each"
            | "true"
            | "false"
            | "undef"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parses(src: &str) {
        parse(src).unwrap_or_else(|e| panic!("failed to parse {src:?}: {e}"));
    }

    fn rejects(src: &str) {
        assert!(parse(src).is_err(), "expected {src:?} to fail");
    }

    fn expr(src: &str) -> Expr {
        let toks = tokenize(src).unwrap_or_else(|e| panic!("failed to tokenize {src:?}: {e}"));
        let mut p = Parser { toks, i: 0 };
        p.parse_expr()
            .unwrap_or_else(|e| panic!("failed to parse {src:?}: {e}"))
    }

    fn assign_value(src: &str) -> Expr {
        let stmts = parse(src)
            .unwrap_or_else(|e| panic!("failed to parse {src:?}: {e}"))
            .stmts;
        match stmts.into_iter().next().map(|s| s.node) {
            Some(StmtKind::Assign { value, .. }) => value,
            other => panic!("expected an assignment, got {other:?}"),
        }
    }

    #[test]
    fn parses_core_statements() {
        parses("cube([1,2,3]);");
        parses("cube([1,2,3], center=true);");
        parses("x = 1 + 2 * 3;\ncube(x);");
        parses("translate([1,2,3]) cube(4);");
        parses("translate([1,2,3]) { cube(4); sphere(2); }");
        parses("module foo(a, b=2) { cube(a); cylinder(b); }");
        parses("function f(x) = x * 2;");
        parses("for (i = [0:10]) translate([i,0,0]) cube(1);");
        parses("if (x > 1) cube(1); else sphere(1);");
        parses("intersection_for (i=[0:1]) rotate([0,0,i*90]) cube(1);");
        parses("include <lib/std.scad>");
        parses("use <lib/std.scad>");
        parses("*cube(1);\n%sphere(1);\n#cylinder(1);\n!cube(2);");
        parses("echo(\"hi\", 1+2);");
        parses("assert(x > 0, \"x must be positive\");");
    }

    #[test]
    fn parses_lists_and_comprehensions() {
        parses("v = [1, 2, 3];");
        parses("v = [for (i = [0:5]) i*i];");
        parses("v = [for (i = [0:5]) if (i % 2 == 0) i];");
        parses("v = [each [1,2], 3, each [4,5]];");
        parses("v = [let (a=1) a, a+1];");
        parses("v = [0:5];");
        parses("v = [0:2:10];");
        parses("pts = [for (i = [0:3]) [i, i*2]];");
    }

    #[test]
    fn parses_expressions() {
        parses("x = a ? b : c ? d : e;");
        parses("x = -2 ^ 2;");
        parses("x = !a && b || c;");
        parses("x = f(1, 2, 3);");
        parses("x = a[0][1];");
        parses("x = let (a = 1, b = 2) a + b;");
        parses("x = function (a, b) a + b;");
    }

    #[test]
    fn parses_member_access() {
        let e = expr("p.x");
        match e.node {
            ExprKind::Member { base, field } => {
                assert_eq!(field, "x");
                assert!(matches!(base.node, ExprKind::Ident(ref n) if n == "p"));
            }
            other => panic!("expected member access, got {other:?}"),
        }

        let e = assign_value("v = a[0].x;");
        match e.node {
            ExprKind::Member { base, field } => {
                assert_eq!(field, "x");
                match base.node {
                    ExprKind::Index { base, index } => {
                        assert!(matches!(base.node, ExprKind::Ident(ref n) if n == "a"));
                        assert!(matches!(index.node, ExprKind::Num(n) if n == 0.0));
                    }
                    other => panic!("expected indexing, got {other:?}"),
                }
            }
            other => panic!("expected member access, got {other:?}"),
        }

        let e = assign_value("v = a.b.c;");
        match e.node {
            ExprKind::Member { base, field } => {
                assert_eq!(field, "c");
                match base.node {
                    ExprKind::Member { base, field } => {
                        assert_eq!(field, "b");
                        assert!(matches!(base.node, ExprKind::Ident(ref n) if n == "a"));
                    }
                    other => panic!("expected nested member access, got {other:?}"),
                }
            }
            other => panic!("expected member access, got {other:?}"),
        }

        let e = expr("cube(p.x)");
        match e.node {
            ExprKind::Call { name, args } => {
                assert_eq!(name, "cube");
                assert_eq!(args.len(), 1);
                assert!(matches!(args[0].value.node, ExprKind::Member { .. }));
            }
            other => panic!("expected a call, got {other:?}"),
        }

        let e = assign_value("v = [0, p.x, s.y/2];");
        match e.node {
            ExprKind::List(elems) => {
                assert_eq!(elems.len(), 3);
                assert!(matches!(
                    elems[0],
                    ListElem::Expr(ref e) if matches!(e.node, ExprKind::Num(_))
                ));
                assert!(matches!(
                    elems[1],
                    ListElem::Expr(ref e) if matches!(e.node, ExprKind::Member { .. })
                ));
                match elems[2] {
                    ListElem::Expr(ref e) => match e.node {
                        ExprKind::Binary { op, ref lhs, .. } => {
                            assert_eq!(op, BinOp::Div);
                            assert!(matches!(lhs.node, ExprKind::Member { .. }));
                        }
                        ref other => panic!("expected division, got {other:?}"),
                    },
                    ref other => panic!("expected an expression, got {other:?}"),
                }
            }
            other => panic!("expected a list, got {other:?}"),
        }

        parses("v = $POCKET[0].y;");
        parses("v = f(p).y;");
        parses("translate(p.x) cube(1);");
    }

    #[test]
    fn rejects_bad_member_access() {
        rejects("v = p.;");
        rejects("v = p.5;");
        rejects("v = p.+1;");
        rejects("v = p.for;");

        let diag = parse("v = p.;").unwrap_err();
        assert!(
            diag.message.contains("member access") && diag.message.contains("`;`"),
            "unexpected message: {}",
            diag.message
        );
    }

    #[test]
    fn parses_unary_plus() {
        let e = expr("+5");
        assert!(matches!(e.node, ExprKind::Num(n) if n == 5.0));

        let e = expr("+p.x");
        assert!(matches!(e.node, ExprKind::Member { .. }));

        let e = assign_value("v = [-1:2:+1];");
        match e.node {
            ExprKind::Range { start, step, end } => {
                assert!(matches!(start.node, ExprKind::Unary { op: UnOp::Neg, .. }));
                assert!(
                    matches!(step.as_deref().map(|s| &s.node), Some(ExprKind::Num(n)) if *n == 2.0)
                );
                assert!(matches!(end.node, ExprKind::Num(n) if n == 1.0));
            }
            other => panic!("expected a range, got {other:?}"),
        }

        parses("for (mz = [-1:2:+1]) translate([0,0,mz]) cube(1);");
        parses("v = 1 + +2;");
    }

    #[test]
    fn rejects_bad_syntax() {
        rejects("cube(;");
        rejects("module foo(");
        rejects("if x cube();");
        rejects("x = ;");
        rejects("}");
    }
}
