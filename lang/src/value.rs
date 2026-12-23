use crate::ast::Lambda;
use crate::capability::{Capabilities, quote};
use crate::library::date_text;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Value {
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Rc<str>),
    Json(Rc<serde_json::Value>),
    Secret(Rc<str>),
    Response(Rc<ResponseValue>),
    Date(i64),
    List(Rc<Vec<Value>>),
    Map(Rc<BTreeMap<String, Value>>),
    Record(Rc<RecordValue>),
    Variant(Rc<VariantValue>),
    Function(Rc<FunctionValue>),
}

#[derive(Debug)]
pub struct ResponseValue {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

#[derive(Debug)]
pub struct RecordValue {
    pub name: String,
    pub fields: Vec<(String, Value)>,
}

#[derive(Debug)]
pub struct VariantValue {
    pub enum_name: Option<String>,
    pub variant: String,
    pub payload: Option<Value>,
}

#[derive(Debug)]
pub enum FunctionValue {
    Named(usize, String),
    Closure {
        file: usize,
        lambda: Rc<Lambda>,
        captured: Vec<(String, Value)>,
        uses: Rc<Capabilities>,
    },
}

impl Value {
    pub fn text(text: impl Into<Rc<str>>) -> Self {
        Self::Text(text.into())
    }

    pub fn list(items: Vec<Value>) -> Self {
        Self::List(Rc::new(items))
    }

    pub fn variant(variant: &str, payload: Option<Value>) -> Self {
        Self::Variant(Rc::new(VariantValue {
            enum_name: None,
            variant: variant.to_owned(),
            payload,
        }))
    }

    pub fn some(value: Value) -> Self {
        Self::variant("Some", Some(value))
    }

    pub fn option(value: Option<Value>) -> Self {
        value.map_or_else(|| Self::variant("None", None), Self::some)
    }

    pub fn result(result: Result<Value, String>) -> Self {
        match result {
            Ok(value) => Self::variant("Ok", Some(value)),
            Err(message) => Self::variant("Err", Some(Self::text(message))),
        }
    }

    pub fn as_variant(&self) -> Option<(&str, Option<&Value>)> {
        match self {
            Self::Variant(variant) => Some((&variant.variant, variant.payload.as_ref())),
            _ => None,
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Unit, Self::Unit) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) | (Self::Date(a), Self::Date(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Json(a), Self::Json(b)) => a == b,
            (Self::List(a), Self::List(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| a.same(b))
            }
            (Self::Map(a), Self::Map(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|((ka, a), (kb, b))| ka == kb && a.same(b))
            }
            (Self::Record(a), Self::Record(b)) => {
                a.name == b.name
                    && a.fields
                        .iter()
                        .zip(&b.fields)
                        .all(|((_, a), (_, b))| a.same(b))
            }
            (Self::Variant(a), Self::Variant(b)) => {
                a.variant == b.variant
                    && match (&a.payload, &b.payload) {
                        (None, None) => true,
                        (Some(a), Some(b)) => a.same(b),
                        _ => false,
                    }
            }
            _ => false,
        }
    }

    fn write_nested(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => f.write_str(&quote(text)),
            other => write!(f, "{other}"),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => f.write_str("()"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::Float(value) => write!(f, "{value:?}"),
            Self::Text(value) => f.write_str(value),
            Self::Json(value) => write!(f, "{value}"),
            Self::Secret(_) => f.write_str("(hidden)"),
            Self::Response(response) => write!(f, "Response({})", response.status),
            Self::Date(days) => f.write_str(&date_text(*days)),
            Self::List(items) => {
                f.write_str("[")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    item.write_nested(f)?;
                }
                f.write_str("]")
            }
            Self::Map(entries) => {
                f.write_str("{")?;
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{}: ", quote(key))?;
                    value.write_nested(f)?;
                }
                f.write_str("}")
            }
            Self::Record(record) => {
                write!(f, "{}(", record.name)?;
                for (index, (name, value)) in record.fields.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{name}: ")?;
                    value.write_nested(f)?;
                }
                f.write_str(")")
            }
            Self::Variant(variant) => {
                if let Some(name) = &variant.enum_name {
                    write!(f, "{name}.")?;
                }
                f.write_str(&variant.variant)?;
                if let Some(payload) = &variant.payload {
                    f.write_str("(")?;
                    payload.write_nested(f)?;
                    f.write_str(")")?;
                }
                Ok(())
            }
            Self::Function(_) => f.write_str("fn"),
        }
    }
}
