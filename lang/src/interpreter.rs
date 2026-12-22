use crate::ast::*;
use crate::capability::{Capabilities, covered, list};
use crate::checker::MODULES;
use crate::diagnostic::{Diagnostic, Span};
use crate::gateway::{Gateway, Refusal};
use crate::project::{Project, Scope};
use crate::value::{FunctionValue, RecordValue, Value, VariantValue};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

const MAX_CALL_DEPTH: u32 = 500;
const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub steps: u64,
    pub time: Duration,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            steps: 10_000_000,
            time: Duration::from_secs(60),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    Program,
    Permission,
    Budget,
}

#[derive(Debug)]
pub struct Fault {
    pub kind: FaultKind,
    pub detail: Diagnostic,
}

enum Flow {
    Return(Value),
    Break,
    Continue,
    Fault(Box<Fault>),
}

type Step<T> = Result<T, Flow>;

struct Frame {
    values: Vec<(String, Value)>,
    uses: Rc<Capabilities>,
    file: usize,
}

pub struct Interpreter<'a> {
    project: &'a Project,
    scopes: Vec<Scope<'a>>,
    uses: HashMap<*const Function, Rc<Capabilities>>,
    gateway: Gateway,
    output: &'a mut dyn Write,
    steps_left: u64,
    limit: u64,
    deadline: Instant,
    depth: u32,
}

impl<'a> Interpreter<'a> {
    pub fn new(
        project: &'a Project,
        gateway: Gateway,
        budget: Budget,
        output: &'a mut dyn Write,
    ) -> Self {
        Self {
            project,
            scopes: project.scopes(),
            uses: project
                .files
                .iter()
                .flat_map(|file| file.program.functions())
                .map(|function| (Rc::as_ptr(function), Rc::new(function.uses.clone())))
                .collect(),
            gateway,
            output,
            steps_left: budget.steps,
            limit: budget.steps,
            deadline: Instant::now() + budget.time,
            depth: 0,
        }
    }

    pub fn run_main(&mut self, arguments: Vec<String>) -> Result<Result<(), String>, Box<Fault>> {
        let Some((_, main)) = self.scopes[0].functions.get("main").copied() else {
            return Err(Box::new(Fault {
                kind: FaultKind::Program,
                detail: Diagnostic::new(
                    "R100",
                    Span::default(),
                    "this file has no `main` function",
                )
                .fix("add `fn main() { ... }`"),
            }));
        };
        let missing: Capabilities = main
            .uses
            .iter()
            .filter(|wanted| !covered(self.gateway.grants(), wanted))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(Box::new(Fault {
                kind: FaultKind::Permission,
                detail: Diagnostic::new(
                    "P200",
                    Span::default(),
                    format!(
                        "nothing was run: `main` asks for {} which this run does not allow",
                        list(&missing)
                    ),
                )
                .fix("review the request, then pass each permission you accept with --allow"),
            }));
        }
        let arguments = if main.params.is_empty() {
            Vec::new()
        } else {
            vec![Value::list(
                arguments.into_iter().map(Value::text).collect(),
            )]
        };
        let result = self
            .call_named(0, "main", arguments, Span::default())
            .map_err(|flow| self.locate(flow))?;
        Ok(match result.as_variant() {
            Some(("Err", Some(message))) => Err(message.to_string()),
            _ => Ok(()),
        })
    }

    pub fn run_test(&mut self, test: &Test) -> Result<(), Box<Fault>> {
        let mut frame = Frame {
            values: Vec::new(),
            uses: Rc::default(),
            file: 0,
        };
        match self.block(&test.body, &mut frame) {
            Ok(_) | Err(Flow::Return(_)) => Ok(()),
            Err(flow) => Err(self.locate(flow)),
        }
    }

    fn locate(&self, flow: Flow) -> Box<Fault> {
        let mut fault = into_fault(flow);
        if fault.detail.file.as_ref() == Some(&self.project.files[0].path) {
            fault.detail.file = None;
        }
        fault
    }

    fn charge(&mut self, steps: u64, span: Span) -> Step<()> {
        let before = self.steps_left;
        let Some(left) = before.checked_sub(steps) else {
            return Err(fault(
                FaultKind::Budget,
                Diagnostic::new("B100", span, format!("stopped after {} steps", self.limit))
                    .fix("look for a loop that never ends, or raise --max-steps"),
            ));
        };
        self.steps_left = left;
        if before >> 10 != left >> 10 && Instant::now() >= self.deadline {
            return Err(fault(
                FaultKind::Budget,
                Diagnostic::new("B101", span, "stopped because the time limit ran out")
                    .fix("raise --max-seconds if the work is expected to take longer"),
            ));
        }
        Ok(())
    }

    fn make_text(&mut self, text: String, span: Span) -> Step<Value> {
        self.charge(text.len() as u64 / 64, span)?;
        if text.len() > MAX_TEXT_BYTES {
            return Err(fault(
                FaultKind::Budget,
                Diagnostic::new("B102", span, "this text grew past 16 MB"),
            ));
        }
        Ok(Value::text(text))
    }

    fn make_list(&mut self, items: Vec<Value>, span: Span) -> Step<Value> {
        self.charge(items.len() as u64 / 16, span)?;
        Ok(Value::list(items))
    }

    fn call_named(
        &mut self,
        file: usize,
        name: &str,
        arguments: Vec<Value>,
        span: Span,
    ) -> Step<Value> {
        let (home, function) = self.scopes[file].functions[name];
        let uses = Rc::clone(&self.uses[&Rc::as_ptr(function)]);
        let values = function
            .params
            .iter()
            .map(|param| param.name.clone())
            .zip(arguments)
            .collect();
        let result = self.enter(
            &function.body,
            Frame {
                values,
                uses,
                file: home,
            },
            span,
        )?;
        Ok(if function.result.is_some() {
            result
        } else {
            Value::Unit
        })
    }

    fn enter(&mut self, body: &Block, mut frame: Frame, span: Span) -> Step<Value> {
        if self.depth >= MAX_CALL_DEPTH {
            return Err(fault(
                FaultKind::Budget,
                Diagnostic::new(
                    "B103",
                    span,
                    format!("calls are nested more than {MAX_CALL_DEPTH} deep"),
                )
                .fix("check that the recursion ends, or use a loop"),
            ));
        }
        self.depth += 1;
        let result = self.block(body, &mut frame);
        self.depth -= 1;
        match result {
            Err(Flow::Return(value)) => Ok(value),
            Err(Flow::Fault(mut fault)) => {
                if fault.detail.file.is_none() {
                    fault.detail.file = Some(self.project.files[frame.file].path.clone());
                }
                Err(Flow::Fault(fault))
            }
            other => other,
        }
    }

    fn call_value(&mut self, value: &Value, arguments: Vec<Value>, span: Span) -> Step<Value> {
        let Value::Function(function) = value else {
            return Err(internal(span));
        };
        match function.as_ref() {
            FunctionValue::Named(file, name) => self.call_named(*file, name, arguments, span),
            FunctionValue::Closure {
                file,
                lambda,
                captured,
                uses,
            } => {
                let mut values = captured.clone();
                values.extend(
                    lambda
                        .params
                        .iter()
                        .map(|param| param.name.clone())
                        .zip(arguments),
                );
                let frame = Frame {
                    values,
                    uses: Rc::clone(uses),
                    file: *file,
                };
                self.enter(&lambda.body, frame, span)
            }
        }
    }

    fn block(&mut self, block: &Block, frame: &mut Frame) -> Step<Value> {
        let mark = frame.values.len();
        let mut result = Ok(Value::Unit);
        for statement in &block.statements {
            result = self.statement(statement, frame);
            if result.is_err() {
                break;
            }
        }
        frame.values.truncate(mark);
        result
    }

    fn statement(&mut self, statement: &Statement, frame: &mut Frame) -> Step<Value> {
        self.charge(1, statement.span)?;
        match &statement.kind {
            StatementKind::Let { name, value, .. } => {
                let value = self.eval(value, frame)?;
                frame.values.push((name.clone(), value));
            }
            StatementKind::Assign { name, value } => {
                let value = self.eval(value, frame)?;
                match frame
                    .values
                    .iter_mut()
                    .rev()
                    .find(|(found, _)| found == name)
                {
                    Some((_, slot)) => *slot = value,
                    None => return Err(internal(statement.span)),
                }
            }
            StatementKind::While { condition, body } => {
                while self.truth(condition, frame)? {
                    self.charge(1, statement.span)?;
                    match self.block(body, frame) {
                        Ok(_) | Err(Flow::Continue) => {}
                        Err(Flow::Break) => break,
                        Err(other) => return Err(other),
                    }
                }
            }
            StatementKind::For { name, items, body } => {
                let Value::List(items) = self.eval(items, frame)? else {
                    return Err(internal(statement.span));
                };
                for item in items.iter() {
                    self.charge(1, statement.span)?;
                    let mark = frame.values.len();
                    frame.values.push((name.clone(), item.clone()));
                    let result = self.block(body, frame);
                    frame.values.truncate(mark);
                    match result {
                        Ok(_) | Err(Flow::Continue) => {}
                        Err(Flow::Break) => break,
                        Err(other) => return Err(other),
                    }
                }
            }
            StatementKind::Return(value) => {
                let value = match value {
                    Some(value) => self.eval(value, frame)?,
                    None => Value::Unit,
                };
                return Err(Flow::Return(value));
            }
            StatementKind::Break => return Err(Flow::Break),
            StatementKind::Continue => return Err(Flow::Continue),
            StatementKind::Expect(value) => self.expectation(value, frame)?,
            StatementKind::Expr(value) => return self.eval(value, frame),
        }
        Ok(Value::Unit)
    }

    fn expectation(&mut self, value: &Expr, frame: &mut Frame) -> Step<()> {
        if let ExprKind::Binary(op, left, right) = &value.kind
            && op.precedence() == 3
        {
            let left = self.eval(left, frame)?;
            let right = self.eval(right, frame)?;
            if matches!(
                self.operate(*op, &left, &right, value.span)?,
                Value::Bool(true)
            ) {
                return Ok(());
            }
            return Err(problem(
                "R101",
                value.span,
                format!("expected {left} {} {right}", op.symbol()),
            ));
        }
        if self.truth(value, frame)? {
            Ok(())
        } else {
            Err(problem("R101", value.span, "expected this to be true"))
        }
    }

    fn truth(&mut self, expr: &Expr, frame: &mut Frame) -> Step<bool> {
        match self.eval(expr, frame)? {
            Value::Bool(value) => Ok(value),
            _ => Err(internal(expr.span)),
        }
    }

    fn eval(&mut self, expr: &Expr, frame: &mut Frame) -> Step<Value> {
        self.charge(1, expr.span)?;
        let span = expr.span;
        Ok(match &expr.kind {
            ExprKind::Unit => Value::Unit,
            ExprKind::Bool(value) => Value::Bool(*value),
            ExprKind::Int(value) => Value::Int(*value),
            ExprKind::Float(value) => Value::Float(*value),
            ExprKind::Text(value) => Value::Text(Rc::clone(value)),
            ExprKind::Template(parts) => {
                let mut text = String::new();
                for part in parts {
                    match part {
                        TemplatePart::Literal(literal) => text.push_str(literal),
                        TemplatePart::Value(value) => {
                            let value = self.eval(value, frame)?;
                            text.push_str(&value.to_string());
                        }
                    }
                }
                self.make_text(text, span)?
            }
            ExprKind::List(items) => {
                let items = items
                    .iter()
                    .map(|item| self.eval(item, frame))
                    .collect::<Step<Vec<_>>>()?;
                Value::list(items)
            }
            ExprKind::Name(name) => self.name(name, frame, span)?,
            ExprKind::Unary(op, operand) => match (op, self.eval(operand, frame)?) {
                (UnaryOp::Not, Value::Bool(value)) => Value::Bool(!value),
                (UnaryOp::Negate, Value::Float(value)) => Value::Float(-value),
                (UnaryOp::Negate, Value::Int(value)) => {
                    Value::Int(value.checked_neg().ok_or_else(|| overflow(span))?)
                }
                _ => return Err(internal(span)),
            },
            ExprKind::Binary(BinaryOp::And, left, right) => {
                Value::Bool(self.truth(left, frame)? && self.truth(right, frame)?)
            }
            ExprKind::Binary(BinaryOp::Or, left, right) => {
                Value::Bool(self.truth(left, frame)? || self.truth(right, frame)?)
            }
            ExprKind::Binary(op, left, right) => {
                let left = self.eval(left, frame)?;
                let right = self.eval(right, frame)?;
                self.operate(*op, &left, &right, span)?
            }
            ExprKind::Call(callee, arguments) => self.call(callee, arguments, frame, span)?,
            ExprKind::Field(object, field) => {
                if let ExprKind::Name(name) = &object.kind
                    && self.is_enum(name, frame)
                {
                    return Ok(enum_value(name, field, None));
                }
                match self.eval(object, frame)? {
                    Value::Record(record) => {
                        record_field(&record, field).ok_or_else(|| internal(span))?
                    }
                    _ => return Err(internal(span)),
                }
            }
            ExprKind::Try(inner) => {
                let value = self.eval(inner, frame)?;
                match value.as_variant() {
                    Some(("Ok" | "Some", Some(payload))) => payload.clone(),
                    Some(_) => return Err(Flow::Return(value)),
                    None => return Err(internal(span)),
                }
            }
            ExprKind::If(condition, then, otherwise) => {
                if self.truth(condition, frame)? {
                    let value = self.block(then, frame)?;
                    if otherwise.is_some() {
                        value
                    } else {
                        Value::Unit
                    }
                } else {
                    match otherwise {
                        Some(otherwise) => self.eval(otherwise, frame)?,
                        None => Value::Unit,
                    }
                }
            }
            ExprKind::Match(subject, arms) => {
                let value = self.eval(subject, frame)?;
                let mark = frame.values.len();
                for arm in arms {
                    if matches(&arm.pattern, &value, &mut frame.values) {
                        let result = self.eval(&arm.body, frame);
                        frame.values.truncate(mark);
                        return result;
                    }
                    frame.values.truncate(mark);
                }
                return Err(internal(span));
            }
            ExprKind::Lambda(lambda) => Value::Function(Rc::new(FunctionValue::Closure {
                file: frame.file,
                lambda: Rc::clone(lambda),
                captured: frame.values.clone(),
                uses: Rc::clone(&frame.uses),
            })),
            ExprKind::Block(block) => self.block(block, frame)?,
        })
    }

    fn is_enum(&self, name: &str, frame: &Frame) -> bool {
        self.scopes[frame.file].enums.contains_key(name)
            && !frame.values.iter().any(|(found, _)| found == name)
    }

    fn name(&self, name: &str, frame: &Frame, span: Span) -> Step<Value> {
        if let Some((_, value)) = frame.values.iter().rev().find(|(found, _)| found == name) {
            return Ok(value.clone());
        }
        if name == "None" {
            return Ok(Value::option(None));
        }
        if self.scopes[frame.file].functions.contains_key(name) {
            return Ok(Value::Function(Rc::new(FunctionValue::Named(
                frame.file,
                name.to_owned(),
            ))));
        }
        Err(internal(span))
    }

    fn operate(&mut self, op: BinaryOp, left: &Value, right: &Value, span: Span) -> Step<Value> {
        use std::cmp::Ordering;
        let ordering = match (left, right) {
            (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
            (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
            (Value::Text(a), Value::Text(b)) => Some(a.cmp(b)),
            _ => None,
        };
        let result = match op {
            BinaryOp::Equal => Value::Bool(left.same(right)),
            BinaryOp::NotEqual => Value::Bool(!left.same(right)),
            BinaryOp::Less => Value::Bool(ordering == Some(Ordering::Less)),
            BinaryOp::Greater => Value::Bool(ordering == Some(Ordering::Greater)),
            BinaryOp::LessEqual => {
                Value::Bool(matches!(ordering, Some(Ordering::Less | Ordering::Equal)))
            }
            BinaryOp::GreaterEqual => Value::Bool(matches!(
                ordering,
                Some(Ordering::Greater | Ordering::Equal)
            )),
            _ => match (left, right) {
                (Value::Int(a), Value::Int(b)) => {
                    if *b == 0 && matches!(op, BinaryOp::Divide | BinaryOp::Remainder) {
                        return Err(problem("R102", span, "division by zero"));
                    }
                    let value = match op {
                        BinaryOp::Add => a.checked_add(*b),
                        BinaryOp::Subtract => a.checked_sub(*b),
                        BinaryOp::Multiply => a.checked_mul(*b),
                        BinaryOp::Divide => a.checked_div(*b),
                        _ => a.checked_rem(*b),
                    };
                    Value::Int(value.ok_or_else(|| overflow(span))?)
                }
                (Value::Float(a), Value::Float(b)) => Value::Float(match op {
                    BinaryOp::Add => a + b,
                    BinaryOp::Subtract => a - b,
                    BinaryOp::Multiply => a * b,
                    BinaryOp::Divide => a / b,
                    _ => a % b,
                }),
                (Value::Text(a), Value::Text(b)) => return self.make_text(format!("{a}{b}"), span),
                _ => return Err(internal(span)),
            },
        };
        Ok(result)
    }

    fn call(
        &mut self,
        callee: &Expr,
        arguments: &[Argument],
        frame: &mut Frame,
        span: Span,
    ) -> Step<Value> {
        let is_local =
            |name: &str, frame: &Frame| frame.values.iter().any(|(found, _)| found == name);
        match &callee.kind {
            ExprKind::Name(name) if !is_local(name, frame) => {
                let values = self.values(arguments, frame)?;
                if let Some((_, record)) = self.scopes[frame.file].records.get(name.as_str()) {
                    let mut given: BTreeMap<_, _> = arguments
                        .iter()
                        .filter_map(|argument| argument.name.as_deref())
                        .zip(values)
                        .collect();
                    let fields = record
                        .fields
                        .iter()
                        .filter_map(|(field, _)| {
                            Some((field.clone(), given.remove(field.as_str())?))
                        })
                        .collect();
                    return Ok(Value::Record(Rc::new(RecordValue {
                        name: name.clone(),
                        fields,
                    })));
                }
                match name.as_str() {
                    "print" => {
                        let text = values.first().map(ToString::to_string).unwrap_or_default();
                        self.charge(text.len() as u64 / 64, span)?;
                        writeln!(self.output, "{text}")
                            .map_err(|error| problem("R103", span, error.to_string()))?;
                        Ok(Value::Unit)
                    }
                    "Some" | "Ok" | "Err" => Ok(Value::variant(name, values.into_iter().next())),
                    _ => self.call_named(frame.file, name, values, span),
                }
            }
            ExprKind::Field(object, member) => {
                if let ExprKind::Name(name) = &object.kind {
                    if MODULES.contains(&name.as_str()) && !is_local(name, frame) {
                        let values = self.values(arguments, frame)?;
                        return self.module_call(name, member, &values, &frame.uses, callee.span);
                    }
                    if self.is_enum(name, frame) {
                        let payload = self.values(arguments, frame)?.into_iter().next();
                        return Ok(enum_value(name, member, payload));
                    }
                }
                let owner = self.eval(object, frame)?;
                let values = self.values(arguments, frame)?;
                if let Value::Record(record) = &owner {
                    let function = record_field(record, member).ok_or_else(|| internal(span))?;
                    return self.call_value(&function, values, span);
                }
                self.method(&owner, member, values, callee.span)
            }
            _ => {
                let function = self.eval(callee, frame)?;
                let values = self.values(arguments, frame)?;
                self.call_value(&function, values, span)
            }
        }
    }

    fn values(&mut self, arguments: &[Argument], frame: &mut Frame) -> Step<Vec<Value>> {
        arguments
            .iter()
            .map(|argument| self.eval(&argument.value, frame))
            .collect()
    }

    fn module_call(
        &mut self,
        module: &str,
        member: &str,
        values: &[Value],
        uses: &Rc<Capabilities>,
        span: Span,
    ) -> Step<Value> {
        let refuse = |refusal| refused(refusal, span);
        let texts = |result: Result<String, String>| Value::result(result.map(Value::text));
        let units = |result: Result<(), String>| Value::result(result.map(|()| Value::Unit));
        let gateway = &mut self.gateway;
        Ok(match (module, member, values) {
            ("fs", "read", [Value::Text(path)]) => {
                texts(gateway.read_file(uses, path).map_err(refuse)?)
            }
            ("fs", "list", [Value::Text(path)]) => Value::result(
                gateway
                    .list_files(uses, path)
                    .map_err(refuse)?
                    .map(|names| Value::list(names.into_iter().map(Value::text).collect())),
            ),
            ("fs", "write", [Value::Text(path), Value::Text(text)]) => {
                units(gateway.write_file(uses, path, text).map_err(refuse)?)
            }
            ("fs", "delete", [Value::Text(path)]) => {
                units(gateway.delete_file(uses, path).map_err(refuse)?)
            }
            ("http", "get", [Value::Text(address)]) => {
                texts(gateway.get(uses, address).map_err(refuse)?)
            }
            ("http", "post", [Value::Text(address), Value::Text(body)]) => {
                texts(gateway.post(uses, address, body).map_err(refuse)?)
            }
            ("env", "read", [Value::Text(name)]) => Value::option(
                gateway
                    .variable(uses, name)
                    .map_err(refuse)?
                    .map(Value::text),
            ),
            ("clock", "now", []) => Value::Int(gateway.now(uses).map_err(refuse)?),
            ("random", "int", [Value::Int(low), Value::Int(high)]) => Value::Int(
                gateway
                    .random(uses, *low, *high)
                    .map_err(refuse)?
                    .map_err(|message| problem("R104", span, message))?,
            ),
            ("json", "parse", [Value::Text(text)]) => {
                self.charge(text.len() as u64 / 16, span)?;
                Value::result(
                    serde_json::from_str(text)
                        .map(|value| Value::Json(Rc::new(value)))
                        .map_err(|error| error.to_string()),
                )
            }
            ("json", "quote", [Value::Text(text)]) => {
                self.make_text(crate::capability::quote(text), span)?
            }
            ("map", "empty", []) => Value::Map(Rc::default()),
            _ => return Err(internal(span)),
        })
    }

    fn method(
        &mut self,
        owner: &Value,
        name: &str,
        arguments: Vec<Value>,
        span: Span,
    ) -> Step<Value> {
        match (owner, name, arguments.as_slice()) {
            (Value::List(items), _, _) => self.list_method(items, name, arguments, span),
            (Value::Text(text), _, _) => self.text_method(text, name, &arguments, span),
            (Value::Map(entries), "len", []) => Ok(Value::Int(entries.len() as i64)),
            (Value::Map(entries), "get", [Value::Text(key)]) => {
                Ok(Value::option(entries.get(key.as_ref()).cloned()))
            }
            (Value::Map(entries), "set", [Value::Text(key), value]) => {
                self.charge(entries.len() as u64 / 8, span)?;
                let mut entries = entries.as_ref().clone();
                entries.insert(key.to_string(), value.clone());
                Ok(Value::Map(Rc::new(entries)))
            }
            (Value::Map(entries), "remove", [Value::Text(key)]) => {
                self.charge(entries.len() as u64 / 8, span)?;
                let mut entries = entries.as_ref().clone();
                entries.remove(key.as_ref());
                Ok(Value::Map(Rc::new(entries)))
            }
            (Value::Map(entries), "keys", []) => {
                let keys = entries.keys().cloned().map(Value::text).collect();
                self.make_list(keys, span)
            }
            (Value::Map(entries), "values", []) => {
                self.make_list(entries.values().cloned().collect(), span)
            }
            (Value::Int(value), "to_text", []) => Ok(Value::text(value.to_string())),
            (Value::Int(value), "to_float", []) => Ok(Value::Float(*value as f64)),
            (Value::Float(_), "to_text", []) => Ok(Value::text(owner.to_string())),
            (Value::Float(value), "round", []) => {
                let rounded = value.round();
                if rounded >= i64::MIN as f64 && rounded < i64::MAX as f64 {
                    Ok(Value::Int(rounded as i64))
                } else {
                    Err(overflow(span))
                }
            }
            (Value::Json(json), _, _) => self.json_method(json, name, &arguments, span),
            (Value::Variant(variant), _, _) => {
                self.variant_method(owner, variant, name, arguments, span)
            }
            _ => Err(internal(span)),
        }
    }

    fn variant_method(
        &mut self,
        owner: &Value,
        variant: &VariantValue,
        name: &str,
        arguments: Vec<Value>,
        span: Span,
    ) -> Step<Value> {
        let good = matches!(variant.variant.as_str(), "Some" | "Ok");
        let payload = variant.payload.clone();
        let argument = arguments.into_iter().next();
        Ok(match (name, argument) {
            ("is_some" | "is_ok", None) => Value::Bool(good),
            ("is_none" | "is_err", None) => Value::Bool(!good),
            ("unwrap_or", Some(fallback)) => payload.filter(|_| good).unwrap_or(fallback),
            ("ok", None) => Value::option(payload.filter(|_| good)),
            ("ok_or", Some(error)) => match payload {
                Some(value) => Value::variant("Ok", Some(value)),
                None => Value::variant("Err", Some(error)),
            },
            ("map_err", Some(change)) => match payload.filter(|_| !good) {
                Some(error) => {
                    let changed = self.call_value(&change, vec![error], span)?;
                    Value::variant("Err", Some(changed))
                }
                None => owner.clone(),
            },
            _ => return Err(internal(span)),
        })
    }

    fn list_method(
        &mut self,
        items: &Rc<Vec<Value>>,
        name: &str,
        arguments: Vec<Value>,
        span: Span,
    ) -> Step<Value> {
        match (name, arguments.as_slice()) {
            ("len", []) => Ok(Value::Int(items.len() as i64)),
            ("get", [Value::Int(index)]) => Ok(Value::option(
                usize::try_from(*index)
                    .ok()
                    .and_then(|index| items.get(index).cloned()),
            )),
            ("push", [value]) => {
                let mut items = items.as_ref().clone();
                items.push(value.clone());
                self.make_list(items, span)
            }
            ("concat", [Value::List(other)]) => {
                let mut items = items.as_ref().clone();
                items.extend(other.iter().cloned());
                self.make_list(items, span)
            }
            ("contains", [value]) => {
                self.charge(items.len() as u64, span)?;
                Ok(Value::Bool(items.iter().any(|item| item.same(value))))
            }
            ("join", [Value::Text(separator)]) => {
                let texts: Vec<_> = items.iter().map(ToString::to_string).collect();
                self.make_text(texts.join(separator), span)
            }
            ("map", [change]) => {
                let mut changed = Vec::with_capacity(items.len());
                for item in items.iter() {
                    changed.push(self.call_value(change, vec![item.clone()], span)?);
                }
                Ok(Value::list(changed))
            }
            ("filter", [keep]) => {
                let mut kept = Vec::new();
                for item in items.iter() {
                    if matches!(
                        self.call_value(keep, vec![item.clone()], span)?,
                        Value::Bool(true)
                    ) {
                        kept.push(item.clone());
                    }
                }
                Ok(Value::list(kept))
            }
            ("fold", [start, combine]) => {
                let mut total = start.clone();
                for item in items.iter() {
                    total = self.call_value(combine, vec![total, item.clone()], span)?;
                }
                Ok(total)
            }
            ("sort", []) => {
                self.charge(items.len() as u64, span)?;
                let mut items = items.as_ref().clone();
                items.sort_by(|a, b| match (a, b) {
                    (Value::Int(a), Value::Int(b)) => a.cmp(b),
                    (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
                    (Value::Text(a), Value::Text(b)) => a.cmp(b),
                    _ => std::cmp::Ordering::Equal,
                });
                Ok(Value::list(items))
            }
            ("reverse", []) => {
                let items = items.iter().rev().cloned().collect();
                self.make_list(items, span)
            }
            ("slice", [Value::Int(start), Value::Int(end)]) => {
                let (start, end) = bounds(*start, *end, items.len());
                self.make_list(items[start..end].to_vec(), span)
            }
            _ => Err(internal(span)),
        }
    }

    fn text_method(
        &mut self,
        text: &str,
        name: &str,
        arguments: &[Value],
        span: Span,
    ) -> Step<Value> {
        self.charge(text.len() as u64 / 64, span)?;
        let pieces = |parts: Vec<&str>| parts.into_iter().map(Value::text).collect::<Vec<Value>>();
        match (name, arguments) {
            ("len", []) => Ok(Value::Int(text.chars().count() as i64)),
            ("split", [Value::Text(separator)]) => {
                if separator.is_empty() {
                    return Err(problem("R105", span, "`split` needs a separator"));
                }
                self.make_list(pieces(text.split(separator.as_ref()).collect()), span)
            }
            ("lines", []) => self.make_list(pieces(text.lines().collect()), span),
            ("trim", []) => Ok(Value::text(text.trim())),
            ("upper", []) => self.make_text(text.to_uppercase(), span),
            ("lower", []) => self.make_text(text.to_lowercase(), span),
            ("contains", [Value::Text(part)]) => Ok(Value::Bool(text.contains(part.as_ref()))),
            ("starts_with", [Value::Text(part)]) => {
                Ok(Value::Bool(text.starts_with(part.as_ref())))
            }
            ("ends_with", [Value::Text(part)]) => Ok(Value::Bool(text.ends_with(part.as_ref()))),
            ("replace", [Value::Text(old), Value::Text(new)]) => {
                if old.is_empty() {
                    return Err(problem("R105", span, "`replace` needs text to look for"));
                }
                let count = text.matches(old.as_ref()).count();
                if text.len() + count.saturating_mul(new.len()) > 2 * MAX_TEXT_BYTES {
                    return Err(fault(
                        FaultKind::Budget,
                        Diagnostic::new("B102", span, "this text grew past 16 MB"),
                    ));
                }
                self.make_text(text.replace(old.as_ref(), new), span)
            }
            ("slice", [Value::Int(start), Value::Int(end)]) => {
                let (start, end) = bounds(*start, *end, text.chars().count());
                let part: String = text.chars().skip(start).take(end - start).collect();
                self.make_text(part, span)
            }
            ("parse_int", []) => Ok(Value::option(text.trim().parse().ok().map(Value::Int))),
            ("parse_float", []) => Ok(Value::option(text.trim().parse().ok().map(Value::Float))),
            _ => Err(internal(span)),
        }
    }

    fn json_method(
        &mut self,
        json: &serde_json::Value,
        name: &str,
        arguments: &[Value],
        span: Span,
    ) -> Step<Value> {
        let wrap = |value: &serde_json::Value| Value::Json(Rc::new(value.clone()));
        match (name, arguments) {
            ("get", [Value::Text(key)]) => Ok(Value::option(json.get(key.as_ref()).map(wrap))),
            ("items", []) => {
                let items = json
                    .as_array()
                    .map(|items| items.iter().map(wrap).collect())
                    .unwrap_or_default();
                self.make_list(items, span)
            }
            ("as_text", []) => Ok(Value::option(json.as_str().map(Value::text))),
            ("as_int", []) => Ok(Value::option(json.as_i64().map(Value::Int))),
            ("as_float", []) => Ok(Value::option(json.as_f64().map(Value::Float))),
            ("as_bool", []) => Ok(Value::option(json.as_bool().map(Value::Bool))),
            ("to_text", []) => self.make_text(json.to_string(), span),
            _ => Err(internal(span)),
        }
    }
}

fn bounds(start: i64, end: i64, length: usize) -> (usize, usize) {
    let clamp = |value: i64| usize::try_from(value).unwrap_or(0).min(length);
    let start = clamp(start);
    (start, clamp(end).max(start))
}

fn enum_value(name: &str, variant: &str, payload: Option<Value>) -> Value {
    Value::Variant(Rc::new(VariantValue {
        enum_name: Some(name.to_owned()),
        variant: variant.to_owned(),
        payload,
    }))
}

fn record_field(record: &RecordValue, field: &str) -> Option<Value> {
    record
        .fields
        .iter()
        .find(|(name, _)| name == field)
        .map(|(_, value)| value.clone())
}

fn matches(pattern: &Pattern, value: &Value, values: &mut Vec<(String, Value)>) -> bool {
    match (&pattern.kind, value) {
        (PatternKind::Wildcard, _) => true,
        (PatternKind::Bind(name), _) => {
            values.push((name.clone(), value.clone()));
            true
        }
        (PatternKind::Bool(wanted), Value::Bool(found)) => wanted == found,
        (PatternKind::Int(wanted), Value::Int(found)) => wanted == found,
        (PatternKind::Text(wanted), Value::Text(found)) => wanted.as_str() == found.as_ref(),
        (
            PatternKind::Variant {
                variant, payload, ..
            },
            Value::Variant(found),
        ) => {
            *variant == found.variant
                && match (payload, &found.payload) {
                    (Some(inner), Some(value)) => matches(inner, value, values),
                    (None, _) => true,
                    _ => false,
                }
        }
        _ => false,
    }
}

fn fault(kind: FaultKind, detail: Diagnostic) -> Flow {
    Flow::Fault(Box::new(Fault { kind, detail }))
}

fn problem(code: &'static str, span: Span, message: impl Into<String>) -> Flow {
    fault(FaultKind::Program, Diagnostic::new(code, span, message))
}

fn overflow(span: Span) -> Flow {
    problem("R106", span, "this number does not fit in an Int")
}

fn internal(span: Span) -> Flow {
    problem(
        "R999",
        span,
        "the interpreter reached a state the checker should have ruled out",
    )
}

fn refused(refusal: Refusal, span: Span) -> Flow {
    let detail = match refusal {
        Refusal::Denied { wanted, by } => Diagnostic::new(
            "P201",
            span,
            format!("blocked `{wanted}`: it is not in {by}"),
        ),
        Refusal::Unrecorded(error) => Diagnostic::new(
            "P202",
            span,
            format!("stopped because the run log could not be written: {error}"),
        ),
    };
    fault(FaultKind::Permission, detail)
}

fn into_fault(flow: Flow) -> Box<Fault> {
    match flow {
        Flow::Fault(fault) => fault,
        _ => Box::new(Fault {
            kind: FaultKind::Program,
            detail: Diagnostic::new("R999", Span::default(), "control flow escaped its function"),
        }),
    }
}
