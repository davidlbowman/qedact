use crate::bridge::Bridge;
use crate::context::Context;
use crate::schema::Signal;

pub use otlp_walk::{KeyRule, MAX_NESTING};

pub trait Visitor {
    fn key_rule(&self, key: &str) -> KeyRule;
    fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String>;
    fn visit_key(&mut self, context: &Context, field: &str, key: &str) -> Option<String>;
    fn redaction(&mut self, context: &Context, field: &str) -> Option<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed(&'static str),
    TooDeep,
}

impl From<otlp_walk::Error> for Error {
    fn from(error: otlp_walk::Error) -> Error {
        match error {
            otlp_walk::Error::BadWireFormat => Error::Malformed("bad wire format"),
            otlp_walk::Error::BadFieldNumber => Error::Malformed("bad field number"),
            otlp_walk::Error::WrongWireType => Error::Malformed("field of the wrong wire type"),
            otlp_walk::Error::NotUtf8 => Error::Malformed("string is not UTF-8"),
            otlp_walk::Error::TooDeep => Error::TooDeep,
        }
    }
}

pub fn rewrite(signal: Signal, input: &[u8], visitor: &mut dyn Visitor) -> Result<Vec<u8>, Error> {
    let mut bridge = Bridge::new(visitor, Context::new(signal));
    Ok(otlp_walk::walk(&mut bridge, signal.request_type(), input)?.into_bytes())
}
