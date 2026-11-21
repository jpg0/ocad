use std::cell::RefCell;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

#[derive(Clone, Debug, PartialEq)]
enum TagFilter {
    All,
    Only(Vec<String>),
}

#[derive(Clone)]
struct TagState {
    tag: String,
    save_tag: Option<String>,
    hidden: Vec<String>,
    filter: TagFilter,
}

impl TagState {
    fn new() -> Self {
        Self {
            tag: String::new(),
            save_tag: None,
            hidden: Vec::new(),
            filter: TagFilter::All,
        }
    }

    fn is_shown(&self) -> bool {
        let shown = match &self.filter {
            TagFilter::All => true,
            TagFilter::Only(list) => list.contains(&self.tag),
        };
        shown && !self.hidden.contains(&self.tag)
    }

    fn with_tag(&self, tag: &str) -> Self {
        let mut next = self.clone();
        next.tag = tag.to_string();
        next
    }

    fn with_hidden(&self, tags: &[String]) -> Self {
        let mut next = self.clone();
        next.hidden.extend(tags.iter().cloned());
        next
    }

    fn with_only(&self, tags: Vec<String>) -> Self {
        let mut next = self.clone();
        next.filter = TagFilter::Only(tags);
        next
    }

    fn intersect_only(&self, tags: Vec<String>) -> Self {
        let mut next = self.clone();
        next.filter = match next.filter {
            TagFilter::All => TagFilter::Only(tags),
            TagFilter::Only(existing) => {
                TagFilter::Only(existing.into_iter().filter(|t| tags.contains(t)).collect())
            }
        };
        next
    }

    fn show_all(&self) -> Self {
        let mut next = self.clone();
        next.filter = TagFilter::All;
        next.hidden.clear();
        next
    }

    fn save_tag(&mut self, new_tag: String) {
        self.save_tag = Some(self.tag.clone());
        self.tag = new_tag;
    }

    fn restore_tag(&mut self) {
        if let Some(saved) = self.save_tag.take() {
            self.tag = saved;
        }
    }
}

thread_local! {
    static STATES: RefCell<Vec<TagState>> = RefCell::new(vec![TagState::new()]);
}

fn current() -> TagState {
    STATES.with(|states| {
        states
            .borrow()
            .last()
            .cloned()
            .unwrap_or_else(TagState::new)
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
    state.restore_tag();
    within(state, body)
}

pub(crate) fn tagged<T>(tag: &str, body: impl FnOnce() -> T) -> T {
    within(current().with_tag(tag), body)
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
            evaluate(ev, children, env, current().with_tag(&tag))
        }
        "tag_this" => {
            let tag = tag_arg(args, "tag", pos, name)?;
            let mut state = current();
            state.save_tag(tag);
            evaluate(ev, children, env, state)
        }
        "default_tag" => {
            let tag = tag_arg(args, "tag", pos, name)?;
            let do_tag = args.named("do_tag").or_else(|| args.pos(1));
            let apply = do_tag.is_none_or(Value::truthy);
            let state = if apply && current().tag.is_empty() {
                current().with_tag(&tag)
            } else {
                current()
            };
            evaluate(ev, children, env, state)
        }
        "force_tag" => {
            let tag = match args.named("tag").or_else(|| args.pos(0)) {
                Some(value) if !value.is_undef() => tag_arg(args, "tag", pos, name)?,
                _ => current().tag,
            };
            let state = current().with_tag(&tag);
            if !state.is_shown() {
                return Ok(None);
            }
            evaluate(ev, children, env, state.show_all())
        }
        "hide" => {
            let tags = tag_list(args, "tags", pos, name)?;
            evaluate(ev, children, env, current().with_hidden(&tags))
        }
        "show_only" => {
            let tags = tag_list(args, "tags", pos, name)?;
            evaluate(ev, children, env, current().with_only(tags))
        }
        "show_int" => {
            let tags = tag_list(args, "tags", pos, name)?;
            evaluate(ev, children, env, current().intersect_only(tags))
        }
        "show_all" => evaluate(ev, children, env, current().show_all()),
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
        let positive = evaluate(ev, children, env, current().with_hidden(&hidden))?;
        let removal = evaluate(ev, children, env, current().with_only(remove))?;
        body = match (positive, removal) {
            (Some(positive), Some(removal)) => Some(positive.difference(removal)),
            (positive, _) => positive,
        };
    }
    let kept = evaluate(ev, children, env, current().intersect_only(keep))?;
    Ok(match (body, kept) {
        (Some(body), Some(kept)) => Some(body.union(kept)),
        (body, kept) => body.or(kept),
    })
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
