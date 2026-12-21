//! Python's regular-expression syntax, parsed into a [`Node`] tree.
//!
//! Inline flags `(?ims)` hold to the end of the group they are in, and `(?i:...)` or `(?-i:...)`
//! scope them. Backreferences, conditionals, possessive quantifiers and verbose mode are refused.

use crate::ast::{Look, Node};
use crate::class::{Class, Perl};
use crate::Error;

/// How deeply groups may nest, so that a hostile pattern can't exhaust the stack.
const MAX_DEPTH: usize = 128;
/// The largest count in `{m,n}`.
const MAX_REPEAT: u32 = 10_000;

/// The flags of Python's `re`: `re.I`, `re.M` and `re.S`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flags {
    pub ignore_case: bool,
    pub multi_line: bool,
    pub dot_all: bool,
}

/// Parses `pattern`, and gives its tree and how many capturing groups it has.
pub fn parse(pattern: &str, flags: Flags) -> Result<(Node, usize), Error> {
    let mut p = Parser { pattern, chars: pattern.char_indices().collect(), i: 0, flags, captures: 0, depth: 0 };
    let node = p.alternation()?;
    if p.i < p.chars.len() {
        return Err(p.error("unbalanced parenthesis"));
    }
    Ok((node, p.captures))
}

/// One element of a `[...]` set.
enum Item {
    Char(char),
    Perl(Perl),
}

struct Parser<'a> {
    pattern: &'a str,
    chars: Vec<(usize, char)>,
    i: usize,
    flags: Flags,
    captures: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn at(&self) -> usize {
        if self.i < self.chars.len() { self.chars[self.i].0 } else { self.pattern.len() }
    }

    fn error(&self, reason: &str) -> Error {
        Error { at: self.at(), reason: reason.to_string() }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).map(|&(_, c)| c)
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.i + ahead).map(|&(_, c)| c)
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn literal(&self, c: char) -> Node {
        if self.flags.ignore_case && c.is_ascii_alphabetic() {
            Node::Class(Class::of_char(c, true))
        } else {
            Node::Char(c)
        }
    }

    fn perl(&self, perl: Perl) -> Node {
        Node::Class(Class::new(Vec::new(), vec![perl], false, false))
    }

    /// `a|b|...`, up to a `)` or the end.
    fn alternation(&mut self) -> Result<Node, Error> {
        let mut branches = vec![self.concatenation()?];
        while self.eat('|') {
            branches.push(self.concatenation()?);
        }
        Ok(if branches.len() == 1 { branches.pop().unwrap_or(Node::Empty) } else { Node::Alt(branches) })
    }

    fn concatenation(&mut self) -> Result<Node, Error> {
        let mut items = Vec::new();
        loop {
            match self.peek() {
                None | Some('|') | Some(')') => break,
                _ => {}
            }
            let Some(atom) = self.atom()? else { continue };
            items.push(self.quantified(atom)?);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap_or(Node::Empty),
            _ => Node::Concat(items),
        })
    }

    /// One atom, or `None` for a group that only sets flags or holds a comment.
    fn atom(&mut self) -> Result<Option<Node>, Error> {
        let start = self.i;
        let Some(c) = self.next() else { return Ok(None) };
        let node = match c {
            '(' => return self.group(),
            '[' => self.class()?,
            '.' => Node::Class(Class::any(self.flags.dot_all)),
            '^' => Node::Look(if self.flags.multi_line { Look::LineStart } else { Look::Start }),
            '$' => Node::Look(if self.flags.multi_line { Look::LineEnd } else { Look::EndOrFinalNewline }),
            '\\' => self.escape()?,
            '*' | '+' | '?' => {
                self.i = start;
                return Err(self.error("nothing to repeat"));
            }
            '{' => {
                self.i = start;
                if self.braces()?.is_some() {
                    self.i = start;
                    return Err(self.error("nothing to repeat"));
                }
                self.i = start + 1;
                Node::Char('{')
            }
            c => self.literal(c),
        };
        Ok(Some(node))
    }

    /// The quantifiers after an atom, if any.
    fn quantified(&mut self, atom: Node) -> Result<Node, Error> {
        let start = self.i;
        let (min, max) = match self.peek() {
            Some('*') => {
                self.i += 1;
                (0, None)
            }
            Some('+') => {
                self.i += 1;
                (1, None)
            }
            Some('?') => {
                self.i += 1;
                (0, Some(1))
            }
            Some('{') => match self.braces()? {
                Some(bounds) => bounds,
                None => {
                    self.i = start;
                    return Ok(atom);
                }
            },
            _ => return Ok(atom),
        };
        if let Node::Look(_) = atom {
            self.i = start;
            return Err(self.error("nothing to repeat"));
        }
        let greedy = !self.eat('?');
        if self.peek() == Some('+') {
            return Err(self.error("possessive quantifiers are not supported"));
        }
        let here = self.i;
        let again = match self.peek() {
            Some('*') | Some('+') | Some('?') => true,
            Some('{') => self.braces()?.is_some(),
            _ => false,
        };
        self.i = here;
        if again {
            return Err(self.error("multiple repeat"));
        }
        Ok(Node::Repeat { node: Box::new(atom), min, max, greedy })
    }

    /// `{m}`, `{m,}`, `{,n}` or `{m,n}` at the cursor. Anything else is a literal `{`, and gives
    /// `None` with the cursor moved.
    fn braces(&mut self) -> Result<Option<(u32, Option<u32>)>, Error> {
        let start = self.i;
        self.i += 1;
        if self.peek() == Some('}') {
            return Ok(None);
        }
        let lo = self.digits()?;
        let hi = if self.eat(',') { self.digits()? } else { lo };
        if !self.eat('}') {
            return Ok(None);
        }
        let min = lo.unwrap_or(0);
        if let Some(max) = hi {
            if max < min {
                self.i = start;
                return Err(self.error("min repeat greater than max repeat"));
            }
        }
        Ok(Some((min, hi)))
    }

    fn digits(&mut self) -> Result<Option<u32>, Error> {
        let mut value: Option<u32> = None;
        while let Some(d) = self.peek().and_then(|c| c.to_digit(10)) {
            let v = value.unwrap_or(0).saturating_mul(10).saturating_add(d);
            if v > MAX_REPEAT {
                return Err(self.error("repeat count is too large"));
            }
            value = Some(v);
            self.i += 1;
        }
        Ok(value)
    }

    /// What follows `(`.
    fn group(&mut self) -> Result<Option<Node>, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("groups nest too deeply"));
        }
        let saved = self.flags;
        let node = self.group_body();
        if !matches!(node, Ok(None)) {
            // Only a group that just sets flags leaves them set, until its own group ends.
            self.flags = saved;
        }
        self.depth -= 1;
        node
    }

    fn group_body(&mut self) -> Result<Option<Node>, Error> {
        if !self.eat('?') {
            self.captures += 1;
            let index = self.captures;
            let inner = self.closed()?;
            return Ok(Some(Node::Capture(index, Box::new(inner))));
        }
        let c = self.peek();
        match c {
            Some(':') => {
                self.i += 1;
                self.closed().map(Some)
            }
            Some('=') | Some('!') => {
                self.i += 1;
                let inner = self.closed()?;
                Ok(Some(Node::Around { node: Box::new(inner), ahead: true, negated: c == Some('!') }))
            }
            Some('<') if matches!(self.peek_at(1), Some('=') | Some('!')) => {
                let negated = self.peek_at(1) == Some('!');
                self.i += 2;
                let inner = self.closed()?;
                Ok(Some(Node::Around { node: Box::new(inner), ahead: false, negated }))
            }
            Some('P') if self.peek_at(1) == Some('<') => {
                self.i += 2;
                self.named()
            }
            Some('<') => {
                self.i += 1;
                self.named()
            }
            Some('#') => {
                while let Some(c) = self.next() {
                    if c == ')' {
                        return Ok(None);
                    }
                }
                Err(self.error("missing ), unterminated comment"))
            }
            Some('P') => Err(self.error("backreferences are not supported")),
            Some('(') => Err(self.error("conditional groups are not supported")),
            _ => self.flag_group(),
        }
    }

    /// A named capturing group, after its `<`.
    fn named(&mut self) -> Result<Option<Node>, Error> {
        let mut empty = true;
        loop {
            match self.next() {
                Some('>') if !empty => break,
                Some(c) if c == '_' || c.is_alphanumeric() => empty = false,
                _ => return Err(self.error("bad character in group name")),
            }
        }
        self.captures += 1;
        let index = self.captures;
        let inner = self.closed()?;
        Ok(Some(Node::Capture(index, Box::new(inner))))
    }

    /// `(?flags)` or `(?flags-flags:...)`, after its `?`.
    fn flag_group(&mut self) -> Result<Option<Node>, Error> {
        let mut on = true;
        let mut flags = self.flags;
        loop {
            let Some(c) = self.next() else { return Err(self.error("missing -, : or )")) };
            match c {
                'i' => flags.ignore_case = on,
                'm' => flags.multi_line = on,
                's' => flags.dot_all = on,
                'u' => {}
                '-' if on => on = false,
                ':' => {
                    let saved = self.flags;
                    self.flags = flags;
                    let inner = self.closed();
                    self.flags = saved;
                    return inner.map(Some);
                }
                ')' if on => {
                    self.flags = flags;
                    return Ok(None);
                }
                'a' | 'L' | 'x' => {
                    self.i -= 1;
                    return Err(self.error("this flag is not supported"));
                }
                _ => {
                    self.i -= 1;
                    return Err(self.error("unknown flag"));
                }
            }
        }
    }

    /// The alternation inside a group, and its `)`.
    fn closed(&mut self) -> Result<Node, Error> {
        let inner = self.alternation()?;
        if !self.eat(')') {
            return Err(self.error("missing ), unterminated subpattern"));
        }
        Ok(inner)
    }

    /// What follows `\`, outside a set.
    fn escape(&mut self) -> Result<Node, Error> {
        let Some(c) = self.peek() else { return Err(self.error("bad escape (end of pattern)")) };
        let node = match c {
            'd' => self.perl(Perl::Digit),
            'D' => self.perl(Perl::NotDigit),
            'w' => self.perl(Perl::Word),
            'W' => self.perl(Perl::NotWord),
            's' => self.perl(Perl::Space),
            'S' => self.perl(Perl::NotSpace),
            'b' => Node::Look(Look::Word),
            'B' => Node::Look(Look::NotWord),
            'A' => Node::Look(Look::Start),
            'Z' => Node::Look(Look::End),
            '1'..='9' => return Err(self.error("backreferences are not supported")),
            _ => {
                let c = self.escaped_char()?;
                return Ok(self.literal(c));
            }
        };
        self.i += 1;
        Ok(node)
    }

    /// An escape that stands for one character, at the cursor, which is past the `\`.
    fn escaped_char(&mut self) -> Result<char, Error> {
        let start = self.i;
        let Some(c) = self.next() else { return Err(self.error("bad escape (end of pattern)")) };
        let value = match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\u{c}',
            'v' => '\u{b}',
            'a' => '\u{7}',
            '0' => {
                let mut v = 0u32;
                let mut n = 0;
                while n < 2 {
                    match self.peek().and_then(|c| c.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            self.i += 1;
                            n += 1;
                        }
                        None => break,
                    }
                }
                char::from_u32(v).unwrap_or('\0')
            }
            'x' => self.hex(2, start)?,
            'u' => self.hex(4, start)?,
            'U' => self.hex(8, start)?,
            c if c.is_ascii_alphanumeric() => {
                self.i = start;
                return Err(self.error("bad escape"));
            }
            c => c,
        };
        Ok(value)
    }

    fn hex(&mut self, count: usize, start: usize) -> Result<char, Error> {
        let mut v = 0u32;
        for _ in 0..count {
            match self.next().and_then(|c| c.to_digit(16)) {
                Some(d) => v = v.wrapping_mul(16).wrapping_add(d),
                None => {
                    self.i = start;
                    return Err(self.error("incomplete escape"));
                }
            }
        }
        match char::from_u32(v) {
            Some(c) => Ok(c),
            None => {
                self.i = start;
                Err(self.error("bad escape: not a character"))
            }
        }
    }

    /// A set, after its `[`.
    fn class(&mut self) -> Result<Node, Error> {
        let start = self.i;
        let negated = self.eat('^');
        let mut ranges = Vec::new();
        let mut perls = Vec::new();
        let mut first = true;
        loop {
            let Some(c) = self.next() else {
                self.i = start;
                return Err(self.error("unterminated character set"));
            };
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = if c == '\\' { self.class_escape()? } else { Item::Char(c) };
            let lo = match lo {
                Item::Perl(p) => {
                    perls.push(p);
                    continue;
                }
                Item::Char(lo) => lo,
            };
            if self.peek() == Some('-') && self.peek_at(1).is_some() && self.peek_at(1) != Some(']') {
                self.i += 1;
                let hi = match self.next() {
                    Some('\\') => self.class_escape()?,
                    Some(c) => Item::Char(c),
                    None => Item::Char(lo),
                };
                match hi {
                    Item::Char(hi) if hi >= lo => ranges.push((lo, hi)),
                    _ => return Err(self.error("bad character range")),
                }
            } else {
                ranges.push((lo, lo));
            }
        }
        Ok(Node::Class(Class::new(ranges, perls, negated, self.flags.ignore_case)))
    }

    /// What follows `\` inside a set.
    fn class_escape(&mut self) -> Result<Item, Error> {
        let perl = match self.peek() {
            Some('d') => Perl::Digit,
            Some('D') => Perl::NotDigit,
            Some('w') => Perl::Word,
            Some('W') => Perl::NotWord,
            Some('s') => Perl::Space,
            Some('S') => Perl::NotSpace,
            Some('b') => {
                self.i += 1;
                return Ok(Item::Char('\u{8}'));
            }
            _ => return Ok(Item::Char(self.escaped_char()?)),
        };
        self.i += 1;
        Ok(Item::Perl(perl))
    }
}
