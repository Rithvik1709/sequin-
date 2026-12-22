use crate::ast::*;
use crate::capability::{ACTIONS, Capabilities, Capability};
use crate::diagnostic::{Diagnostic, Span};
use crate::lexer::{TemplatePiece, Token, TokenKind, lex};
use std::rc::Rc;

const MAX_DEPTH: u32 = 120;

type Parsed<T> = Result<T, Diagnostic>;

pub fn parse(source: &str) -> Parsed<Program> {
    if source.len() > crate::MAX_SOURCE_BYTES {
        return Err(
            Diagnostic::new("S100", Span::default(), "this file is too large")
                .fix("split it into files under 512 KB"),
        );
    }
    Parser::new(lex(source)?).program()
}

struct Parser {
    tokens: Vec<Token>,
    position: usize,
    nesting: u32,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            position: 0,
            nesting: 0,
        }
    }

    fn kind(&self) -> &TokenKind {
        &self.tokens[self.position].kind
    }

    fn span(&self) -> Span {
        self.tokens[self.position].span
    }

    fn advance(&mut self) -> TokenKind {
        let kind = self.kind().clone();
        if self.position + 1 < self.tokens.len() {
            self.position += 1;
        }
        kind
    }

    fn at_symbol(&self, symbol: &str) -> bool {
        matches!(self.kind(), TokenKind::Symbol(found) if *found == symbol)
    }

    fn at_keyword(&self, keyword: &str) -> bool {
        matches!(self.kind(), TokenKind::Keyword(found) if *found == keyword)
    }

    fn eat_symbol(&mut self, symbol: &str) -> bool {
        let found = self.at_symbol(symbol);
        if found {
            self.advance();
        }
        found
    }

    fn eat_keyword(&mut self, keyword: &str) -> bool {
        let found = self.at_keyword(keyword);
        if found {
            self.advance();
        }
        found
    }

    fn expect_symbol(&mut self, symbol: &'static str) -> Parsed<()> {
        if self.eat_symbol(symbol) {
            Ok(())
        } else {
            Err(self.unexpected(&format!("`{symbol}`")))
        }
    }

    fn skip_newlines(&mut self) {
        while matches!(self.kind(), TokenKind::Newline { .. }) {
            self.advance();
        }
    }

    fn after_newlines(&self) -> usize {
        self.tokens[self.position..]
            .iter()
            .position(|token| !matches!(token.kind, TokenKind::Newline { .. }))
            .map_or(self.position, |offset| self.position + offset)
    }

    fn continue_on_next_line(&mut self, wanted: &TokenKind) {
        let next = self.after_newlines();
        if self.tokens[next].kind == *wanted {
            self.position = next;
        }
    }

    fn unexpected(&self, wanted: &str) -> Diagnostic {
        let found = describe(self.kind());
        let error = Diagnostic::new(
            "S101",
            self.span(),
            format!("expected {wanted}, found {found}"),
        );
        let hint = match self.kind() {
            TokenKind::Name(word) => foreign_word(word),
            TokenKind::Comment(_) => Some("put comments on their own line above a statement"),
            TokenKind::Symbol("|") => Some("write small functions as `fn(x) { x + 1 }`"),
            _ => None,
        };
        match hint {
            Some(hint) => error.fix(hint),
            None => error,
        }
    }

    fn name(&mut self, role: &str) -> Parsed<String> {
        match self.kind() {
            TokenKind::Name(_) => match self.advance() {
                TokenKind::Name(name) => Ok(name),
                _ => unreachable!(),
            },
            _ => Err(self.unexpected(role)),
        }
    }

    fn binding(&mut self, role: &str) -> Parsed<String> {
        if self.eat_keyword("_") {
            Ok("_".to_owned())
        } else {
            self.name(role)
        }
    }

    fn enter(&mut self) -> Parsed<()> {
        self.nesting += 1;
        if self.nesting > MAX_DEPTH {
            Err(too_deep(self.span()))
        } else {
            Ok(())
        }
    }

    fn leave(&mut self) {
        self.nesting -= 1;
    }

    fn lead(&mut self) -> Lead {
        let mut lead = Lead::default();
        loop {
            match self.kind().clone() {
                TokenKind::Newline { blank } => {
                    lead.gap |= blank && lead.comments.is_empty();
                    self.advance();
                }
                TokenKind::Comment(text) => {
                    lead.comments.push(text);
                    self.advance();
                }
                _ => return lead,
            }
        }
    }

    fn end_of_statement(&mut self) -> Parsed<()> {
        match self.kind() {
            TokenKind::Newline { .. } | TokenKind::End => Ok(()),
            TokenKind::Symbol("}") => Ok(()),
            _ => Err(self.unexpected("a line break")),
        }
    }

    fn program(mut self) -> Parsed<Program> {
        let mut items = Vec::new();
        loop {
            let lead = self.lead();
            if matches!(self.kind(), TokenKind::End) {
                return Ok(Program {
                    items,
                    trailing_comments: lead.comments,
                });
            }
            let span = self.span();
            let kind = self.item()?;
            if matches!(kind, ItemKind::Import(_))
                && items
                    .iter()
                    .any(|item: &Item| !matches!(item.kind, ItemKind::Import(_)))
            {
                return Err(Diagnostic::new(
                    "S105",
                    span,
                    "imports go at the top of the file, before anything else",
                ));
            }
            self.end_of_statement()?;
            items.push(Item { lead, span, kind });
        }
    }

    fn item(&mut self) -> Parsed<ItemKind> {
        match self.kind() {
            TokenKind::Keyword("import") => {
                self.advance();
                self.import()
            }
            TokenKind::Keyword("fn") => {
                self.advance();
                self.function()
            }
            TokenKind::Keyword("record") => {
                self.advance();
                self.record()
            }
            TokenKind::Keyword("enum") => {
                self.advance();
                self.enumeration()
            }
            TokenKind::Keyword("test") => {
                self.advance();
                match self.advance() {
                    TokenKind::Text(name) => Ok(ItemKind::Test(Test {
                        name,
                        body: self.block()?,
                    })),
                    _ => Err(self.unexpected("the test name in double quotes")),
                }
            }
            _ => Err(self
                .unexpected("a declaration")
                .options(["import", "fn", "record", "enum", "test"])),
        }
    }

    fn import(&mut self) -> Parsed<ItemKind> {
        let shape = "write `import { name } from \"file.sqn\"`";
        if !self.eat_symbol("{") {
            return Err(self.unexpected("`{` and the names to import").fix(shape));
        }
        let mut names: Vec<(String, Span)> = Vec::new();
        loop {
            self.skip_newlines();
            if !names.is_empty() && self.eat_symbol("}") {
                break;
            }
            let span = self.span();
            let name = self.name("a name to import")?;
            if names.iter().any(|(known, _)| *known == name) {
                return Err(Diagnostic::new(
                    "S102",
                    span,
                    format!("`{name}` appears twice"),
                ));
            }
            names.push((name, span));
            if !self.eat_symbol(",")
                && !self.at_symbol("}")
                && !matches!(self.kind(), TokenKind::Newline { .. })
            {
                return Err(self.unexpected("`,` or `}`").fix(shape));
            }
        }
        if !matches!(self.kind(), TokenKind::Name(word) if word == "from") {
            return Err(self.unexpected("`from`").fix(shape));
        }
        self.advance();
        let path_span = self.span();
        let TokenKind::Text(path) = self.kind().clone() else {
            return Err(self.unexpected("a file path in double quotes").fix(shape));
        };
        self.advance();
        Ok(ItemKind::Import(Import {
            names,
            path,
            path_span,
        }))
    }

    fn function(&mut self) -> Parsed<ItemKind> {
        let name = self.name("a function name")?;
        self.expect_symbol("(")?;
        let params = self.params(true)?;
        let result = if self.eat_symbol("->") {
            Some(self.type_expr()?)
        } else {
            None
        };
        let uses = self.uses()?;
        let body = self.block()?;
        Ok(ItemKind::Function(Rc::new(Function {
            name,
            params,
            result,
            uses,
            body,
        })))
    }

    fn params(&mut self, annotated: bool) -> Parsed<Vec<Param>> {
        let mut params: Vec<Param> = Vec::new();
        while !self.eat_symbol(")") {
            let span = self.span();
            let name = self.binding("a parameter name")?;
            if name != "_" && params.iter().any(|param| param.name == name) {
                return Err(Diagnostic::new(
                    "S102",
                    span,
                    format!("parameter `{name}` appears twice"),
                ));
            }
            let annotation = if self.eat_symbol(":") {
                Some(self.type_expr()?)
            } else if annotated {
                return Err(self
                    .unexpected("`:` and a type")
                    .fix(format!("write `{name}: Text` or another type")));
            } else {
                None
            };
            params.push(Param {
                name,
                annotation,
                span,
            });
            if !self.eat_symbol(",") && !self.at_symbol(")") {
                return Err(self.unexpected("`,` or `)`"));
            }
        }
        Ok(params)
    }

    fn uses(&mut self) -> Parsed<Capabilities> {
        let mut uses = Capabilities::new();
        self.continue_on_next_line(&TokenKind::Keyword("uses"));
        if !self.eat_keyword("uses") {
            return Ok(uses);
        }
        loop {
            self.skip_newlines();
            let span = self.span();
            let family = self.name("a permission")?;
            self.expect_symbol(".")?;
            let action = format!("{family}.{}", self.name("a permission")?);
            let scope = if self.eat_symbol("(") {
                let TokenKind::Text(scope) = self.kind().clone() else {
                    return Err(self.unexpected("a target in double quotes"));
                };
                self.advance();
                self.expect_symbol(")")?;
                Some(scope)
            } else {
                None
            };
            let capability = Capability::new(&action, scope.as_deref())
                .map_err(|message| Diagnostic::new("P100", span, message).options(ACTIONS))?;
            uses.insert(capability);
            if !self.eat_symbol(",") {
                return Ok(uses);
            }
        }
    }

    fn record(&mut self) -> Parsed<ItemKind> {
        let name = self.name("a record name")?;
        let fields = self.members(|parser| {
            parser.expect_symbol(":")?;
            parser.type_expr()
        })?;
        Ok(ItemKind::Record(Record { name, fields }))
    }

    fn enumeration(&mut self) -> Parsed<ItemKind> {
        let name = self.name("an enum name")?;
        let variants = self.members(|parser| {
            if !parser.eat_symbol("(") {
                return Ok(None);
            }
            let payload = parser.type_expr()?;
            if parser.at_symbol(",") {
                return Err(parser
                    .unexpected("`)`")
                    .fix("a variant holds one value; use a record to hold several"));
            }
            parser.expect_symbol(")")?;
            Ok(Some(payload))
        })?;
        Ok(ItemKind::Enum(Enum { name, variants }))
    }

    fn members<T>(&mut self, tail: impl Fn(&mut Self) -> Parsed<T>) -> Parsed<Vec<(String, T)>> {
        self.expect_symbol("{")?;
        let mut members: Vec<(String, T)> = Vec::new();
        loop {
            self.skip_newlines();
            if self.eat_symbol("}") {
                return Ok(members);
            }
            let span = self.span();
            let name = self.name("a name")?;
            if members.iter().any(|(existing, _)| *existing == name) {
                return Err(Diagnostic::new(
                    "S102",
                    span,
                    format!("`{name}` appears twice"),
                ));
            }
            let value = tail(self)?;
            members.push((name, value));
            if !self.eat_symbol(",")
                && !self.at_symbol("}")
                && !matches!(self.kind(), TokenKind::Newline { .. })
            {
                return Err(self.unexpected("`,`, a line break or `}`"));
            }
        }
    }

    fn type_expr(&mut self) -> Parsed<TypeExpr> {
        self.enter()?;
        let span = self.span();
        let kind = if self.eat_keyword("fn") {
            self.expect_symbol("(")?;
            let mut params = Vec::new();
            while !self.eat_symbol(")") {
                params.push(self.type_expr()?);
                if !self.eat_symbol(",") && !self.at_symbol(")") {
                    return Err(self.unexpected("`,` or `)`"));
                }
            }
            self.expect_symbol("->")?;
            let result = self.type_expr()?;
            let uses = if self.at_keyword("uses") {
                self.uses()?
            } else {
                Capabilities::new()
            };
            TypeExprKind::Function(params, Box::new(result), uses)
        } else {
            let name = self.name("a type")?;
            let mut arguments = Vec::new();
            if self.eat_symbol("<") {
                while !self.eat_symbol(">") {
                    arguments.push(self.type_expr()?);
                    if !self.eat_symbol(",") && !self.at_symbol(">") {
                        return Err(self.unexpected("`,` or `>`"));
                    }
                }
            }
            TypeExprKind::Named(name, arguments)
        };
        self.leave();
        Ok(TypeExpr { span, kind })
    }

    fn block(&mut self) -> Parsed<Block> {
        self.enter()?;
        self.expect_symbol("{")?;
        let mut statements = Vec::new();
        loop {
            let mut lead = self.lead();
            if self.eat_symbol("}") {
                self.leave();
                return Ok(Block {
                    statements,
                    trailing_comments: lead.comments,
                });
            }
            lead.gap &= !statements.is_empty();
            let span = self.span();
            let kind = self.statement()?;
            self.end_of_statement()?;
            statements.push(Statement { lead, span, kind });
        }
    }

    fn statement(&mut self) -> Parsed<StatementKind> {
        let TokenKind::Keyword(keyword) = *self.kind() else {
            return self.expression_statement();
        };
        match keyword {
            "let" | "var" => {
                self.advance();
                let name = self.binding("a variable name")?;
                let annotation = if self.eat_symbol(":") {
                    Some(self.type_expr()?)
                } else {
                    None
                };
                self.expect_symbol("=")?;
                self.skip_newlines();
                Ok(StatementKind::Let {
                    name,
                    mutable: keyword == "var",
                    annotation,
                    value: self.expression()?,
                })
            }
            "while" => {
                self.advance();
                Ok(StatementKind::While {
                    condition: self.expression()?,
                    body: self.block()?,
                })
            }
            "for" => {
                self.advance();
                let name = self.binding("a loop variable")?;
                if !self.eat_keyword("in") {
                    return Err(self.unexpected("`in`"));
                }
                Ok(StatementKind::For {
                    name,
                    items: self.expression()?,
                    body: self.block()?,
                })
            }
            "return" => {
                self.advance();
                let bare = matches!(
                    self.kind(),
                    TokenKind::Newline { .. } | TokenKind::Symbol("}")
                );
                Ok(StatementKind::Return(if bare {
                    None
                } else {
                    Some(self.expression()?)
                }))
            }
            "break" => {
                self.advance();
                Ok(StatementKind::Break)
            }
            "continue" => {
                self.advance();
                Ok(StatementKind::Continue)
            }
            "expect" => {
                self.advance();
                Ok(StatementKind::Expect(self.expression()?))
            }
            _ => self.expression_statement(),
        }
    }

    fn expression_statement(&mut self) -> Parsed<StatementKind> {
        let value = self.expression()?;
        if !self.at_symbol("=") {
            return Ok(StatementKind::Expr(value));
        }
        let ExprKind::Name(name) = value.kind else {
            return Err(self
                .unexpected("a line break")
                .fix("records, lists and maps cannot be changed in place; build a new value"));
        };
        self.advance();
        self.skip_newlines();
        Ok(StatementKind::Assign {
            name,
            value: self.expression()?,
        })
    }

    fn expression(&mut self) -> Parsed<Expr> {
        self.enter()?;
        let expr = self.binary(1)?;
        self.leave();
        Ok(expr)
    }

    fn binary(&mut self, minimum: u8) -> Parsed<Expr> {
        let mut left = self.unary()?;
        loop {
            let TokenKind::Symbol(symbol) = *self.kind() else {
                return Ok(left);
            };
            let Some(op) = BinaryOp::from_symbol(symbol).filter(|op| op.precedence() >= minimum)
            else {
                return Ok(left);
            };
            let span = self.span();
            self.advance();
            self.skip_newlines();
            let right = self.binary(op.precedence() + 1)?;
            if op.precedence() == 3
                && matches!(self.kind(), TokenKind::Symbol(next) if BinaryOp::from_symbol(next).is_some_and(|next| next.precedence() == 3))
            {
                return Err(self
                    .unexpected("the end of the comparison")
                    .fix("join comparisons with `&&`"));
            }
            let depth = left.depth.max(right.depth);
            left = node(
                span,
                depth,
                ExprKind::Binary(op, Box::new(left), Box::new(right)),
            )?;
        }
    }

    fn unary(&mut self) -> Parsed<Expr> {
        let span = self.span();
        let op = match self.kind() {
            TokenKind::Symbol("-") => UnaryOp::Negate,
            TokenKind::Symbol("!") => UnaryOp::Not,
            _ => return self.postfix(),
        };
        self.advance();
        self.enter()?;
        let operand = self.unary()?;
        self.leave();
        let depth = operand.depth;
        node(span, depth, ExprKind::Unary(op, Box::new(operand)))
    }

    fn postfix(&mut self) -> Parsed<Expr> {
        let mut expr = self.primary()?;
        loop {
            self.continue_on_next_line(&TokenKind::Symbol("."));
            let span = self.span();
            if self.eat_symbol(".") {
                let field = self.name("a field or method name")?;
                let depth = expr.depth;
                expr = node(span, depth, ExprKind::Field(Box::new(expr), field))?;
            } else if self.eat_symbol("?") {
                let depth = expr.depth;
                expr = node(span, depth, ExprKind::Try(Box::new(expr)))?;
            } else if self.eat_symbol("(") {
                let arguments = self.arguments()?;
                let depth = arguments
                    .iter()
                    .map(|argument| argument.value.depth)
                    .fold(expr.depth, u32::max);
                let span = expr.span;
                expr = node(span, depth, ExprKind::Call(Box::new(expr), arguments))?;
            } else if self.at_symbol("[") {
                return Err(self
                    .unexpected("the end of the expression")
                    .fix("use `.get(index)`, which returns an Option"));
            } else {
                return Ok(expr);
            }
        }
    }

    fn arguments(&mut self) -> Parsed<Vec<Argument>> {
        let mut arguments = Vec::new();
        while !self.eat_symbol(")") {
            let named = matches!(self.kind(), TokenKind::Name(_))
                && matches!(
                    self.tokens.get(self.position + 1).map(|token| &token.kind),
                    Some(TokenKind::Symbol(":"))
                );
            let name = if named {
                let name = self.name("an argument name")?;
                self.expect_symbol(":")?;
                Some(name)
            } else {
                None
            };
            arguments.push(Argument {
                name,
                value: self.expression()?,
            });
            if !self.eat_symbol(",") && !self.at_symbol(")") {
                return Err(self.unexpected("`,` or `)`"));
            }
        }
        Ok(arguments)
    }

    fn primary(&mut self) -> Parsed<Expr> {
        let span = self.span();
        let simple = |kind| node(span, 0, kind);
        match self.kind().clone() {
            TokenKind::Int(value) => {
                self.advance();
                simple(ExprKind::Int(value))
            }
            TokenKind::Float(value) => {
                self.advance();
                simple(ExprKind::Float(value))
            }
            TokenKind::Text(value) => {
                self.advance();
                simple(ExprKind::Text(value.into()))
            }
            TokenKind::Name(name) => {
                self.advance();
                simple(ExprKind::Name(name))
            }
            TokenKind::Keyword("true") => {
                self.advance();
                simple(ExprKind::Bool(true))
            }
            TokenKind::Keyword("false") => {
                self.advance();
                simple(ExprKind::Bool(false))
            }
            TokenKind::Template(pieces) => {
                self.advance();
                self.template(span, pieces)
            }
            TokenKind::Symbol("(") => {
                self.advance();
                if self.eat_symbol(")") {
                    return simple(ExprKind::Unit);
                }
                let inner = self.expression()?;
                self.expect_symbol(")")?;
                Ok(inner)
            }
            TokenKind::Symbol("[") => {
                self.advance();
                let mut items = Vec::new();
                while !self.eat_symbol("]") {
                    items.push(self.expression()?);
                    if !self.eat_symbol(",") && !self.at_symbol("]") {
                        return Err(self.unexpected("`,` or `]`"));
                    }
                }
                let depth = items.iter().map(|item| item.depth).max().unwrap_or(0);
                node(span, depth, ExprKind::List(items))
            }
            TokenKind::Symbol("{") => simple(ExprKind::Block(self.block()?)),
            TokenKind::Keyword("fn") => {
                self.advance();
                self.expect_symbol("(")?;
                let params = self.params(false)?;
                let body = self.block()?;
                simple(ExprKind::Lambda(Rc::new(Lambda { params, body })))
            }
            TokenKind::Keyword("if") => self.conditional(),
            TokenKind::Keyword("match") => self.matching(),
            _ => Err(self.unexpected("a value")),
        }
    }

    fn template(&mut self, span: Span, pieces: Vec<TemplatePiece>) -> Parsed<Expr> {
        let mut parts = Vec::new();
        let mut depth = 0;
        for piece in pieces {
            match piece {
                TemplatePiece::Literal(text) => parts.push(TemplatePart::Literal(text)),
                TemplatePiece::Code(tokens) => {
                    let mut inner = Parser::new(tokens);
                    inner.nesting = self.nesting;
                    let value = inner.expression()?;
                    if !matches!(inner.kind(), TokenKind::End) {
                        return Err(inner.unexpected("`}`"));
                    }
                    depth = depth.max(value.depth);
                    parts.push(TemplatePart::Value(value));
                }
            }
        }
        node(span, depth, ExprKind::Template(parts))
    }

    fn conditional(&mut self) -> Parsed<Expr> {
        self.enter()?;
        let span = self.span();
        self.advance();
        let condition = self.expression()?;
        let then = self.block()?;
        self.continue_on_next_line(&TokenKind::Keyword("else"));
        let otherwise = if self.eat_keyword("else") {
            let branch = if self.at_keyword("if") {
                self.conditional()?
            } else if self.at_symbol("{") {
                node(self.span(), 0, ExprKind::Block(self.block()?))?
            } else {
                return Err(self.unexpected("`{` or `if`"));
            };
            Some(Box::new(branch))
        } else {
            None
        };
        self.leave();
        let depth = otherwise
            .as_ref()
            .map_or(condition.depth, |branch| branch.depth.max(condition.depth));
        node(
            span,
            depth,
            ExprKind::If(Box::new(condition), then, otherwise),
        )
    }

    fn matching(&mut self) -> Parsed<Expr> {
        let span = self.span();
        self.advance();
        let subject = self.expression()?;
        self.expect_symbol("{")?;
        let mut arms = Vec::new();
        loop {
            self.skip_newlines();
            if self.eat_symbol("}") {
                break;
            }
            let pattern = self.pattern()?;
            self.expect_symbol("=>")?;
            self.skip_newlines();
            let body = self.expression()?;
            arms.push(Arm { pattern, body });
            if !self.eat_symbol(",") {
                self.end_of_statement()?;
            }
        }
        let depth = arms
            .iter()
            .map(|arm| arm.body.depth)
            .fold(subject.depth, u32::max);
        node(span, depth, ExprKind::Match(Box::new(subject), arms))
    }

    fn pattern(&mut self) -> Parsed<Pattern> {
        self.enter()?;
        let span = self.span();
        let kind = match self.kind().clone() {
            TokenKind::Keyword("_") => {
                self.advance();
                PatternKind::Wildcard
            }
            TokenKind::Keyword("true") => {
                self.advance();
                PatternKind::Bool(true)
            }
            TokenKind::Keyword("false") => {
                self.advance();
                PatternKind::Bool(false)
            }
            TokenKind::Int(value) => {
                self.advance();
                PatternKind::Int(value)
            }
            TokenKind::Symbol("-") => {
                self.advance();
                let TokenKind::Int(value) = *self.kind() else {
                    return Err(self.unexpected("a whole number"));
                };
                self.advance();
                PatternKind::Int(-value)
            }
            TokenKind::Text(value) => {
                self.advance();
                PatternKind::Text(value)
            }
            TokenKind::Name(first) => {
                self.advance();
                let (enum_name, variant) = if self.eat_symbol(".") {
                    (Some(first), self.name("a variant name")?)
                } else {
                    (None, first)
                };
                let payload = if self.eat_symbol("(") {
                    let inner = self.pattern()?;
                    self.expect_symbol(")")?;
                    Some(Box::new(inner))
                } else {
                    None
                };
                let builtin = matches!(variant.as_str(), "Some" | "None" | "Ok" | "Err");
                if enum_name.is_none() && payload.is_none() && !builtin {
                    PatternKind::Bind(variant)
                } else {
                    PatternKind::Variant {
                        enum_name,
                        variant,
                        payload,
                    }
                }
            }
            _ => return Err(self.unexpected("a pattern")),
        };
        self.leave();
        Ok(Pattern { span, kind })
    }
}

fn node(span: Span, children: u32, kind: ExprKind) -> Parsed<Expr> {
    let depth = children + 1;
    if depth > MAX_DEPTH {
        return Err(too_deep(span));
    }
    Ok(Expr { span, depth, kind })
}

fn too_deep(span: Span) -> Diagnostic {
    Diagnostic::new("S103", span, "this code is nested too deeply")
        .fix("move part of it into a `let` or a separate function")
}

fn describe(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Int(value) => format!("`{value}`"),
        TokenKind::Float(value) => format!("`{value}`"),
        TokenKind::Text(_) | TokenKind::Template(_) => "text".to_owned(),
        TokenKind::Name(name) => format!("`{name}`"),
        TokenKind::Keyword(word) => format!("`{word}`"),
        TokenKind::Symbol(symbol) => format!("`{symbol}`"),
        TokenKind::Comment(_) => "a comment".to_owned(),
        TokenKind::Newline { .. } => "a line break".to_owned(),
        TokenKind::End => "the end".to_owned(),
    }
}

fn foreign_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "def" | "func" | "function" => "declare functions with `fn`",
        "const" | "mut" => "use `let` for fixed values and `var` for changing ones",
        "elif" => "write `else if`",
        "and" => "write `&&`",
        "or" => "write `||`",
        "not" => "write `!`",
        "class" | "struct" | "type" | "interface" => "declare data with `record` or `enum`",
        "from" | "use" | "require" | "include" => {
            "write `import { name } from \"file.sqn\"` at the top of the file"
        }
        "try" | "throw" | "raise" | "except" => "return a Result and pass errors up with `?`",
        "async" | "await" => "calls already wait for their result",
        "null" | "nil" => "use `None` with an Option type",
        _ => return None,
    })
}
