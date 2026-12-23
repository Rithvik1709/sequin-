use crate::ast::*;
use crate::capability::{Capabilities, list};

const WIDTH: usize = 100;
const INDENT: &str = "    ";

pub fn format(program: &Program) -> String {
    let mut out = String::new();
    for (index, item) in program.items.iter().enumerate() {
        let together =
            index > 0 && item.lead.comments.is_empty() && matches!(item.kind, ItemKind::Import(_));
        if index > 0 && !together {
            out.push('\n');
        }
        comments(&mut out, &item.lead.comments, 0);
        out.push_str(&declaration(&item.kind));
        out.push('\n');
    }
    if !program.trailing_comments.is_empty() {
        if !program.items.is_empty() {
            out.push('\n');
        }
        comments(&mut out, &program.trailing_comments, 0);
    }
    out
}

fn comments(out: &mut String, comments: &[String], level: usize) {
    for comment in comments {
        out.push_str(&INDENT.repeat(level));
        out.push_str(format!("// {comment}").trim_end());
        out.push('\n');
    }
}

pub fn signature(kind: &ItemKind) -> String {
    match kind {
        ItemKind::Function(function) => {
            let result = function
                .result
                .as_ref()
                .map(|result| format!(" -> {}", type_expr(result)))
                .unwrap_or_default();
            format!(
                "fn {}({}){result}{}",
                function.name,
                params(&function.params),
                uses(&function.uses)
            )
        }
        other => declaration(other),
    }
}

fn declaration(kind: &ItemKind) -> String {
    match kind {
        ItemKind::Import(import) => {
            let names: Vec<_> = import.names.iter().map(|(name, _)| name.as_str()).collect();
            let from = quoted(&import.path);
            let short = format!("import {{ {} }} from {from}", names.join(", "));
            if short.len() <= WIDTH {
                short
            } else {
                format!(
                    "import {{\n{INDENT}{},\n}} from {from}",
                    names.join(&format!(",\n{INDENT}"))
                )
            }
        }
        ItemKind::Record(record) => members(
            &format!("record {}", record.name),
            record
                .fields
                .iter()
                .map(|(name, ty)| format!("{name}: {}", type_expr(ty))),
        ),
        ItemKind::Enum(declared) => members(
            &format!("enum {}", declared.name),
            declared
                .variants
                .iter()
                .map(|(name, payload)| match payload {
                    Some(payload) => format!("{name}({})", type_expr(payload)),
                    None => name.clone(),
                }),
        ),
        ItemKind::Test(test) => format!("test {} {}", quoted(&test.name), block(&test.body, 0)),
        ItemKind::Function(function) => {
            let result = function
                .result
                .as_ref()
                .map(|result| format!(" -> {}", type_expr(result)))
                .unwrap_or_default();
            let head = format!("fn {}({}){result}", function.name, params(&function.params));
            let body = block(&function.body, 0);
            let uses = uses(&function.uses);
            if head.len() + uses.len() > WIDTH {
                format!("{head}\n{INDENT}{} {body}", uses.trim_start())
            } else {
                format!("{head}{uses} {body}")
            }
        }
    }
}

fn members(head: &str, members: impl Iterator<Item = String>) -> String {
    let lines: String = members
        .map(|member| format!("{INDENT}{member}\n"))
        .collect();
    if lines.is_empty() {
        format!("{head} {{}}")
    } else {
        format!("{head} {{\n{lines}}}")
    }
}

fn uses(uses: &Capabilities) -> String {
    if uses.is_empty() {
        String::new()
    } else {
        format!(" uses {}", list(uses))
    }
}

fn params(params: &[Param]) -> String {
    params
        .iter()
        .map(|param| match &param.annotation {
            Some(ty) => format!("{}: {}", param.name, type_expr(ty)),
            None => param.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn type_expr(ty: &TypeExpr) -> String {
    let join = |types: &[TypeExpr]| types.iter().map(type_expr).collect::<Vec<_>>().join(", ");
    match &ty.kind {
        TypeExprKind::Named(name, arguments) if arguments.is_empty() => name.clone(),
        TypeExprKind::Named(name, arguments) => format!("{name}<{}>", join(arguments)),
        TypeExprKind::Function(params, result, used) => {
            format!(
                "fn({}) -> {}{}",
                join(params),
                type_expr(result),
                uses(used)
            )
        }
    }
}

fn block(block: &Block, level: usize) -> String {
    if block.statements.is_empty() && block.trailing_comments.is_empty() {
        return "{}".to_owned();
    }
    let mut out = "{\n".to_owned();
    let inner = level + 1;
    for statement in &block.statements {
        if statement.lead.gap {
            out.push('\n');
        }
        comments(&mut out, &statement.lead.comments, inner);
        out.push_str(&INDENT.repeat(inner));
        out.push_str(&statement_text(&statement.kind, inner));
        out.push('\n');
    }
    comments(&mut out, &block.trailing_comments, inner);
    out.push_str(&INDENT.repeat(level));
    out.push('}');
    out
}

fn statement_text(kind: &StatementKind, level: usize) -> String {
    match kind {
        StatementKind::Let {
            name,
            mutable,
            annotation,
            value,
        } => {
            let keyword = if *mutable { "var" } else { "let" };
            let annotation = annotation
                .as_ref()
                .map(|ty| format!(": {}", type_expr(ty)))
                .unwrap_or_default();
            format!("{keyword} {name}{annotation} = {}", expr(value, level))
        }
        StatementKind::Assign { name, value } => format!("{name} = {}", expr(value, level)),
        StatementKind::While { condition, body } => {
            format!("while {} {}", expr(condition, level), block(body, level))
        }
        StatementKind::For { name, items, body } => {
            format!(
                "for {name} in {} {}",
                expr(items, level),
                block(body, level)
            )
        }
        StatementKind::Return(None) => "return".to_owned(),
        StatementKind::Return(Some(value)) => format!("return {}", expr(value, level)),
        StatementKind::Break => "break".to_owned(),
        StatementKind::Continue => "continue".to_owned(),
        StatementKind::Expect(value) => format!("expect {}", expr(value, level)),
        StatementKind::Expr(value) => expr(value, level),
    }
}

fn expr(value: &Expr, level: usize) -> String {
    match &value.kind {
        ExprKind::Unit => "()".to_owned(),
        ExprKind::Bool(value) => value.to_string(),
        ExprKind::Int(value) => value.to_string(),
        ExprKind::Float(value) => format!("{value:?}"),
        ExprKind::Text(text) => quoted(text),
        ExprKind::Template(parts) => {
            let body: String = parts
                .iter()
                .map(|part| match part {
                    TemplatePart::Literal(text) => {
                        escaped(text).replace('{', "{{").replace('}', "}}")
                    }
                    TemplatePart::Value(value) => format!("{{{}}}", expr(value, level)),
                })
                .collect();
            format!("f\"{body}\"")
        }
        ExprKind::Name(name) => name.clone(),
        ExprKind::List(items) => wrapped("[", "]", level, |level| {
            items.iter().map(|item| expr(item, level)).collect()
        }),
        ExprKind::Unary(op, operand) => {
            let symbol = match op {
                UnaryOp::Negate => "-",
                UnaryOp::Not => "!",
            };
            format!("{symbol}{}", grouped(operand, 7, level))
        }
        ExprKind::Binary(op, left, right) => {
            let precedence = op.precedence();
            let left_minimum = if precedence == 3 { 4 } else { precedence };
            let gap = if *op == BinaryOp::Range { "" } else { " " };
            format!(
                "{}{gap}{}{gap}{}",
                grouped(left, left_minimum, level),
                op.symbol(),
                grouped(right, precedence + 1, level)
            )
        }
        ExprKind::Call(callee, arguments) => {
            let callee = grouped(callee, 8, level);
            wrapped(&format!("{callee}("), ")", level, |level| {
                arguments
                    .iter()
                    .map(|argument| match &argument.name {
                        Some(name) => format!("{name}: {}", expr(&argument.value, level)),
                        None => expr(&argument.value, level),
                    })
                    .collect()
            })
        }
        ExprKind::Field(object, field) => format!("{}.{field}", grouped(object, 8, level)),
        ExprKind::Try(inner) => format!("{}?", grouped(inner, 8, level)),
        ExprKind::If(condition, then, otherwise) => {
            let otherwise = otherwise
                .as_ref()
                .map(|branch| format!(" else {}", expr(branch, level)))
                .unwrap_or_default();
            format!(
                "if {} {}{otherwise}",
                expr(condition, level),
                block(then, level)
            )
        }
        ExprKind::Match(subject, arms) => {
            let inner = INDENT.repeat(level + 1);
            let arms: String = arms
                .iter()
                .map(|arm| {
                    format!(
                        "{inner}{} => {}\n",
                        pattern(&arm.pattern),
                        expr(&arm.body, level + 1)
                    )
                })
                .collect();
            format!(
                "match {} {{\n{arms}{}}}",
                expr(subject, level),
                INDENT.repeat(level)
            )
        }
        ExprKind::Lambda(lambda) => {
            let head = format!("fn({})", params(&lambda.params));
            if let [only] = lambda.body.statements.as_slice()
                && let StatementKind::Expr(value) = &only.kind
                && only.lead.comments.is_empty()
                && lambda.body.trailing_comments.is_empty()
            {
                let short = expr(value, level);
                if !short.contains('\n') && head.len() + short.len() < WIDTH / 2 + 20 {
                    return format!("{head} {{ {short} }}");
                }
            }
            format!("{head} {}", block(&lambda.body, level))
        }
        ExprKind::Block(body) => block(body, level),
    }
}

fn wrapped(open: &str, close: &str, level: usize, items: impl Fn(usize) -> Vec<String>) -> String {
    let flat = items(level);
    let first_lines = flat
        .iter()
        .filter_map(|item| item.lines().next())
        .map(|line| line.len() + 2)
        .sum::<usize>();
    if flat.len() < 2 || open.len() + first_lines + level * INDENT.len() <= WIDTH {
        return format!("{open}{}{close}", flat.join(", "));
    }
    let inner = INDENT.repeat(level + 1);
    let lines: String = items(level + 1)
        .iter()
        .map(|item| format!("{inner}{item},\n"))
        .collect();
    format!("{open}\n{lines}{}{close}", INDENT.repeat(level))
}

fn grouped(value: &Expr, minimum: u8, level: usize) -> String {
    let precedence = match &value.kind {
        ExprKind::Binary(op, ..) => op.precedence(),
        ExprKind::Unary(..) => 7,
        ExprKind::Lambda(_) | ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(_) => 7,
        _ => 8,
    };
    let text = expr(value, level);
    if precedence < minimum {
        format!("({text})")
    } else {
        text
    }
}

fn pattern(value: &Pattern) -> String {
    match &value.kind {
        PatternKind::Wildcard => "_".to_owned(),
        PatternKind::Bind(name) => name.clone(),
        PatternKind::Bool(value) => value.to_string(),
        PatternKind::Int(value) => value.to_string(),
        PatternKind::Text(text) => quoted(text),
        PatternKind::Variant {
            enum_name,
            variant,
            payload,
        } => {
            let name = enum_name
                .as_ref()
                .map_or(variant.clone(), |name| format!("{name}.{variant}"));
            match payload {
                Some(payload) => format!("{name}({})", pattern(payload)),
                None => name,
            }
        }
    }
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", escaped(text))
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
        .replace('\r', "\\r")
}
