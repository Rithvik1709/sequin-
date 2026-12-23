use crate::capability::{self, Capabilities};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    Unit,
    Bool,
    Int,
    Float,
    Text,
    Json,
    Secret,
    Response,
    Date,
    List(Box<Type>),
    Map(Box<Type>),
    Option(Box<Type>),
    Result(Box<Type>, Box<Type>),
    Record(usize, String),
    Enum(usize, String),
    Function(Vec<Type>, Box<Type>, Capabilities),
    Unknown(usize),
    Never,
}

impl Type {
    pub fn list(item: Type) -> Self {
        Self::List(Box::new(item))
    }

    pub fn option(item: Type) -> Self {
        Self::Option(Box::new(item))
    }

    pub fn result(ok: Type, err: Type) -> Self {
        Self::Result(Box::new(ok), Box::new(err))
    }

    pub fn function(params: Vec<Type>, result: Type) -> Self {
        Self::Function(params, Box::new(result), Capabilities::new())
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => f.write_str("Unit"),
            Self::Bool => f.write_str("Bool"),
            Self::Int => f.write_str("Int"),
            Self::Float => f.write_str("Float"),
            Self::Text => f.write_str("Text"),
            Self::Json => f.write_str("Json"),
            Self::Secret => f.write_str("Secret"),
            Self::Response => f.write_str("Response"),
            Self::Date => f.write_str("Date"),
            Self::List(item) => write!(f, "List<{item}>"),
            Self::Map(item) => write!(f, "Map<{item}>"),
            Self::Option(item) => write!(f, "Option<{item}>"),
            Self::Result(ok, err) => write!(f, "Result<{ok}, {err}>"),
            Self::Record(_, name) | Self::Enum(_, name) => f.write_str(name),
            Self::Function(params, result, uses) => {
                let params = params.iter().map(ToString::to_string).collect::<Vec<_>>();
                write!(f, "fn({}) -> {result}", params.join(", "))?;
                if !uses.is_empty() {
                    write!(f, " uses {}", capability::list(uses))?;
                }
                Ok(())
            }
            Self::Unknown(_) => f.write_str("?"),
            Self::Never => f.write_str("Never"),
        }
    }
}
