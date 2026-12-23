use crate::diagnostic::{Diagnostic, Span};

const MAX_TEMPLATE_NESTING: usize = 8;

pub const KEYWORDS: [&str; 21] = [
    "import", "fn", "uses", "record", "enum", "test", "let", "var", "if", "else", "match", "while",
    "for", "in", "return", "break", "continue", "expect", "true", "false", "_",
];

const SYMBOLS: [&str; 29] = [
    "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "(", ")", "{", "}", "[", "]", ",", ":", "..",
    ".", "=", "<", ">", "+", "-", "*", "/", "%", "!", "?", "|",
];

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Int(i64),
    Float(f64),
    Text(String),
    Template(Vec<TemplatePiece>),
    Name(String),
    Keyword(&'static str),
    Symbol(&'static str),
    Comment(String),
    Newline { blank: bool },
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TemplatePiece {
    Literal(String),
    Code(Vec<Token>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

pub fn lex(source: &str) -> Result<Vec<Token>, Diagnostic> {
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        position: 0,
        line: 1,
        column: 1,
        nesting: 0,
    };
    lexer.tokens(false)
}

struct Lexer {
    chars: Vec<char>,
    position: usize,
    line: u32,
    column: u32,
    nesting: usize,
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.position + ahead).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.position += 1;
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    fn span(&self) -> Span {
        Span {
            line: self.line,
            column: self.column,
        }
    }

    fn take_while(&mut self, accept: impl Fn(char) -> bool) -> String {
        let mut text = String::new();
        while let Some(c) = self.peek(0).filter(|c| accept(*c)) {
            text.push(c);
            self.advance();
        }
        text
    }

    fn tokens(&mut self, inside_template: bool) -> Result<Vec<Token>, Diagnostic> {
        let mut tokens: Vec<Token> = Vec::new();
        let mut open: Vec<char> = Vec::new();
        loop {
            self.take_while(|c| matches!(c, ' ' | '\t' | '\r'));
            let span = self.span();
            let Some(c) = self.peek(0) else {
                if inside_template {
                    return Err(Diagnostic::new("S001", span, "this text is never closed")
                        .fix("add the missing `}` and `\"`"));
                }
                tokens.push(Token {
                    kind: TokenKind::Newline { blank: false },
                    span,
                });
                tokens.push(Token {
                    kind: TokenKind::End,
                    span,
                });
                return Ok(tokens);
            };
            if inside_template && c == '}' && open.is_empty() {
                self.advance();
                tokens.push(Token {
                    kind: TokenKind::End,
                    span,
                });
                return Ok(tokens);
            }
            let kind = match c {
                '\n' => {
                    let breaks = self.take_while(char::is_whitespace).matches('\n').count();
                    if matches!(open.last(), Some('(' | '[')) {
                        continue;
                    }
                    TokenKind::Newline { blank: breaks > 1 }
                }
                '/' if self.peek(1) == Some('/') => {
                    let text = self.take_while(|c| c != '\n');
                    TokenKind::Comment(text[2..].trim().to_owned())
                }
                '"' => {
                    self.advance();
                    TokenKind::Text(self.plain_text(span)?)
                }
                'f' if self.peek(1) == Some('"') => {
                    self.advance();
                    self.advance();
                    TokenKind::Template(self.template(span)?)
                }
                c if c.is_ascii_digit() => self.number(span)?,
                c if c.is_ascii_alphabetic() || c == '_' => {
                    let word = self.take_while(|c| c.is_ascii_alphanumeric() || c == '_');
                    match KEYWORDS.iter().find(|keyword| **keyword == word) {
                        Some(keyword) => TokenKind::Keyword(keyword),
                        None => TokenKind::Name(word),
                    }
                }
                _ => {
                    let symbol = SYMBOLS
                        .iter()
                        .find(|symbol| {
                            symbol
                                .chars()
                                .enumerate()
                                .all(|(index, c)| self.peek(index) == Some(c))
                        })
                        .ok_or_else(|| unexpected_character(c, span))?;
                    for _ in 0..symbol.len() {
                        self.advance();
                    }
                    match *symbol {
                        "(" | "[" | "{" => open.push(c),
                        ")" | "]" | "}" => {
                            open.pop();
                        }
                        _ => {}
                    }
                    TokenKind::Symbol(symbol)
                }
            };
            tokens.push(Token { kind, span });
        }
    }

    fn number(&mut self, span: Span) -> Result<TokenKind, Diagnostic> {
        let mut digits = self.take_while(|c| c.is_ascii_digit() || c == '_');
        let fractional =
            self.peek(0) == Some('.') && self.peek(1).is_some_and(|c| c.is_ascii_digit());
        if fractional {
            self.advance();
            digits.push('.');
            digits.push_str(&self.take_while(|c| c.is_ascii_digit() || c == '_'));
        }
        let digits = digits.replace('_', "");
        if fractional {
            digits
                .parse()
                .map(TokenKind::Float)
                .map_err(|_| Diagnostic::new("S002", span, "this number is not valid"))
        } else {
            digits.parse().map(TokenKind::Int).map_err(|_| {
                Diagnostic::new("S002", span, "this number does not fit in an Int")
                    .fix(format!("use a value up to {}", i64::MAX))
            })
        }
    }

    fn plain_text(&mut self, start: Span) -> Result<String, Diagnostic> {
        let mut text = String::new();
        loop {
            match self.peek(0) {
                Some('"') => {
                    self.advance();
                    return Ok(text);
                }
                Some('\\') => text.push(self.escape()?),
                Some('\n') | None => return Err(unclosed(start)),
                Some(c) => {
                    text.push(c);
                    self.advance();
                }
            }
        }
    }

    fn template(&mut self, start: Span) -> Result<Vec<TemplatePiece>, Diagnostic> {
        self.nesting += 1;
        if self.nesting > MAX_TEMPLATE_NESTING {
            return Err(
                Diagnostic::new("S003", start, "templates are nested too deeply")
                    .fix("store the inner text in a `let` first"),
            );
        }
        let mut pieces = Vec::new();
        let mut text = String::new();
        loop {
            match (self.peek(0), self.peek(1)) {
                (Some('"'), _) => {
                    self.advance();
                    if !text.is_empty() {
                        pieces.push(TemplatePiece::Literal(text));
                    }
                    self.nesting -= 1;
                    return Ok(pieces);
                }
                (Some('{'), Some('{')) | (Some('}'), Some('}')) => {
                    text.extend(self.advance());
                    self.advance();
                }
                (Some('}'), _) => {
                    return Err(
                        Diagnostic::new("S001", self.span(), "unmatched `}` in template")
                            .fix("write `}}` for a literal brace"),
                    );
                }
                (Some('{'), _) => {
                    self.advance();
                    if !text.is_empty() {
                        pieces.push(TemplatePiece::Literal(std::mem::take(&mut text)));
                    }
                    pieces.push(TemplatePiece::Code(self.tokens(true)?));
                }
                (Some('\\'), _) => text.push(self.escape()?),
                (Some('\n') | None, _) => return Err(unclosed(start)),
                (Some(c), _) => {
                    text.push(c);
                    self.advance();
                }
            }
        }
    }

    fn escape(&mut self) -> Result<char, Diagnostic> {
        let span = self.span();
        self.advance();
        Ok(match self.advance() {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('"') => '"',
            Some('\\') => '\\',
            _ => {
                return Err(Diagnostic::new("S001", span, "unknown escape")
                    .options(["\\n", "\\t", "\\r", "\\\"", "\\\\"]));
            }
        })
    }
}

fn unclosed(span: Span) -> Diagnostic {
    Diagnostic::new("S001", span, "this text is never closed")
        .fix("add the closing `\"` on the same line; use \\n for a line break")
}

fn unexpected_character(c: char, span: Span) -> Diagnostic {
    let error = Diagnostic::new("S004", span, format!("unexpected character `{c}`"));
    match c {
        '\'' => error.fix("use double quotes for text"),
        ';' => error.fix("end the statement with a line break"),
        '#' => error.fix("write comments with `//` on their own line"),
        '`' => error.fix("use f\"...\" for text with values inside"),
        _ => error,
    }
}
