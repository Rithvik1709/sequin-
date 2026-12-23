use crate::ast::*;
use crate::capability::{self, Capabilities, Capability, covered};
use crate::diagnostic::{Diagnostic, Span};
use crate::gateway::web_action;
use crate::project::{File, Project, Scope};
use crate::types::Type;
use std::collections::HashSet;

pub const MODULES: [&str; 12] = [
    "fs", "http", "env", "clock", "random", "json", "map", "dates", "csv", "ai", "tools",
    "progress",
];
const RESERVED: [&str; 5] = ["print", "Some", "None", "Ok", "Err"];
const BUILTIN_TYPES: [&str; 13] = [
    "Date", "Response", "Secret", "Unit", "Bool", "Int", "Float", "Text", "Json", "List", "Map",
    "Option", "Result",
];

const LIST_METHODS: [&str; 22] = [
    "first", "last", "find", "any", "all", "sum", "max", "min", "unique", "sort_by", "len", "get",
    "push", "concat", "contains", "join", "map", "filter", "fold", "sort", "reverse", "slice",
];
const TEXT_METHODS: [&str; 22] = [
    "chars",
    "index_of",
    "repeat",
    "pad_start",
    "pad_end",
    "matches",
    "find_all",
    "capture",
    "replace_all",
    "len",
    "split",
    "lines",
    "trim",
    "upper",
    "lower",
    "contains",
    "starts_with",
    "ends_with",
    "replace",
    "slice",
    "parse_int",
    "parse_float",
];
const MAP_METHODS: [&str; 6] = ["len", "get", "set", "remove", "keys", "values"];
const OPTION_METHODS: [&str; 4] = ["is_some", "is_none", "unwrap_or", "ok_or"];
const RESULT_METHODS: [&str; 5] = ["is_ok", "is_err", "unwrap_or", "map_err", "ok"];
const INT_METHODS: [&str; 6] = ["to_text", "to_float", "abs", "pow", "min", "max"];
const FLOAT_METHODS: [&str; 10] = [
    "to_text", "round", "round_to", "floor", "ceil", "abs", "pow", "sqrt", "min", "max",
];
const DATE_METHODS: [&str; 8] = [
    "year",
    "month",
    "day",
    "weekday",
    "add_days",
    "days_until",
    "format",
    "to_text",
];
const RESPONSE_METHODS: [&str; 3] = ["status", "body", "header"];
const SECRET_METHODS: [&str; 1] = ["with_prefix"];
const JSON_METHODS: [&str; 7] = [
    "get", "items", "as_text", "as_int", "as_float", "as_bool", "to_text",
];

pub enum Effect {
    None,
    Fixed(&'static str),
    Target(&'static str),
    Targets(&'static [(&'static str, usize)]),
    Request,
}

pub fn module_members(module: &str) -> &'static [&'static str] {
    match module {
        "fs" => &[
            "read",
            "list",
            "write",
            "append",
            "delete",
            "exists",
            "copy",
            "move",
            "make_folder",
        ],
        "http" => &["get", "post", "request"],
        "env" => &["read", "secret"],
        "clock" => &["now", "today"],
        "random" => &["int"],
        "json" => &["parse", "quote", "from"],
        "dates" => &["parse", "from_seconds"],
        "csv" => &["parse", "write"],
        "ai" => &["ask"],
        "tools" => &["call"],
        "progress" => &["load", "store"],
        "map" => &["empty"],
        _ => &[],
    }
}

struct Binding {
    name: String,
    span: Span,
    ty: Type,
    mutable: bool,
    level: usize,
}

#[derive(Default)]
struct Context {
    owner: String,
    declared: Capabilities,
    collected: Vec<Capabilities>,
    results: Vec<Type>,
    loops: Vec<u32>,
}

struct Checker<'a> {
    project: &'a Project,
    scopes: Vec<Scope<'a>>,
    file: usize,
    unknowns: Vec<Option<Type>>,
    bindings: Vec<Binding>,
    context: Context,
    problems: Vec<Diagnostic>,
    notes: Vec<(Note, Type)>,
    float_sums: HashSet<(usize, Span)>,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub name: String,
    pub span: Span,
    pub declared: Span,
    pub ty: String,
}

pub fn check(project: &Project) -> Vec<Diagnostic> {
    inspect(project).0
}

pub type Findings = (Vec<Diagnostic>, Vec<Note>, HashSet<(usize, Span)>);

pub fn inspect(project: &Project) -> Findings {
    let mut checker = Checker {
        project,
        scopes: project.scopes(),
        file: 0,
        unknowns: Vec::new(),
        bindings: Vec::new(),
        context: Context::default(),
        problems: Vec::new(),
        notes: Vec::new(),
        float_sums: HashSet::new(),
    };
    let mut problems = Vec::new();
    for (index, file) in project.files.iter().enumerate() {
        checker.file = index;
        checker.collect(file);
        for item in &file.program.items {
            checker.item(item);
        }
        let mut found = std::mem::take(&mut checker.problems);
        found.sort_by_key(|problem| (problem.span.line, problem.span.column));
        found.dedup_by(|a, b| a.span == b.span && a.message == b.message);
        problems.extend(
            found
                .into_iter()
                .map(|problem| problem.within((index > 0).then_some(&file.path))),
        );
    }
    let notes = std::mem::take(&mut checker.notes)
        .into_iter()
        .map(|(note, ty)| Note {
            ty: checker.resolve_fully(&ty).to_string(),
            ..note
        })
        .collect();
    (problems, notes, checker.float_sums)
}

impl<'a> Checker<'a> {
    fn report(&mut self, problem: Diagnostic) {
        self.problems.push(problem);
    }

    fn fail(&mut self, problem: Diagnostic) -> Type {
        self.report(problem);
        Type::Never
    }

    fn note(&mut self, name: &str, span: Span, ty: Type, declared: Span) {
        if self.file == 0 {
            let note = Note {
                name: name.to_owned(),
                span,
                declared,
                ty: String::new(),
            };
            self.notes.push((note, ty));
        }
    }

    fn scope(&self) -> &Scope<'a> {
        &self.scopes[self.file]
    }

    fn in_file<T>(&mut self, home: usize, work: impl FnOnce(&mut Self) -> T) -> T {
        let here = std::mem::replace(&mut self.file, home);
        let known = self.problems.len();
        let result = work(self);
        self.file = here;
        if home != here {
            self.problems.truncate(known);
        }
        result
    }

    fn importable(&self, name: &str) -> Option<String> {
        let file = &self.project.files[self.file];
        file.program
            .imports()
            .zip(&file.imports)
            .find(|(_, target)| self.project.files[**target].program.shared(name).is_some())
            .map(|(import, _)| format!("add `{name}` to the import from \"{}\"", import.path))
    }

    fn collect(&mut self, file: &'a File) {
        let mut seen: HashSet<&str> = HashSet::new();
        for item in &file.program.items {
            if let Some(name) = item.kind.name() {
                if MODULES.contains(&name)
                    || RESERVED.contains(&name)
                    || BUILTIN_TYPES.contains(&name)
                {
                    self.report(Diagnostic::new(
                        "N101",
                        item.span,
                        format!("`{name}` is built in; choose another name"),
                    ));
                } else if !seen.insert(name) {
                    self.report(Diagnostic::new(
                        "N102",
                        item.span,
                        format!("`{name}` is declared twice"),
                    ));
                }
            }
        }
        let mut imported: HashSet<&str> = HashSet::new();
        for (import, target) in file.program.imports().zip(&file.imports) {
            let wanted = &self.project.files[*target].program;
            for (name, span) in &import.names {
                if wanted.shared(name).is_none() {
                    let problem = Diagnostic::new(
                        "I102",
                        *span,
                        format!("`{}` has nothing to import called `{name}`", import.path),
                    );
                    let names: Vec<_> = wanted
                        .items
                        .iter()
                        .filter_map(|item| item.kind.name())
                        .filter(|name| *name != "main")
                        .map(str::to_owned)
                        .collect();
                    self.report(if name == "main" {
                        problem.fix("`main` belongs to its own file; import the functions it calls")
                    } else {
                        problem.options(sorted(names))
                    });
                } else if seen.contains(name.as_str()) || !imported.insert(name) {
                    self.report(
                        Diagnostic::new(
                            "N102",
                            *span,
                            format!("`{name}` is already declared or imported in this file"),
                        )
                        .fix("rename one of them"),
                    );
                }
            }
        }
    }

    fn item(&mut self, item: &'a Item) {
        match &item.kind {
            ItemKind::Import(_) => {}
            ItemKind::Record(record) => {
                for (_, field) in &record.fields {
                    self.convert(field);
                }
            }
            ItemKind::Enum(declared) => {
                for payload in declared.variants.iter().filter_map(|(_, p)| p.as_ref()) {
                    self.convert(payload);
                }
            }
            ItemKind::Test(test) => {
                self.start("test", Capabilities::new(), Type::Unit);
                self.body(&test.body, &Type::Unit, item.span);
            }
            ItemKind::Function(function) => {
                let result = function
                    .result
                    .as_ref()
                    .map_or(Type::Unit, |result| self.convert(result));
                self.start(&function.name, function.uses.clone(), result.clone());
                for param in &function.params {
                    if let Some(annotation) = &param.annotation {
                        let ty = self.convert(annotation);
                        self.declare(&param.name, ty, false, param.span);
                    }
                }
                if function.name == "main" {
                    self.entry_point(function, &result, item.span);
                }
                self.body(&function.body, &result, item.span);
            }
        }
    }

    fn start(&mut self, owner: &str, declared: Capabilities, result: Type) {
        self.bindings.clear();
        self.context = Context {
            owner: owner.to_owned(),
            declared,
            collected: Vec::new(),
            results: vec![result],
            loops: vec![0],
        };
    }

    fn entry_point(&mut self, function: &Function, result: &Type, span: Span) {
        let params: Vec<_> = self.bindings.iter().map(|binding| &binding.ty).collect();
        let params_fit = match params.as_slice() {
            [] => function.params.is_empty(),
            [only] => **only == Type::list(Type::Text),
            _ => false,
        };
        let result_fits = *result == Type::Unit || *result == Type::result(Type::Unit, Type::Text);
        if !params_fit || !result_fits {
            self.report(
                Diagnostic::new("T110", span, "`main` has the wrong shape").options([
                    "fn main()",
                    "fn main(args: List<Text>)",
                    "fn main() -> Result<Unit, Text>",
                    "fn main(args: List<Text>) -> Result<Unit, Text>",
                ]),
            );
        }
    }

    fn body(&mut self, body: &'a Block, result: &Type, span: Span) {
        let found = self.block(body);
        let span = body.statements.last().map_or(span, |last| last.span);
        if *result == Type::Unit {
            self.discard(&found, span);
        } else {
            self.expect_type(result, &found, span);
        }
    }

    fn convert(&mut self, expr: &TypeExpr) -> Type {
        match &expr.kind {
            TypeExprKind::Function(params, result, uses) => Type::Function(
                params.iter().map(|param| self.convert(param)).collect(),
                Box::new(self.convert(result)),
                uses.clone(),
            ),
            TypeExprKind::Named(name, arguments) => {
                let mut converted: Vec<_> = arguments
                    .iter()
                    .map(|argument| self.convert(argument))
                    .collect();
                let wanted = match name.as_str() {
                    "List" | "Map" | "Option" => 1,
                    "Result" => 2,
                    _ => 0,
                };
                if converted.len() != wanted {
                    return self.fail(
                        Diagnostic::new(
                            "T101",
                            expr.span,
                            format!(
                                "`{name}` takes {wanted} type arguments, found {}",
                                converted.len()
                            ),
                        )
                        .options([
                            "List<Text>",
                            "Map<Int>",
                            "Option<Text>",
                            "Result<Text, Text>",
                        ]),
                    );
                }
                let last = converted.pop();
                match (name.as_str(), last, converted.pop()) {
                    ("Unit", ..) => Type::Unit,
                    ("Bool", ..) => Type::Bool,
                    ("Int", ..) => Type::Int,
                    ("Float", ..) => Type::Float,
                    ("Text", ..) => Type::Text,
                    ("Json", ..) => Type::Json,
                    ("Secret", ..) => Type::Secret,
                    ("Response", ..) => Type::Response,
                    ("Date", ..) => Type::Date,
                    ("List", Some(item), _) => Type::list(item),
                    ("Map", Some(item), _) => Type::Map(Box::new(item)),
                    ("Option", Some(item), _) => Type::option(item),
                    ("Result", Some(err), Some(ok)) => Type::result(ok, err),
                    _ => {
                        if let Some((home, _)) = self.scope().records.get(name.as_str()) {
                            return Type::Record(*home, name.clone());
                        }
                        if let Some((home, _)) = self.scope().enums.get(name.as_str()) {
                            return Type::Enum(*home, name.clone());
                        }
                        let options: Vec<_> = BUILTIN_TYPES
                            .iter()
                            .map(|name| (*name).to_owned())
                            .chain(self.scope().names())
                            .collect();
                        let problem = Diagnostic::new(
                            "N100",
                            expr.span,
                            format!("there is no type called `{name}`"),
                        );
                        let hint = foreign_type(name)
                            .map(|known| format!("write `{known}`"))
                            .or_else(|| self.importable(name));
                        let problem = match hint {
                            Some(hint) => problem.fix(hint),
                            None => problem.options(sorted(options)),
                        };
                        self.fail(problem)
                    }
                }
            }
        }
    }

    fn unknown(&mut self) -> Type {
        self.unknowns.push(None);
        Type::Unknown(self.unknowns.len() - 1)
    }

    fn resolve(&self, ty: &Type) -> Type {
        let mut current = ty.clone();
        while let Type::Unknown(id) = current {
            match &self.unknowns[id] {
                Some(next) => current = next.clone(),
                None => break,
            }
        }
        current
    }

    fn resolve_fully(&self, ty: &Type) -> Type {
        let inner = |ty: &Type| Box::new(self.resolve_fully(ty));
        match self.resolve(ty) {
            Type::List(item) => Type::List(inner(&item)),
            Type::Map(item) => Type::Map(inner(&item)),
            Type::Option(item) => Type::Option(inner(&item)),
            Type::Result(ok, err) => Type::Result(inner(&ok), inner(&err)),
            Type::Function(params, result, uses) => Type::Function(
                params
                    .iter()
                    .map(|param| self.resolve_fully(param))
                    .collect(),
                inner(&result),
                uses,
            ),
            other => other,
        }
    }

    fn mentions(&self, ty: &Type, id: usize) -> bool {
        match self.resolve(ty) {
            Type::Unknown(other) => other == id,
            Type::List(item) | Type::Map(item) | Type::Option(item) => self.mentions(&item, id),
            Type::Result(ok, err) => self.mentions(&ok, id) || self.mentions(&err, id),
            Type::Function(params, result, _) => {
                self.mentions(&result, id) || params.iter().any(|param| self.mentions(param, id))
            }
            _ => false,
        }
    }

    fn unify(&mut self, expected: &Type, found: &Type) -> bool {
        let (expected, found) = (self.resolve(expected), self.resolve(found));
        match (&expected, &found) {
            (Type::Never, _) | (_, Type::Never) => true,
            (Type::Unknown(a), Type::Unknown(b)) if a == b => true,
            (Type::Unknown(id), other) | (other, Type::Unknown(id)) => {
                if self.mentions(other, *id) {
                    return false;
                }
                self.unknowns[*id] = Some(other.clone());
                true
            }
            (Type::List(a), Type::List(b))
            | (Type::Map(a), Type::Map(b))
            | (Type::Option(a), Type::Option(b)) => self.unify(a, b),
            (Type::Result(a, x), Type::Result(b, y)) => self.unify(a, b) && self.unify(x, y),
            (Type::Function(a, x, allowed), Type::Function(b, y, used)) => {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| self.unify(b, a))
                    && self.unify(x, y)
                    && used.iter().all(|used| covered(allowed, used))
            }
            (a, b) => a == b,
        }
    }

    fn expect_type(&mut self, expected: &Type, found: &Type, span: Span) {
        if self.unify(expected, found) {
            return;
        }
        let (expected, found) = (self.resolve_fully(expected), self.resolve_fully(found));
        let same = if expected.to_string() == found.to_string() {
            " with the same name from another file"
        } else {
            ""
        };
        let problem = Diagnostic::new(
            "T100",
            span,
            format!("expected {expected}, found {found}{same}"),
        );
        let fix = match (&expected, &found) {
            (Type::Float, Type::Int) => Some("convert it with `.to_float()`".to_owned()),
            (Type::Int, Type::Float) => Some("convert it with `.round()`".to_owned()),
            (Type::Text, Type::Int | Type::Float) => {
                Some("convert it with `.to_text()` or use f\"{value}\"".to_owned())
            }
            (Type::Result(ok, _), other) if **ok == *other => {
                Some("wrap the value in `Ok(...)`".to_owned())
            }
            (Type::Option(item), other) if **item == *other => {
                Some("wrap the value in `Some(...)`".to_owned())
            }
            (other, Type::Result(ok, _)) if **ok == *other => {
                Some("take the value out with `?`, `match` or `.unwrap_or(...)`".to_owned())
            }
            (other, Type::Option(item)) if **item == *other => {
                Some("take the value out with `match` or `.unwrap_or(...)`".to_owned())
            }
            _ => None,
        };
        self.report(match fix {
            Some(fix) => problem.fix(fix),
            None => problem,
        });
    }

    fn discard(&mut self, ty: &Type, span: Span) {
        if matches!(self.resolve(ty), Type::Result(..)) {
            self.report(
                Diagnostic::new("T102", span, "this Result is ignored, so a failure would be hidden")
                    .fix("handle it with `match`, pass it up with `?`, or write `let _ = ...` to ignore it on purpose"),
            );
        }
    }

    fn declare(&mut self, name: &str, ty: Type, mutable: bool, span: Span) {
        if name == "_" {
            return;
        }
        let taken = MODULES.contains(&name)
            || RESERVED.contains(&name)
            || self.bindings.iter().any(|binding| binding.name == name);
        if taken {
            self.report(
                Diagnostic::new("N103", span, format!("`{name}` is already in use here"))
                    .fix("choose a different name; names cannot be reused inside a function"),
            );
        }
        self.note(name, span, ty.clone(), span);
        self.bindings.push(Binding {
            name: name.to_owned(),
            span,
            ty,
            mutable,
            level: self.context.collected.len(),
        });
    }

    fn find(&self, name: &str) -> Option<&Binding> {
        self.bindings
            .iter()
            .rev()
            .find(|binding| binding.name == name)
    }

    fn require(&mut self, wanted: Capability, span: Span) {
        if !covered(&self.context.declared, &wanted) {
            let owner = self.context.owner.clone();
            let problem = Diagnostic::new(
                "P101",
                span,
                format!("`{owner}` needs permission to {}", wanted.describe()),
            );
            self.report(if owner == "test" {
                problem.fix("tests run without permissions; test the logic in a function that takes the data as a parameter")
            } else {
                problem.fix(format!("if this access is intended, add `{wanted}` to the `uses` list of `{owner}`"))
            });
        }
        if let Some(collected) = self.context.collected.last_mut() {
            collected.insert(wanted);
        }
    }

    fn require_any(&mut self, action: &'static str, span: Span) {
        let held: Vec<_> = self
            .context
            .declared
            .iter()
            .filter(|held| held.action == action)
            .cloned()
            .collect();
        if held.is_empty() {
            let owner = self.context.owner.clone();
            self.report(
                Diagnostic::new(
                    "P102",
                    span,
                    format!("`{owner}` uses `{action}` on a target decided while running, but declares no `{action}` permission"),
                )
                .fix(format!("add the narrowest target that works, as `{action}(\"...\")`, to the `uses` list of `{owner}`")),
            );
        }
        if let Some(collected) = self.context.collected.last_mut() {
            collected.extend(held);
        }
    }

    fn block(&mut self, block: &'a Block) -> Type {
        let mark = self.bindings.len();
        let mut result = Type::Unit;
        let mut stops = false;
        let last = block.statements.len().saturating_sub(1);
        for (index, statement) in block.statements.iter().enumerate() {
            if stops {
                self.report(Diagnostic::new(
                    "T108",
                    statement.span,
                    "this code can never run",
                ));
                break;
            }
            let found = self.statement(statement);
            stops = matches!(
                statement.kind,
                StatementKind::Return(_) | StatementKind::Break | StatementKind::Continue
            );
            if index == last {
                result = found;
            } else if matches!(statement.kind, StatementKind::Expr(_)) {
                self.discard(&found, statement.span);
            }
        }
        self.bindings.truncate(mark);
        result
    }

    fn statement(&mut self, statement: &'a Statement) -> Type {
        let span = statement.span;
        match &statement.kind {
            StatementKind::Let {
                name,
                mutable,
                annotation,
                value,
            } => {
                let expected = annotation.as_ref().map(|ty| self.convert(ty));
                let found = self.infer(value, expected.as_ref());
                if let Some(expected) = &expected {
                    self.expect_type(expected, &found, value.span);
                }
                let mut ty = expected.unwrap_or(found);
                if matches!(self.resolve(&ty), Type::Never) {
                    ty = self.unknown();
                }
                self.declare(name, ty, *mutable, span);
            }
            StatementKind::Assign { name, value } => {
                let target = self
                    .find(name)
                    .map(|binding| (binding.ty.clone(), binding.mutable, binding.level));
                let Some((ty, mutable, level)) = target else {
                    self.unknown_name(name, span);
                    return Type::Unit;
                };
                if !mutable {
                    self.report(
                        Diagnostic::new("N104", span, format!("`{name}` cannot be changed"))
                            .fix(format!("declare it with `var {name} = ...`")),
                    );
                } else if level < self.context.collected.len() {
                    self.report(
                        Diagnostic::new(
                            "N105",
                            span,
                            format!(
                                "`{name}` belongs to the outer function and cannot be changed here"
                            ),
                        )
                        .fix("use a `for` loop, or return the new value"),
                    );
                }
                let found = self.infer(value, Some(&ty));
                self.expect_type(&ty, &found, value.span);
            }
            StatementKind::While { condition, body } => {
                let found = self.infer(condition, None);
                self.expect_type(&Type::Bool, &found, condition.span);
                self.repeat(body, span);
            }
            StatementKind::For { name, items, body } => {
                let found = self.infer(items, None);
                let item = self.unknown();
                self.expect_type(&Type::list(item.clone()), &found, items.span);
                let mark = self.bindings.len();
                self.declare(name, item, false, span);
                self.repeat(body, span);
                self.bindings.truncate(mark);
            }
            StatementKind::Return(value) => {
                let expected = self.context.results.last().cloned().unwrap_or(Type::Unit);
                let found = value
                    .as_ref()
                    .map_or(Type::Unit, |value| self.infer(value, Some(&expected)));
                self.expect_type(&expected, &found, span);
                return Type::Never;
            }
            StatementKind::Break | StatementKind::Continue => {
                if self.context.loops.last() == Some(&0) {
                    self.report(Diagnostic::new(
                        "S104",
                        span,
                        "`break` and `continue` only work inside a loop",
                    ));
                }
                return Type::Never;
            }
            StatementKind::Expect(value) => {
                let found = self.infer(value, None);
                self.expect_type(&Type::Bool, &found, value.span);
            }
            StatementKind::Expr(value) => return self.infer(value, None),
        }
        Type::Unit
    }

    fn repeat(&mut self, body: &'a Block, span: Span) {
        if let Some(depth) = self.context.loops.last_mut() {
            *depth += 1;
        }
        let found = self.block(body);
        self.discard(
            &found,
            body.statements.last().map_or(span, |last| last.span),
        );
        if let Some(depth) = self.context.loops.last_mut() {
            *depth -= 1;
        }
    }

    fn unknown_name(&mut self, name: &str, span: Span) -> Type {
        let mut options: Vec<_> = self
            .bindings
            .iter()
            .map(|binding| binding.name.clone())
            .chain(self.scope().names())
            .chain(MODULES.iter().map(|name| (*name).to_owned()))
            .chain(["print".to_owned()])
            .collect();
        options = sorted(options);
        let hint = match name {
            "len" => Some("call it as a method: `value.len()`"),
            "str" | "int" | "float" | "String" => {
                Some("convert with `.to_text()`, `.parse_int()` or `.to_float()`")
            }
            "println" | "console" => Some("use `print(value)`"),
            "null" | "nil" | "undefined" => Some("use `None`"),
            "True" => Some("write `true`"),
            "False" => Some("write `false`"),
            "range" => Some("use `while` with a counter"),
            "open" => Some("use `fs.read(path)`"),
            _ => None,
        };
        let hint = hint.map(str::to_owned).or_else(|| self.importable(name));
        let problem = Diagnostic::new("N100", span, format!("there is nothing called `{name}`"));
        self.fail(match hint {
            Some(hint) => problem.fix(hint),
            None => problem.options(options),
        })
    }

    fn infer(&mut self, expr: &'a Expr, expected: Option<&Type>) -> Type {
        let span = expr.span;
        match &expr.kind {
            ExprKind::Unit => Type::Unit,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Text(_) => Type::Text,
            ExprKind::Template(parts) => {
                for part in parts {
                    if let TemplatePart::Value(value) = part {
                        self.infer(value, None);
                    }
                }
                Type::Text
            }
            ExprKind::List(items) => {
                let item = self.unknown();
                for value in items {
                    let found = self.infer(value, Some(&item));
                    self.expect_type(&item, &found, value.span);
                }
                Type::list(item)
            }
            ExprKind::Name(name) => self.name(name, span),
            ExprKind::Unary(op, operand) => {
                let found = self.infer(operand, None);
                match op {
                    UnaryOp::Not => {
                        self.expect_type(&Type::Bool, &found, operand.span);
                        Type::Bool
                    }
                    UnaryOp::Negate => match self.resolve(&found) {
                        Type::Int | Type::Float | Type::Never => found,
                        other => self.fail(Diagnostic::new(
                            "T104",
                            span,
                            format!("`-` needs a number, found {}", self.resolve_fully(&other)),
                        )),
                    },
                }
            }
            ExprKind::Binary(op, left, right) => self.binary(*op, left, right, span),
            ExprKind::Call(callee, arguments) => self.call(callee, arguments, span),
            ExprKind::Field(object, field) => self.field(object, field, span),
            ExprKind::Try(inner) => self.attempt(inner, span),
            ExprKind::If(condition, then, otherwise) => {
                let found = self.infer(condition, None);
                self.expect_type(&Type::Bool, &found, condition.span);
                let first = self.block(then);
                let end = then.statements.last().map_or(span, |last| last.span);
                match otherwise {
                    None => {
                        self.discard(&first, end);
                        Type::Unit
                    }
                    Some(otherwise) => {
                        let second = self.infer(otherwise, expected);
                        self.expect_type(&first, &second, otherwise.span);
                        self.join(first, second)
                    }
                }
            }
            ExprKind::Match(subject, arms) => self.matching(subject, arms, expected, span),
            ExprKind::Lambda(lambda) => self.lambda(lambda, expected, span),
            ExprKind::Block(block) => self.block(block),
        }
    }

    fn join(&self, first: Type, second: Type) -> Type {
        if matches!(self.resolve(&first), Type::Never) {
            second
        } else {
            first
        }
    }

    fn name(&mut self, name: &str, span: Span) -> Type {
        if let Some(binding) = self.find(name) {
            let (ty, declared) = (binding.ty.clone(), binding.span);
            self.note(name, span, ty.clone(), declared);
            return ty;
        }
        if name == "None" {
            let item = self.unknown();
            return Type::option(item);
        }
        if let Some(function) = self.scope().functions.get(name).copied() {
            let (home, function) = function;
            return self.in_file(home, |checker| checker.function_type(function));
        }
        if RESERVED.contains(&name) || MODULES.contains(&name) {
            return self.fail(
                Diagnostic::new("N106", span, format!("`{name}` cannot be used as a value"))
                    .options(
                        module_members(name)
                            .iter()
                            .map(|member| format!("{name}.{member}(...)")),
                    ),
            );
        }
        self.unknown_name(name, span)
    }

    fn function_type(&mut self, function: &Function) -> Type {
        let params = function
            .params
            .iter()
            .filter_map(|param| param.annotation.as_ref())
            .map(|annotation| self.convert(annotation))
            .collect();
        let result = function
            .result
            .as_ref()
            .map_or(Type::Unit, |result| self.convert(result));
        Type::Function(params, Box::new(result), function.uses.clone())
    }

    fn binary(&mut self, op: BinaryOp, left: &'a Expr, right: &'a Expr, span: Span) -> Type {
        let first = self.infer(left, None);
        let second = self.infer(right, None);
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            self.expect_type(&Type::Bool, &first, left.span);
            self.expect_type(&Type::Bool, &second, right.span);
            return Type::Bool;
        }
        if op == BinaryOp::Range {
            self.expect_type(&Type::Int, &first, left.span);
            self.expect_type(&Type::Int, &second, right.span);
            return Type::list(Type::Int);
        }
        self.expect_type(&first, &second, right.span);
        let joined = self.join(first, second);
        let ty = self.resolve(&joined);
        let accepted = match op {
            BinaryOp::Equal | BinaryOp::NotEqual => {
                !matches!(ty, Type::Function(..) | Type::Secret | Type::Response)
            }
            BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual => {
                comparable(&ty)
            }
            BinaryOp::Add => matches!(ty, Type::Int | Type::Float | Type::Text | Type::Never),
            _ => matches!(ty, Type::Int | Type::Float | Type::Never),
        };
        if !accepted {
            let shown = self.resolve_fully(&ty);
            let problem = Diagnostic::new(
                "T104",
                span,
                format!("`{}` does not work on {shown}", op.symbol()),
            );
            return self.fail(match ty {
                Type::List(_) if op == BinaryOp::Add => {
                    problem.fix("join lists with `.concat(other)`")
                }
                _ => problem,
            });
        }
        match op {
            BinaryOp::Add
            | BinaryOp::Subtract
            | BinaryOp::Multiply
            | BinaryOp::Divide
            | BinaryOp::Remainder => ty,
            _ => Type::Bool,
        }
    }

    fn attempt(&mut self, inner: &'a Expr, span: Span) -> Type {
        let found = self.infer(inner, None);
        let outer = self.context.results.last().cloned().unwrap_or(Type::Unit);
        let (value, wanted) = match self.resolve(&found) {
            Type::Result(ok, err) => {
                let any = self.unknown();
                (*ok, Type::result(any, *err))
            }
            Type::Option(item) => {
                let any = self.unknown();
                (*item, Type::option(any))
            }
            Type::Never => return Type::Never,
            other => {
                let shown = self.resolve_fully(&other);
                return self.fail(
                    Diagnostic::new(
                        "T107",
                        span,
                        format!("`?` needs a Result or Option, found {shown}"),
                    )
                    .fix("remove the `?`"),
                );
            }
        };
        if !self.unify(&outer, &wanted) {
            let (outer, wanted) = (self.resolve_fully(&outer), self.resolve_fully(&wanted));
            self.report(
                Diagnostic::new(
                    "T107",
                    span,
                    format!("`?` would return {wanted}, but this function returns {outer}"),
                )
                .fix("change the function's result type, or handle the value with `match`"),
            );
        }
        value
    }

    fn field(&mut self, object: &'a Expr, field: &str, span: Span) -> Type {
        if let Some((declared, payload)) = self.variant(object, field, span) {
            let Some(payload) = payload else {
                return declared;
            };
            if payload.is_some() {
                self.report(
                    Diagnostic::new("T106", span, format!("`{declared}.{field}` holds a value"))
                        .fix(format!("write `{declared}.{field}(...)`")),
                );
            }
            return declared;
        }
        if let ExprKind::Name(module) = &object.kind
            && self.find(module).is_none()
            && MODULES.contains(&module.as_str())
            && !module_members(module).contains(&field)
        {
            return self.fail(no_member(module, field, span));
        }
        let owner = self.infer(object, None);
        match self.resolve(&owner) {
            Type::Never => Type::Never,
            Type::Record(home, name) => match self.record_field(home, &name, field) {
                Some(ty) => ty,
                None => {
                    let fields = self.scopes[home]
                        .records
                        .get(name.as_str())
                        .map(|(_, record)| {
                            record.fields.iter().map(|(name, _)| name.clone()).collect()
                        })
                        .unwrap_or_default();
                    self.fail(
                        Diagnostic::new("N107", span, format!("{name} has no field `{field}`"))
                            .options(sorted(fields)),
                    )
                }
            },
            other => {
                let shown = self.resolve_fully(&other);
                let methods = methods_of(&other);
                let problem =
                    Diagnostic::new("N107", span, format!("{shown} has no field `{field}`"));
                self.fail(if methods.contains(&field) {
                    problem.fix(format!("call it: `.{field}(...)`"))
                } else {
                    problem.options(methods.iter().map(|name| format!("{name}()")))
                })
            }
        }
    }

    fn record_field(&mut self, home: usize, record: &str, field: &str) -> Option<Type> {
        let (_, declared) = self.scopes[home].records.get(record).copied()?;
        let (_, ty) = declared.fields.iter().find(|(name, _)| name == field)?;
        Some(self.in_file(home, |checker| checker.convert(ty)))
    }

    fn variant(
        &mut self,
        object: &Expr,
        variant: &str,
        span: Span,
    ) -> Option<(Type, Option<Option<Type>>)> {
        let ExprKind::Name(name) = &object.kind else {
            return None;
        };
        if self.find(name).is_some() {
            return None;
        }
        let (home, declared) = self.scope().enums.get(name.as_str()).copied()?;
        match declared.variants.iter().find(|(found, _)| found == variant) {
            Some((_, payload)) => {
                let payload = payload
                    .as_ref()
                    .map(|payload| self.in_file(home, |checker| checker.convert(payload)));
                Some((Type::Enum(home, name.clone()), Some(payload)))
            }
            None => {
                let ty = self.fail(
                    Diagnostic::new("N107", span, format!("{name} has no variant `{variant}`"))
                        .options(
                            declared
                                .variants
                                .iter()
                                .map(|(found, _)| format!("{name}.{found}")),
                        ),
                );
                Some((ty, None))
            }
        }
    }

    fn call(&mut self, callee: &'a Expr, arguments: &'a [Argument], span: Span) -> Type {
        match &callee.kind {
            ExprKind::Name(name) if self.find(name).is_none() => {
                match name.as_str() {
                    "print" => {
                        let item = self.unknown();
                        self.arguments("print", &[item], arguments, span);
                        return Type::Unit;
                    }
                    "Some" => {
                        let item = self.unknown();
                        self.arguments("Some", std::slice::from_ref(&item), arguments, span);
                        return Type::option(item);
                    }
                    "Ok" => {
                        let (ok, err) = (self.unknown(), self.unknown());
                        self.arguments("Ok", std::slice::from_ref(&ok), arguments, span);
                        return Type::result(ok, err);
                    }
                    "Err" => {
                        let (ok, err) = (self.unknown(), self.unknown());
                        self.arguments("Err", std::slice::from_ref(&err), arguments, span);
                        return Type::result(ok, err);
                    }
                    _ => {}
                }
                if let Some((home, record)) = self.scope().records.get(name.as_str()).copied() {
                    return self.construct(home, record, arguments, span);
                }
            }
            ExprKind::Field(object, member) => {
                if let ExprKind::Name(module) = &object.kind
                    && self.find(module).is_none()
                    && MODULES.contains(&module.as_str())
                {
                    return self.module_call(module, member, arguments, callee.span);
                }
                if let Some((declared, payload)) = self.variant(object, member, callee.span) {
                    match payload {
                        Some(Some(payload)) => {
                            self.arguments(member, &[payload], arguments, span);
                        }
                        Some(None) => {
                            self.report(
                                Diagnostic::new(
                                    "T106",
                                    span,
                                    format!("`{declared}.{member}` holds no value"),
                                )
                                .fix(format!("write `{declared}.{member}` without brackets")),
                            );
                        }
                        None => {}
                    }
                    return declared;
                }
                let owner = self.infer(object, None);
                let owner = self.resolve(&owner);
                if let Type::Record(home, name) = &owner
                    && let Some(ty) = self.record_field(*home, name, member)
                {
                    return self.call_value(&ty, member, arguments, span);
                }
                return self.method(&owner, member, arguments, callee.span);
            }
            _ => {}
        }
        let ty = self.infer(callee, None);
        let label = match &callee.kind {
            ExprKind::Name(name) => name.as_str(),
            _ => "this function",
        };
        self.call_value(&ty, label, arguments, span)
    }

    fn call_value(
        &mut self,
        ty: &Type,
        label: &str,
        arguments: &'a [Argument],
        span: Span,
    ) -> Type {
        match self.resolve(ty) {
            Type::Function(params, result, uses) => {
                self.arguments(label, &params, arguments, span);
                for used in uses {
                    self.require(used, span);
                }
                *result
            }
            Type::Never => {
                for argument in arguments {
                    self.infer(&argument.value, None);
                }
                Type::Never
            }
            other => {
                let shown = self.resolve_fully(&other);
                self.fail(Diagnostic::new(
                    "T105",
                    span,
                    format!("{shown} cannot be called"),
                ))
            }
        }
    }

    fn arguments(&mut self, label: &str, params: &[Type], arguments: &'a [Argument], span: Span) {
        if params.len() != arguments.len() {
            let shown: Vec<_> = params
                .iter()
                .map(|param| self.resolve_fully(param).to_string())
                .collect();
            self.report(
                Diagnostic::new(
                    "T106",
                    span,
                    format!(
                        "`{label}` takes {} arguments, found {}",
                        params.len(),
                        arguments.len()
                    ),
                )
                .fix(format!("call it as `{label}({})`", shown.join(", "))),
            );
        }
        for (index, argument) in arguments.iter().enumerate() {
            if argument.name.is_some() {
                self.report(
                    Diagnostic::new(
                        "T106",
                        argument.value.span,
                        "only records take named arguments",
                    )
                    .fix("pass the values in order, without names"),
                );
            }
            let expected = params.get(index);
            let found = self.infer(&argument.value, expected);
            if let Some(expected) = expected {
                self.expect_type(expected, &found, argument.value.span);
            }
        }
    }

    fn construct(
        &mut self,
        home: usize,
        record: &'a Record,
        arguments: &'a [Argument],
        span: Span,
    ) -> Type {
        let mut missing: Vec<_> = record.fields.iter().map(|(name, _)| name.clone()).collect();
        for argument in arguments {
            let field = argument.name.as_deref().unwrap_or_default();
            let expected = self.record_field(home, &record.name, field);
            let found = self.infer(&argument.value, expected.as_ref());
            match expected {
                Some(expected) => {
                    self.expect_type(&expected, &found, argument.value.span);
                    match missing.iter().position(|name| name == field) {
                        Some(index) => {
                            missing.remove(index);
                        }
                        None => self.report(Diagnostic::new(
                            "T106",
                            argument.value.span,
                            format!("`{field}` is given twice"),
                        )),
                    }
                }
                None => {
                    let message = if field.is_empty() {
                        "record values need field names".to_owned()
                    } else {
                        format!("{} has no field `{field}`", record.name)
                    };
                    self.report(
                        Diagnostic::new("N107", argument.value.span, message)
                            .options(record.fields.iter().map(|(name, _)| format!("{name}: ..."))),
                    );
                }
            }
        }
        if !missing.is_empty() {
            self.report(
                Diagnostic::new("T106", span, format!("{} is missing fields", record.name))
                    .fix(format!("add {}", missing.join(", "))),
            );
        }
        Type::Record(home, record.name.clone())
    }

    fn module_call(
        &mut self,
        module: &str,
        member: &str,
        arguments: &'a [Argument],
        span: Span,
    ) -> Type {
        let text_result = || Type::result(Type::Text, Type::Text);
        let done = || Type::result(Type::Unit, Type::Text);
        let text = Type::Text;
        let (params, result, effect) = match (module, member) {
            ("fs", "read") => (vec![text], text_result(), Effect::Target("fs.read")),
            ("fs", "list") => (
                vec![text],
                Type::result(Type::list(Type::Text), Type::Text),
                Effect::Target("fs.read"),
            ),
            ("fs", "write") => (vec![text.clone(), text], done(), Effect::Target("fs.write")),
            ("fs", "delete") => (vec![text], done(), Effect::Target("fs.delete")),
            ("http", "get") => (vec![text], text_result(), Effect::Target("http.get")),
            ("http", "post") => (
                vec![text.clone(), text],
                text_result(),
                Effect::Target("http.post"),
            ),
            ("fs", "append") => (vec![text.clone(), text], done(), Effect::Target("fs.write")),
            ("fs", "exists") => (vec![text], Type::Bool, Effect::Target("fs.read")),
            ("fs", "make_folder") => (vec![text], done(), Effect::Target("fs.write")),
            ("fs", "copy") => (
                vec![text.clone(), text],
                done(),
                Effect::Targets(&[("fs.read", 0), ("fs.write", 1)]),
            ),
            ("fs", "move") => (
                vec![text.clone(), text],
                done(),
                Effect::Targets(&[("fs.read", 0), ("fs.delete", 0), ("fs.write", 1)]),
            ),
            ("http", "request") => (
                vec![
                    text.clone(),
                    text.clone(),
                    Type::Map(Box::new(Type::Text)),
                    Type::Map(Box::new(Type::Secret)),
                    text,
                ],
                Type::result(Type::Response, Type::Text),
                Effect::Request,
            ),
            ("env", "secret") => (
                vec![text],
                Type::option(Type::Secret),
                Effect::Target("env.read"),
            ),
            ("clock", "today") => (vec![], Type::Date, Effect::Fixed("clock.now")),
            ("json", "from") => {
                let item = self.unknown();
                (vec![item], Type::Json, Effect::None)
            }
            ("dates", "parse") => (
                vec![text],
                Type::result(Type::Date, Type::Text),
                Effect::None,
            ),
            ("dates", "from_seconds") => (vec![Type::Int], Type::Date, Effect::None),
            ("csv", "parse") => (
                vec![text],
                Type::result(Type::list(Type::list(Type::Text)), Type::Text),
                Effect::None,
            ),
            ("csv", "write") => (
                vec![Type::list(Type::list(Type::Text))],
                Type::Text,
                Effect::None,
            ),
            ("ai", "ask") => (
                vec![text.clone(), text],
                text_result(),
                Effect::Target("ai.ask"),
            ),
            ("tools", "call") => (
                vec![text, Type::Json],
                Type::result(Type::Json, Type::Text),
                Effect::Target("tools.call"),
            ),
            ("progress", "load") => (
                vec![text],
                Type::option(Type::Json),
                Effect::Fixed("progress.keep"),
            ),
            ("progress", "store") => (
                vec![text, Type::Json],
                done(),
                Effect::Fixed("progress.keep"),
            ),
            ("env", "read") => (
                vec![text],
                Type::option(Type::Text),
                Effect::Target("env.read"),
            ),
            ("clock", "now") => (vec![], Type::Int, Effect::Fixed("clock.now")),
            ("random", "int") => (
                vec![Type::Int, Type::Int],
                Type::Int,
                Effect::Fixed("random.int"),
            ),
            ("json", "parse") => (
                vec![text],
                Type::result(Type::Json, Type::Text),
                Effect::None,
            ),
            ("json", "quote") => (vec![text], Type::Text, Effect::None),
            ("map", "empty") => {
                let item = self.unknown();
                (vec![], Type::Map(Box::new(item)), Effect::None)
            }
            _ => {
                return self.fail(no_member(module, member, span));
            }
        };
        self.arguments(&format!("{module}.{member}"), &params, arguments, span);
        match effect {
            Effect::None => {}
            Effect::Fixed(action) => self.require(
                Capability {
                    action: action.to_owned(),
                    scope: None,
                },
                span,
            ),
            Effect::Target(action) => self.reach(action, arguments.first(), span),
            Effect::Targets(reached) => {
                for (action, index) in reached {
                    self.reach(action, arguments.get(*index), span);
                }
            }
            Effect::Request => {
                let action = match arguments.first().map(|argument| &argument.value.kind) {
                    Some(ExprKind::Text(method)) => web_action(method),
                    _ => None,
                };
                match action {
                    Some(action) => self.reach(action, arguments.get(1), span),
                    None => self.report(
                        Diagnostic::new("P103", span, "write the kind of request as plain text")
                            .options(["\"GET\"", "\"POST\"", "\"PUT\"", "\"PATCH\"", "\"DELETE\""]),
                    ),
                }
            }
        }
        if (module, member) == ("json", "from")
            && let Some(kind) = self.unsharable(&params[0], &mut Vec::new())
        {
            self.report(Diagnostic::new(
                "T104",
                span,
                format!("a {kind} cannot be turned into JSON"),
            ));
        }
        result
    }

    fn reach(&mut self, action: &'static str, target: Option<&Argument>, span: Span) {
        match target.map(|argument| &argument.value.kind) {
            Some(ExprKind::Text(target)) => match literal_target(action, target) {
                Ok(wanted) => self.require(wanted, span),
                Err(message) => self.report(Diagnostic::new("P100", span, message)),
            },
            _ => self.require_any(action, span),
        }
    }

    fn unsharable(&mut self, ty: &Type, seen: &mut Vec<(usize, String)>) -> Option<&'static str> {
        let ty = self.resolve(ty);
        let (home, name) = match ty {
            Type::Function(..) => return Some("function"),
            Type::Secret => return Some("Secret"),
            Type::Response => return Some("Response"),
            Type::List(item) | Type::Map(item) | Type::Option(item) => {
                return self.unsharable(&item, seen);
            }
            Type::Result(ok, err) => {
                return self
                    .unsharable(&ok, seen)
                    .or_else(|| self.unsharable(&err, seen));
            }
            Type::Record(home, name) | Type::Enum(home, name) => (home, name),
            _ => return None,
        };
        if seen.contains(&(home, name.clone())) {
            return None;
        }
        seen.push((home, name.clone()));
        let scope = &self.scopes[home];
        let inner: Vec<&TypeExpr> = match (
            scope.records.get(name.as_str()),
            scope.enums.get(name.as_str()),
        ) {
            (Some((_, record)), _) => record.fields.iter().map(|(_, ty)| ty).collect(),
            (_, Some((_, declared))) => {
                let payloads = declared.variants.iter();
                payloads.filter_map(|(_, ty)| ty.as_ref()).collect()
            }
            _ => Vec::new(),
        };
        inner.into_iter().find_map(|ty| {
            let ty = self.in_file(home, |checker| checker.convert(ty));
            self.unsharable(&ty, seen)
        })
    }

    fn method(&mut self, owner: &Type, name: &str, arguments: &'a [Argument], span: Span) -> Type {
        let (int, text, flag) = (Type::Int, Type::Text, Type::Bool);
        let mut sorted_by = None;
        let signature = match (owner, name) {
            (Type::Never, _) => {
                for argument in arguments {
                    self.infer(&argument.value, None);
                }
                return Type::Never;
            }
            (Type::Unknown(_), _) => {
                return self.fail(
                    Diagnostic::new("T103", span, "the type of this value is not known yet")
                        .fix("add a type where the value is created, for example `let items: List<Text> = []`"),
                );
            }
            (Type::List(_) | Type::Text | Type::Map(_), "len") => (vec![], int),
            (Type::List(item), "get") => (vec![int], Type::option((**item).clone())),
            (Type::List(item), "push") => (vec![(**item).clone()], owner.clone()),
            (Type::List(_), "concat") => (vec![owner.clone()], owner.clone()),
            (Type::List(item), "contains") => (vec![(**item).clone()], flag),
            (Type::List(item), "join") => {
                self.expect_type(&Type::Text, item, span);
                (vec![text.clone()], text)
            }
            (Type::List(item), "map") => {
                let result = self.unknown();
                (
                    vec![Type::function(vec![(**item).clone()], result.clone())],
                    Type::list(result),
                )
            }
            (Type::List(item), "filter") => (
                vec![Type::function(vec![(**item).clone()], flag)],
                owner.clone(),
            ),
            (Type::List(item), "fold") => {
                let total = self.unknown();
                (
                    vec![
                        total.clone(),
                        Type::function(vec![total.clone(), (**item).clone()], total.clone()),
                    ],
                    total,
                )
            }
            (Type::List(item), "sort") => {
                let kind = self.resolve(item);
                if !comparable(&kind) {
                    let shown = self.resolve_fully(&kind);
                    self.report(
                        Diagnostic::new("T104", span, format!("`sort` does not work on {shown}"))
                            .options(["List<Int>", "List<Float>", "List<Text>"]),
                    );
                }
                (vec![], owner.clone())
            }
            (Type::List(item), "first" | "last") => (vec![], Type::option((**item).clone())),
            (Type::List(item), "find") => (
                vec![Type::function(vec![(**item).clone()], flag)],
                Type::option((**item).clone()),
            ),
            (Type::List(item), "any" | "all") => (
                vec![Type::function(vec![(**item).clone()], Type::Bool)],
                flag,
            ),
            (Type::List(_), "unique") => (vec![], owner.clone()),
            (Type::List(item), "sort_by") => {
                sorted_by = Some(self.unknown());
                let key = sorted_by.clone().unwrap_or(Type::Never);
                (
                    vec![Type::function(vec![(**item).clone()], key)],
                    owner.clone(),
                )
            }
            (Type::List(item), "sum") => {
                match self.resolve(item) {
                    Type::Float => {
                        self.float_sums.insert((self.file, span));
                    }
                    Type::Unknown(_) => {
                        self.unify(item, &Type::Int);
                    }
                    Type::Int | Type::Never => {}
                    other => {
                        let shown = self.resolve_fully(&other);
                        self.report(
                            Diagnostic::new(
                                "T104",
                                span,
                                format!("`sum` does not work on {shown}"),
                            )
                            .options(["List<Int>", "List<Float>"]),
                        );
                    }
                }
                (vec![], (**item).clone())
            }
            (Type::List(item), "max" | "min") => {
                let kind = self.resolve(item);
                if !comparable(&kind) {
                    let shown = self.resolve_fully(&kind);
                    self.report(
                        Diagnostic::new("T104", span, format!("`{name}` does not work on {shown}"))
                            .options(["List<Int>", "List<Float>", "List<Text>", "List<Date>"]),
                    );
                }
                (vec![], Type::option((**item).clone()))
            }
            (Type::Text, "chars") => (vec![], Type::list(Type::Text)),
            (Type::Text, "index_of") => (vec![text], Type::option(int)),
            (Type::Text, "repeat") => (vec![int], text),
            (Type::Text, "pad_start" | "pad_end") => (vec![int, text.clone()], text),
            (Type::Text, "matches" | "find_all" | "capture" | "replace_all") => {
                if let Some(ExprKind::Text(pattern)) =
                    arguments.first().map(|argument| &argument.value.kind)
                    && let Err(problem) = regex::Regex::new(pattern)
                {
                    self.report(Diagnostic::new("T109", span, pattern_problem(&problem)));
                }
                match name {
                    "matches" => (vec![text], flag),
                    "find_all" => (vec![text], Type::list(Type::Text)),
                    "capture" => (vec![text], Type::option(Type::list(Type::Text))),
                    _ => (vec![text.clone(), text.clone()], text),
                }
            }
            (Type::Int, "abs") => (vec![], int),
            (Type::Int, "pow" | "min" | "max") => (vec![int.clone()], int),
            (Type::Float, "abs" | "sqrt") => (vec![], Type::Float),
            (Type::Float, "pow" | "min" | "max") => (vec![Type::Float], Type::Float),
            (Type::Float, "floor" | "ceil") => (vec![], int),
            (Type::Float, "round_to") => (vec![int], Type::Float),
            (Type::Date, "year" | "month" | "day") => (vec![], int),
            (Type::Date, "weekday" | "to_text") => (vec![], text),
            (Type::Date, "add_days") => (vec![int], Type::Date),
            (Type::Date, "days_until") => (vec![Type::Date], int),
            (Type::Date, "format") => (vec![text.clone()], text),
            (Type::Response, "status") => (vec![], int),
            (Type::Response, "body") => (vec![], text),
            (Type::Response, "header") => (vec![text.clone()], Type::option(text)),
            (Type::Secret, "with_prefix") => (vec![text], Type::Secret),
            (Type::List(_), "reverse") => (vec![], owner.clone()),
            (Type::List(_) | Type::Text, "slice") => (vec![int.clone(), int], owner.clone()),
            (Type::Text, "split") => (vec![text], Type::list(Type::Text)),
            (Type::Text, "lines") => (vec![], Type::list(Type::Text)),
            (Type::Text, "trim" | "upper" | "lower") => (vec![], text),
            (Type::Text, "contains" | "starts_with" | "ends_with") => (vec![text], flag),
            (Type::Text, "replace") => (vec![text.clone(), text.clone()], text),
            (Type::Text, "parse_int") => (vec![], Type::option(int)),
            (Type::Text, "parse_float") => (vec![], Type::option(Type::Float)),
            (Type::Map(item), "get") => (vec![text], Type::option((**item).clone())),
            (Type::Map(item), "set") => (vec![text, (**item).clone()], owner.clone()),
            (Type::Map(_), "remove") => (vec![text], owner.clone()),
            (Type::Map(_), "keys") => (vec![], Type::list(text)),
            (Type::Map(item), "values") => (vec![], Type::List(item.clone())),
            (Type::Option(_), "is_some" | "is_none") => (vec![], flag),
            (Type::Option(item), "unwrap_or") => (vec![(**item).clone()], (**item).clone()),
            (Type::Option(item), "ok_or") => {
                let err = self.unknown();
                (vec![err.clone()], Type::result((**item).clone(), err))
            }
            (Type::Result(..), "is_ok" | "is_err") => (vec![], flag),
            (Type::Result(ok, _), "unwrap_or") => (vec![(**ok).clone()], (**ok).clone()),
            (Type::Result(ok, _), "ok") => (vec![], Type::option((**ok).clone())),
            (Type::Result(ok, err), "map_err") => {
                let next = self.unknown();
                (
                    vec![Type::function(vec![(**err).clone()], next.clone())],
                    Type::result((**ok).clone(), next),
                )
            }
            (Type::Int | Type::Float | Type::Json, "to_text") => (vec![], text),
            (Type::Int, "to_float") => (vec![], Type::Float),
            (Type::Float, "round") => (vec![], int),
            (Type::Json, "get") => (vec![text], Type::option(Type::Json)),
            (Type::Json, "items") => (vec![], Type::list(Type::Json)),
            (Type::Json, "as_text") => (vec![], Type::option(text)),
            (Type::Json, "as_int") => (vec![], Type::option(int)),
            (Type::Json, "as_float") => (vec![], Type::option(Type::Float)),
            (Type::Json, "as_bool") => (vec![], Type::option(flag)),
            _ => {
                let shown = self.resolve_fully(owner);
                return self.fail(
                    Diagnostic::new("N107", span, format!("{shown} has no method `{name}`"))
                        .options(methods_of(owner).iter().copied()),
                );
            }
        };
        let (params, result) = signature;
        self.builtin_arguments(name, params, arguments, span);
        if let Some(key) = sorted_by {
            let key = self.resolve(&key);
            if !comparable(&key) {
                let shown = self.resolve_fully(&key);
                self.report(Diagnostic::new(
                    "T104",
                    span,
                    format!("`sort_by` cannot put {shown} in order"),
                ));
            }
        }
        result
    }

    fn builtin_arguments(
        &mut self,
        label: &str,
        mut params: Vec<Type>,
        arguments: &'a [Argument],
        span: Span,
    ) {
        let mut inherited = Capabilities::new();
        let is_callback = |ty: &Type| matches!(ty, Type::Function(..));
        if params.len() != arguments.len() || !params.iter().any(is_callback) {
            return self.arguments(label, &params, arguments, span);
        }
        for (param, argument) in params.iter_mut().zip(arguments) {
            if argument.name.is_some() {
                self.report(
                    Diagnostic::new(
                        "T106",
                        argument.value.span,
                        "only records take named arguments",
                    )
                    .fix("pass the values in order, without names"),
                );
            }
            let found = self.infer(&argument.value, Some(param));
            if let (Type::Function(_, _, allowed), Type::Function(_, _, used)) =
                (&mut *param, self.resolve(&found))
            {
                inherited.extend(used.iter().cloned());
                *allowed = used;
            }
            self.expect_type(param, &found, argument.value.span);
        }
        for used in inherited {
            self.require(used, span);
        }
    }

    fn lambda(&mut self, lambda: &'a Lambda, expected: Option<&Type>, span: Span) -> Type {
        let expected = expected.map(|ty| self.resolve(ty));
        let (hints, result) = match expected {
            Some(Type::Function(params, result, _)) => (params, *result),
            _ => (Vec::new(), self.unknown()),
        };
        let mark = self.bindings.len();
        self.context.collected.push(Capabilities::new());
        self.context.results.push(result.clone());
        self.context.loops.push(0);
        let mut params = Vec::new();
        for (index, param) in lambda.params.iter().enumerate() {
            let ty = match (&param.annotation, hints.get(index)) {
                (Some(annotation), _) => self.convert(annotation),
                (None, Some(hint)) => hint.clone(),
                (None, None) => self.unknown(),
            };
            self.declare(&param.name, ty.clone(), false, param.span);
            params.push(ty);
        }
        let expected_result = self.resolve(&result);
        self.body(&lambda.body, &expected_result, span);
        self.bindings.truncate(mark);
        self.context.loops.pop();
        self.context.results.pop();
        let uses = self.context.collected.pop().unwrap_or_default();
        Type::Function(params, Box::new(result), uses)
    }

    fn matching(
        &mut self,
        subject: &'a Expr,
        arms: &'a [Arm],
        expected: Option<&Type>,
        span: Span,
    ) -> Type {
        let ty = self.infer(subject, None);
        let mut result = Type::Never;
        let mut complete = false;
        for arm in arms {
            if complete {
                self.report(Diagnostic::new(
                    "M102",
                    arm.pattern.span,
                    "this case is never reached because an earlier one matches everything",
                ));
            }
            let mark = self.bindings.len();
            self.pattern(&arm.pattern, &ty);
            let found = self.infer(&arm.body, expected);
            self.bindings.truncate(mark);
            self.expect_type(&result, &found, arm.body.span);
            result = self.join(result, found);
            complete |= matches!(
                arm.pattern.kind,
                PatternKind::Wildcard | PatternKind::Bind(_)
            );
        }
        let patterns: Vec<_> = arms.iter().map(|arm| &arm.pattern.kind).collect();
        if let Some(missing) = self.missing(&ty, &patterns) {
            self.report(
                Diagnostic::new(
                    "M100",
                    span,
                    format!("this match does not handle `{missing}`"),
                )
                .fix(format!("add a case: `{missing} => ...`")),
            );
        }
        result
    }

    fn pattern(&mut self, pattern: &Pattern, ty: &Type) {
        let span = pattern.span;
        match &pattern.kind {
            PatternKind::Wildcard => {}
            PatternKind::Bool(_) => self.expect_type(ty, &Type::Bool, span),
            PatternKind::Int(_) => self.expect_type(ty, &Type::Int, span),
            PatternKind::Text(_) => self.expect_type(ty, &Type::Text, span),
            PatternKind::Bind(name) => {
                if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    let owner = match self.resolve(ty) {
                        Type::Enum(_, owner) => owner,
                        _ => "EnumName".to_owned(),
                    };
                    self.report(
                        Diagnostic::new("M101", span, format!("`{name}` would match every value"))
                            .fix(format!("write `{owner}.{name}`")),
                    );
                }
                self.declare(name, ty.clone(), false, span);
            }
            PatternKind::Variant {
                enum_name,
                variant,
                payload,
            } => {
                let found = match enum_name {
                    None => match variant.as_str() {
                        "Some" | "None" => {
                            let item = self.unknown();
                            let inner = (variant == "Some").then(|| item.clone());
                            Some((Type::option(item), inner))
                        }
                        "Ok" | "Err" => {
                            let (ok, err) = (self.unknown(), self.unknown());
                            let inner = if variant == "Ok" { &ok } else { &err }.clone();
                            Some((Type::result(ok, err), Some(inner)))
                        }
                        _ => None,
                    },
                    Some(name) => {
                        let declared = self.scope().enums.get(name.as_str()).copied();
                        declared
                            .and_then(|(home, declared)| {
                                let (_, payload) = declared
                                    .variants
                                    .iter()
                                    .find(|(found, _)| found == variant)?;
                                Some((home, payload))
                            })
                            .map(|(home, payload)| {
                                let payload = payload
                                    .as_ref()
                                    .map(|ty| self.in_file(home, |checker| checker.convert(ty)));
                                (Type::Enum(home, name.clone()), payload)
                            })
                    }
                };
                let Some((matched, inner)) = found else {
                    let options = match self.resolve(ty) {
                        Type::Enum(home, name) => self.scopes[home]
                            .enums
                            .get(name.as_str())
                            .map(|(_, declared)| {
                                declared
                                    .variants
                                    .iter()
                                    .map(|(variant, _)| format!("{name}.{variant}"))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    let shown = enum_name
                        .as_ref()
                        .map_or(variant.clone(), |name| format!("{name}.{variant}"));
                    let problem =
                        Diagnostic::new("N107", span, format!("there is no variant `{shown}`"));
                    let missing = enum_name
                        .as_ref()
                        .filter(|name| !self.scope().enums.contains_key(name.as_str()))
                        .and_then(|name| self.importable(name));
                    self.report(match missing {
                        Some(hint) => problem.fix(hint),
                        None => problem.options(options),
                    });
                    return;
                };
                self.expect_type(ty, &matched, span);
                match (inner, payload) {
                    (Some(inner), Some(payload)) => self.pattern(payload, &inner),
                    (None, None) => {}
                    (Some(_), None) => self.report(
                        Diagnostic::new("M103", span, format!("`{variant}` holds a value"))
                            .fix(format!("write `{variant}(name)` or `{variant}(_)`")),
                    ),
                    (None, Some(_)) => self.report(
                        Diagnostic::new("M103", span, format!("`{variant}` holds no value"))
                            .fix("remove the brackets"),
                    ),
                }
            }
        }
    }

    fn missing(&mut self, ty: &Type, patterns: &[&PatternKind]) -> Option<String> {
        if patterns
            .iter()
            .any(|kind| matches!(kind, PatternKind::Wildcard | PatternKind::Bind(_)))
        {
            return None;
        }
        let ty = self.resolve(ty);
        let variants: Vec<(String, Option<Type>)> = match &ty {
            Type::Never => return None,
            Type::Bool => {
                return [true, false]
                    .into_iter()
                    .find(|wanted| {
                        !patterns
                            .iter()
                            .any(|kind| matches!(kind, PatternKind::Bool(value) if value == wanted))
                    })
                    .map(|missing| missing.to_string());
            }
            Type::Option(item) => vec![
                ("Some".to_owned(), Some((**item).clone())),
                ("None".to_owned(), None),
            ],
            Type::Result(ok, err) => vec![
                ("Ok".to_owned(), Some((**ok).clone())),
                ("Err".to_owned(), Some((**err).clone())),
            ],
            Type::Enum(home, name) => {
                let home = *home;
                let (_, declared) = self.scopes[home].enums.get(name.as_str()).copied()?;
                declared
                    .variants
                    .iter()
                    .map(|(variant, payload)| {
                        let payload = payload
                            .as_ref()
                            .map(|ty| self.in_file(home, |checker| checker.convert(ty)));
                        (variant.clone(), payload)
                    })
                    .collect()
            }
            _ => return Some("_".to_owned()),
        };
        let prefix = match &ty {
            Type::Enum(_, name) => format!("{name}."),
            _ => String::new(),
        };
        for (variant, payload) in variants {
            let matching: Vec<_> = patterns
                .iter()
                .filter_map(|kind| match kind {
                    PatternKind::Variant {
                        variant: found,
                        payload,
                        ..
                    } if *found == variant => Some(payload.as_deref().map(|inner| &inner.kind)),
                    _ => None,
                })
                .collect();
            let Some(payload) = payload else {
                if matching.is_empty() {
                    return Some(format!("{prefix}{variant}"));
                }
                continue;
            };
            let inner: Vec<_> = matching.into_iter().flatten().collect();
            if inner.is_empty() {
                return Some(format!("{prefix}{variant}(_)"));
            }
            if let Some(missing) = self.missing(&payload, &inner) {
                return Some(format!("{prefix}{variant}({missing})"));
            }
        }
        None
    }
}

fn literal_target(action: &str, target: &str) -> Result<Capability, String> {
    if action.starts_with("http.") {
        return Ok(Capability {
            action: action.to_owned(),
            scope: Some(capability::web_target(target)?),
        });
    }
    Capability::new(action, Some(target))
}

fn comparable(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Int | Type::Float | Type::Text | Type::Date | Type::Never
    )
}

pub fn pattern_problem(problem: &regex::Error) -> String {
    let text = problem.to_string();
    let reason = text.lines().last().unwrap_or_default();
    format!(
        "this pattern is not valid: {}",
        reason.trim_start_matches("error: ")
    )
}

fn no_member(module: &str, member: &str, span: Span) -> Diagnostic {
    Diagnostic::new("N107", span, format!("`{module}` has no `{member}`")).options(
        module_members(module)
            .iter()
            .map(|name| format!("{module}.{name}")),
    )
}

fn methods_of(ty: &Type) -> &'static [&'static str] {
    match ty {
        Type::List(_) => &LIST_METHODS,
        Type::Text => &TEXT_METHODS,
        Type::Map(_) => &MAP_METHODS,
        Type::Option(_) => &OPTION_METHODS,
        Type::Result(..) => &RESULT_METHODS,
        Type::Int => &INT_METHODS,
        Type::Float => &FLOAT_METHODS,
        Type::Json => &JSON_METHODS,
        Type::Date => &DATE_METHODS,
        Type::Response => &RESPONSE_METHODS,
        Type::Secret => &SECRET_METHODS,
        _ => &[],
    }
}

fn foreign_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "String" | "str" | "string" => "Text",
        "int" | "i64" | "i32" | "usize" | "number" => "Int",
        "float" | "f64" | "double" => "Float",
        "bool" | "boolean" => "Bool",
        "void" | "None" => "Unit",
        "Vec" | "Array" | "list" => "List<...>",
        "dict" | "HashMap" | "Dict" => "Map<...>",
        "Optional" | "Maybe" => "Option<...>",
        _ => return None,
    })
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    names
}
