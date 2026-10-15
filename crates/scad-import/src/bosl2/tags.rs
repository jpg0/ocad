use std::cell::RefCell;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

#[derive(Clone)]
struct TagState {
    tag: String,
    save_tag: Option<String>,
    hidden: Vec<String>,
    shown: Option<Vec<String>>,
}

impl TagState {
    fn initial() -> TagState {
        TagState {
            tag: String::new(),
            save_tag: None,
            hidden: Vec::new(),
            shown: None,
        }
    }

    fn is_shown(&self) -> bool {
        let shown = match &self.shown {
            None => true,
            Some(list) => list.contains(&self.tag),
        };
        shown && !self.hidden.contains(&self.tag)
    }
}

thread_local! {
    static STATES: RefCell<Vec<TagState>> = RefCell::new(vec![TagState::initial()]);
}

fn current() -> TagState {
    STATES.with(|states| {
        states
            .borrow()
            .last()
            .cloned()
            .unwrap_or_else(TagState::initial)
    })
}

fn within<T>(state: TagState, body: impl FnOnce() -> T) -> T {
    STATES.with(|states| states.borrow_mut().push(state));
    let out = body();
    STATES.with(|states| {
        states.borrow_mut().pop();
    });
    out
}

pub(crate) fn is_shown() -> bool {
    current().is_shown()
}

pub(crate) fn current_tag() -> String {
    current().tag
}

pub(crate) fn for_attached_children<T>(body: impl FnOnce() -> T) -> T {
    let mut state = current();
    if let Some(saved) = state.save_tag.take() {
        state.tag = saved;
    }
    within(state, body)
}

pub(crate) fn tagged<T>(tag: &str, body: impl FnOnce() -> T) -> T {
    let mut state = current();
    state.tag = tag.to_string();
    within(state, body)
}

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    if children.is_empty() {
        return Err(Diag::eval(
            pos,
            format!("{name}() needs children; it was given none"),
        ));
    }
    match name {
        "tag" => {
            let tag = tag_arg(args, "tag", pos, name)?;
            run(ev, children, env, with_tag(&tag))
        }
        "tag_this" => {
            let tag = tag_arg(args, "tag", pos, name)?;
            run(ev, children, env, move |state| {
                state.save_tag = Some(state.tag.clone());
                state.tag = tag;
            })
        }
        "default_tag" => {
            let tag = tag_arg(args, "tag", pos, name)?;
            let do_tag = args.named("do_tag").or_else(|| args.pos(1));
            let apply = do_tag.is_none_or(Value::truthy);
            if apply && current().tag.is_empty() {
                run(ev, children, env, with_tag(&tag))
            } else {
                run(ev, children, env, |_| {})
            }
        }
        "force_tag" => {
            let tag = match args.named("tag").or_else(|| args.pos(0)) {
                Some(value) if !value.is_undef() => tag_arg(args, "tag", pos, name)?,
                _ => current().tag,
            };
            let mut state = current();
            state.tag = tag;
            if !state.is_shown() {
                return Ok(None);
            }
            state.shown = None;
            state.hidden.clear();
            evaluate(ev, children, env, state)
        }
        "hide" => {
            let tags = tag_list(args, "tags", pos, name)?;
            run(ev, children, env, move |state| state.hidden.extend(tags))
        }
        "show_only" => {
            let tags = tag_list(args, "tags", pos, name)?;
            run(ev, children, env, move |state| state.shown = Some(tags))
        }
        "show_int" => {
            let tags = tag_list(args, "tags", pos, name)?;
            run(ev, children, env, move |state| narrow(state, tags))
        }
        "show_all" => run(ev, children, env, |state| {
            state.shown = None;
            state.hidden.clear();
        }),
        "diff" => diff(ev, args, children, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is not a BOSL2 tag module the importer handles"),
        )),
    }
}

fn diff(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    let remove = tag_set(args, "remove", 0, "remove", pos)?;
    let keep = tag_set(args, "keep", 1, "keep", pos)?;
    let mut body: Option<Shape> = None;
    if is_shown() {
        let mut hidden = remove.clone();
        hidden.extend(keep.iter().cloned());
        let positive = run(ev, children, env, move |state| state.hidden.extend(hidden))?;
        let removal = run(ev, children, env, {
            let remove = remove.clone();
            move |state| state.shown = Some(remove)
        })?;
        body = match (positive, removal) {
            (Some(positive), Some(removal)) => Some(positive.difference(removal)),
            (positive, _) => positive,
        };
    }
    let kept = run(ev, children, env, move |state| narrow(state, keep))?;
    Ok(match (body, kept) {
        (Some(body), Some(kept)) => Some(body.union(kept)),
        (body, kept) => body.or(kept),
    })
}

fn narrow(state: &mut TagState, tags: Vec<String>) {
    state.shown = Some(match state.shown.take() {
        None => tags,
        Some(existing) => existing.into_iter().filter(|t| tags.contains(t)).collect(),
    });
}

fn with_tag(tag: &str) -> impl FnOnce(&mut TagState) + '_ {
    move |state| state.tag = tag.to_string()
}

fn run(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &Env,
    update: impl FnOnce(&mut TagState),
) -> Result<Option<Shape>, Diag> {
    let mut state = current();
    update(&mut state);
    evaluate(ev, children, env, state)
}

fn evaluate(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &Env,
    state: TagState,
) -> Result<Option<Shape>, Diag> {
    let shapes = within(state, || ev.child_shapes(children, env))?;
    Ok(shape::union_all(shapes))
}

fn tag_arg(args: &EArgs, key: &str, pos: Pos, name: &str) -> Result<String, Diag> {
    let value = args
        .named(key)
        .or_else(|| args.pos(0))
        .ok_or_else(|| Diag::eval(pos, format!("{name}() needs a `{key}` string")))?;
    let text = value.as_str().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{name}(): `{key}` must be a string, got {}",
                value.type_name()
            ),
        )
    })?;
    if text.contains(' ') {
        return Err(Diag::eval(
            pos,
            format!("{name}(): the tag \"{text}\" contains a space, which BOSL2 forbids"),
        ));
    }
    Ok(text.to_string())
}

fn tag_list(args: &EArgs, key: &str, pos: Pos, name: &str) -> Result<Vec<String>, Diag> {
    let value = args
        .named(key)
        .or_else(|| args.pos(0))
        .ok_or_else(|| Diag::eval(pos, format!("{name}() needs a `{key}` string of tags")))?;
    split_tags(value, key, pos, name)
}

fn tag_set(
    args: &EArgs,
    key: &str,
    index: usize,
    default: &str,
    pos: Pos,
) -> Result<Vec<String>, Diag> {
    match args.named(key).or_else(|| args.pos(index)) {
        None => Ok(vec![default.to_string()]),
        Some(value) => split_tags(value, key, pos, "diff"),
    }
}

fn split_tags(value: &Value, key: &str, pos: Pos, name: &str) -> Result<Vec<String>, Diag> {
    let text = value.as_str().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{name}(): `{key}` must be a string of tags, got {}",
                value.type_name()
            ),
        )
    })?;
    Ok(text.split_whitespace().map(str::to_string).collect())
}
