//! The walk: read a message by its schema, visit its strings, write it back canonically.

use crate::encode::Message;
use crate::schema::{attributes_name, fields, Field, Kind, Signal, Ty};

/// How deeply values may nest inside one another, as arrays and maps in an attribute or a body.
pub const MAX_NESTING: usize = 64;

/// Where a string was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Ctx {
    pub signal: Signal,
    /// The resource's `service.name` and `service.instance.id`.
    pub service: String,
    pub instance: String,
    /// The span or log record's ids, in hex, if it has them.
    pub trace_id: String,
    pub span_id: String,
    /// Where in the app's code the span or log record came from, from its `code.*`
    /// attributes, as `billing/claims.py:214 (submit_claim)`; empty if it doesn't say.
    pub code: String,
}

/// What a visitor does with an attribute, by its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRule {
    /// Its value is scanned.
    Scan,
    /// Its value is left alone.
    Skip,
    /// Its value is sensitive whatever it holds, and is replaced whole.
    Redact,
}

/// Sees every string of a request. Each method may give text to put in place of what it saw.
pub trait Visitor {
    fn rule(&self, key: &str) -> KeyRule;
    /// A string: a span's name, a log's body, an attribute's value.
    fn text(&mut self, ctx: &Ctx, field: &str, text: &str) -> Option<String>;
    /// An attribute's key, before its rule is applied.
    fn key(&mut self, ctx: &Ctx, field: &str, key: &str) -> Option<String>;
    /// The value of an attribute whose rule is `Redact`. `None` keeps it.
    fn redact(&mut self, ctx: &Ctx, field: &str) -> Option<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not an OTLP request of the signal: bad wire format, a field of the wrong wire type, or a
    /// string that isn't UTF-8.
    Malformed(&'static str),
    /// Values nested more deeply than [`MAX_NESTING`].
    TooDeep,
}

/// Reads an export request of `signal`, shows its strings to `v`, and writes it back.
pub fn rewrite(signal: Signal, input: &[u8], v: &mut dyn Visitor) -> Result<Vec<u8>, Error> {
    let ty = match signal {
        Signal::Traces => Ty::TracesRequest,
        Signal::Logs => Ty::LogsRequest,
        Signal::Metrics => Ty::MetricsRequest,
    };
    let mut ctx = Ctx { signal, service: String::new(), instance: String::new(), trace_id: String::new(), span_id: String::new(), code: String::new() };
    let mut walk = Walk { v };
    Ok(walk.message(ty, input, &mut ctx)?.into_bytes())
}

/// A field as read: number, wire type, value, payload's start, field's end, and field's start.
#[derive(Clone, Copy, Debug)]
struct Raw {
    number: u64,
    wire: u8,
    value: u64,
    start: usize,
    end: usize,
    key_start: usize,
}

fn parse(input: &[u8]) -> Result<Vec<Raw>, Error> {
    let mut fields = Vec::new();
    let mut at = 0;
    while at < input.len() {
        let Some((number, wire, value, start, end)) = wire::read_field(&input[at..]) else {
            return Err(Error::Malformed("bad wire format"));
        };
        fields.push(Raw { number, wire, value, start: at + start, end: at + end, key_start: at });
        at += end;
    }
    Ok(fields)
}

fn text(bytes: &[u8]) -> Result<&str, Error> {
    core::str::from_utf8(bytes).map_err(|_| Error::Malformed("string is not UTF-8"))
}

fn hex(bytes: &[u8]) -> String {
    let digits = b"0123456789abcdef";
    let mut out = String::new();
    for &b in bytes {
        out.push(digits[(b / 16) as usize] as char);
        out.push(digits[(b % 16) as usize] as char);
    }
    out
}

/// Whether a field of `kind` may come with wire type `wire`.
fn fits(kind: Kind, repeated: bool, wire: u8) -> bool {
    match kind {
        Kind::Number(w) => wire == w || (repeated && wire == 2),
        _ => wire == 2,
    }
}

/// The payloads of the occurrences of field `number`, joined: a singular message's merge.
fn joined(input: &[u8], raws: &[Raw], number: u64) -> Vec<u8> {
    let mut all = Vec::new();
    for r in raws {
        if r.number == number {
            all.extend_from_slice(&input[r.start..r.end]);
        }
    }
    all
}

/// The last value of the attribute `name` among the attributes in field `field`, if it is a
/// string or an integer.
fn attribute(input: &[u8], raws: &[Raw], field: u64, name: &str) -> Option<String> {
    let mut found = None;
    for r in raws {
        if r.number != field || r.wire != 2 {
            continue;
        }
        let kv = &input[r.start..r.end];
        let Ok(parts) = parse(kv) else {
            continue;
        };
        let mut key = None;
        for k in &parts {
            if k.number == 1 && k.wire == 2 {
                key = Some(&kv[k.start..k.end]);
            }
        }
        if key != Some(name.as_bytes()) {
            continue;
        }
        let value = joined(kv, &parts, 2);
        let mut scalar = None;
        if let Ok(fields) = parse(&value) {
            for a in &fields {
                if (1..=8).contains(&a.number) {
                    scalar = match (a.number, a.wire) {
                        (1, 2) => core::str::from_utf8(&value[a.start..a.end]).ok().map(|s| s.to_string()),
                        (3, 0) => Some((a.value as i64).to_string()),
                        _ => None,
                    };
                }
            }
        }
        found = scalar;
    }
    found
}

/// The last string value of the attribute `name` among a resource's attributes.
fn resource_string(resource: &[u8], name: &str) -> Option<String> {
    attribute(resource, &parse(resource).ok()?, 1, name)
}

/// Where a span or log record says it came from, by OTel's `code.*` attributes, current names
/// first: `path:line (function)`, any part left out that it lacks.
fn code_location(input: &[u8], raws: &[Raw], field: u64) -> String {
    let first = |names: &[&str]| names.iter().find_map(|n| attribute(input, raws, field, n)).filter(|v| !v.is_empty());
    let path = first(&["code.file.path", "code.filepath"]);
    let line = first(&["code.line.number", "code.lineno"]);
    let function = first(&["code.function.name", "code.function"]).map(|f| match first(&["code.namespace"]) {
        Some(ns) if !f.contains(ns.as_str()) => format!("{ns}.{f}"),
        _ => f,
    });
    let mut out = String::new();
    if let Some(p) = path {
        out.push_str(&p);
        if let Some(l) = line {
            out.push(':');
            out.push_str(&l);
        }
    }
    if let Some(f) = function {
        if out.is_empty() {
            out = f;
        } else {
            out = format!("{out} ({f})");
        }
    }
    out
}

struct Walk<'v> {
    v: &'v mut dyn Visitor,
}

impl<'v> Walk<'v> {
    fn message(&mut self, ty: Ty, input: &[u8], ctx: &mut Ctx) -> Result<Message, Error> {
        let raws = parse(input)?;
        let saved = ctx.clone();
        match ty {
            Ty::ResourceSpans | Ty::ResourceLogs | Ty::ResourceMetrics => {
                let resource = joined(input, &raws, 1);
                ctx.service = resource_string(&resource, "service.name").unwrap_or_default();
                ctx.instance = resource_string(&resource, "service.instance.id").unwrap_or_default();
            }
            Ty::Span | Ty::LogRecord => {
                let (trace, span) = if ty == Ty::Span { (1, 2) } else { (9, 10) };
                ctx.trace_id.clear();
                ctx.span_id.clear();
                for r in &raws {
                    if r.wire == 2 && r.number == trace {
                        ctx.trace_id = hex(&input[r.start..r.end]);
                    }
                    if r.wire == 2 && r.number == span {
                        ctx.span_id = hex(&input[r.start..r.end]);
                    }
                }
                ctx.code = code_location(input, &raws, if ty == Ty::Span { 9 } else { 6 });
            }
            _ => {}
        }
        let mut out = Message::new();
        for field in fields(ty) {
            self.field(ty, *field, input, &raws, ctx, &mut out)?;
        }
        if matches!(ty, Ty::Span | Ty::LogRecord | Ty::ResourceSpans | Ty::ResourceLogs | Ty::ResourceMetrics) {
            *ctx = saved;
        }
        Ok(out)
    }

    fn field(&mut self, ty: Ty, field: Field, input: &[u8], raws: &[Raw], ctx: &mut Ctx, out: &mut Message) -> Result<(), Error> {
        let mut last = None;
        let mut any = false;
        for r in raws {
            if r.number != field.number {
                continue;
            }
            if !fits(field.kind, field.repeated, r.wire) {
                return Err(Error::Malformed("field of the wrong wire type"));
            }
            any = true;
            last = Some(*r);
            if field.repeated {
                self.one(ty, field.kind, input, r, ctx, out)?;
            }
        }
        if field.repeated || !any {
            return Ok(());
        }
        match field.kind {
            Kind::Message(inner) => {
                let merged = joined(input, raws, field.number);
                let written = self.message(inner, &merged, ctx)?;
                out.message(field.number, &written);
                Ok(())
            }
            Kind::Value(name) => {
                let merged = joined(input, raws, field.number);
                let written = self.any_value(&merged, name, true, ctx, 0)?;
                out.message(field.number, &written);
                Ok(())
            }
            _ => match last {
                Some(r) => self.one(ty, field.kind, input, &r, ctx, out),
                None => Ok(()),
            },
        }
    }

    /// One occurrence of a field.
    fn one(&mut self, ty: Ty, kind: Kind, input: &[u8], r: &Raw, ctx: &mut Ctx, out: &mut Message) -> Result<(), Error> {
        let payload = &input[r.start..r.end];
        match kind {
            Kind::Number(_) => {
                out.raw(&input[r.key_start..r.end]);
            }
            Kind::Bytes => {
                out.raw(&input[r.key_start..r.end]);
            }
            Kind::Name => {
                text(payload)?;
                out.raw(&input[r.key_start..r.end]);
            }
            Kind::Text(name) => {
                let s = text(payload)?;
                match self.v.text(ctx, name, s) {
                    Some(new) => out.string(r.number, &new),
                    None => out.raw(&input[r.key_start..r.end]),
                };
            }
            Kind::Message(Ty::KeyValue) => {
                let kv = self.key_value(payload, attributes_name(ty), true, ctx, 0)?;
                out.message(r.number, &kv);
            }
            Kind::Message(inner) => {
                let written = self.message(inner, payload, ctx)?;
                out.message(r.number, &written);
            }
            Kind::Value(name) => {
                let written = self.any_value(payload, name, true, ctx, 0)?;
                out.message(r.number, &written);
            }
        }
        let _ = r.value;
        Ok(())
    }

    /// An attribute, named `{field}[{key}]`. Its value is scanned if `scan` and its key's rule
    /// say so.
    fn key_value(&mut self, input: &[u8], field: &str, scan: bool, ctx: &mut Ctx, depth: usize) -> Result<Message, Error> {
        let raws = parse(input)?;
        let mut key = "";
        for r in &raws {
            if r.number == 1 {
                if r.wire != 2 {
                    return Err(Error::Malformed("field of the wrong wire type"));
                }
                key = text(&input[r.start..r.end])?;
            } else if r.number == 2 && r.wire != 2 {
                return Err(Error::Malformed("field of the wrong wire type"));
            }
        }
        let rule = self.v.rule(key);
        let key_field = format!("{field}.key");
        let shown = match self.v.key(ctx, &key_field, key) {
            Some(new) => new,
            None => key.to_string(),
        };
        let at = format!("{field}[{shown}]");
        let mut out = Message::new();
        out.string(1, &shown);
        let has_value = raws.iter().any(|r| r.number == 2);
        if rule == KeyRule::Redact {
            if let Some(replacement) = self.v.redact(ctx, &at) {
                let mut any = Message::new();
                any.string(1, &replacement);
                out.message(2, &any);
                return Ok(out);
            }
        }
        if has_value {
            let value = joined(input, &raws, 2);
            let written = self.any_value(&value, &at, scan && rule == KeyRule::Scan, ctx, depth)?;
            out.message(2, &written);
        }
        Ok(out)
    }

    /// An `AnyValue`: whichever member of its oneof came last, merged if it is a message.
    fn any_value(&mut self, input: &[u8], field: &str, scan: bool, ctx: &mut Ctx, depth: usize) -> Result<Message, Error> {
        if depth >= MAX_NESTING {
            return Err(Error::TooDeep);
        }
        let raws = parse(input)?;
        let mut winner: Option<usize> = None;
        let mut since = 0;
        for (i, r) in raws.iter().enumerate() {
            let wire_type = match r.number {
                1 | 5 | 6 | 7 => 2,
                2 | 3 | 8 => 0,
                4 => 1,
                _ => continue,
            };
            if r.wire != wire_type {
                return Err(Error::Malformed("field of the wrong wire type"));
            }
            match winner {
                Some(w) if raws[w].number == r.number => {}
                _ => since = i,
            }
            winner = Some(i);
        }
        let mut out = Message::new();
        let Some(w) = winner else {
            return Ok(out);
        };
        let r = raws[w];
        let payload = &input[r.start..r.end];
        match r.number {
            1 => {
                let s = text(payload)?;
                let new = if scan { self.v.text(ctx, field, s) } else { None };
                match new {
                    Some(new) => out.string(1, &new),
                    None => out.raw(&input[r.key_start..r.end]),
                };
            }
            7 => {
                let new = match core::str::from_utf8(payload) {
                    Ok(s) if scan => self.v.text(ctx, field, s),
                    _ => None,
                };
                match new {
                    Some(new) => out.bytes(7, new.as_bytes()),
                    None => out.raw(&input[r.key_start..r.end]),
                };
            }
            5 | 6 => {
                let mut merged = Vec::new();
                for m in &raws[since..] {
                    if m.number == r.number {
                        merged.extend_from_slice(&input[m.start..m.end]);
                    }
                }
                let mut list = Message::new();
                for item in parse(&merged)? {
                    if item.number != 1 {
                        continue;
                    }
                    if item.wire != 2 {
                        return Err(Error::Malformed("field of the wrong wire type"));
                    }
                    let inner = &merged[item.start..item.end];
                    let written = if r.number == 5 {
                        self.any_value(inner, &format!("{field}[]"), scan, ctx, depth + 1)?
                    } else {
                        self.key_value(inner, field, scan, ctx, depth + 1)?
                    };
                    list.message(1, &written);
                }
                out.message(r.number, &list);
            }
            _ => {
                out.raw(&input[r.key_start..r.end]);
            }
        }
        Ok(out)
    }
}
