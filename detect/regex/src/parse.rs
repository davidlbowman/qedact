use matcher::{Assertion, PerlClass};

use crate::ast::Node;
use crate::class;
use crate::Error;

const MAX_GROUP_DEPTH: usize = 128;
const MAX_REPEAT_COUNT: u32 = 10_000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flags {
    pub ignore_case: bool,
    pub multi_line: bool,
    pub dot_all: bool,
}

pub fn parse(pattern: &str, flags: Flags) -> Result<(Node, usize), Error> {
    let mut parser = Parser { pattern, chars: pattern.char_indices().collect(), cursor: 0, flags, capture_count: 0, depth: 0 };
    let node = parser.alternation()?;
    if parser.cursor < parser.chars.len() {
        return Err(parser.error("unbalanced parenthesis"));
    }
    Ok((node, parser.capture_count))
}

enum SetItem {
    Char(char),
    Perl(PerlClass),
}

struct Parser<'a> {
    pattern: &'a str,
    chars: Vec<(usize, char)>,
    cursor: usize,
    flags: Flags,
    capture_count: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn byte_offset(&self) -> usize {
        if self.cursor < self.chars.len() { self.chars[self.cursor].0 } else { self.pattern.len() }
    }

    fn error(&self, reason: &str) -> Error {
        Error { at: self.byte_offset(), reason: reason.to_string() }
    }

    fn error_at(&mut self, cursor: usize, reason: &str) -> Error {
        self.cursor = cursor;
        self.error(reason)
    }

    fn peek(&self) -> Option<char> {
        self.peek_ahead(0)
    }

    fn peek_ahead(&self, distance: usize) -> Option<char> {
        self.chars.get(self.cursor + distance).map(|&(_, character)| character)
    }

    fn next(&mut self) -> Option<char> {
        let character = self.peek()?;
        self.cursor += 1;
        Some(character)
    }

    fn eat(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    fn literal(&self, character: char) -> Node {
        if self.flags.ignore_case && character.is_ascii_alphabetic() {
            Node::Class(class::of_char(character, true))
        } else {
            Node::Char(character)
        }
    }

    fn perl_class(&self, class: PerlClass) -> Node {
        Node::Class(class::from_ranges(Vec::new(), vec![class], false, false))
    }

    fn alternation(&mut self) -> Result<Node, Error> {
        let mut branches = vec![self.concatenation()?];
        while self.eat('|') {
            branches.push(self.concatenation()?);
        }
        Ok(if branches.len() == 1 { branches.pop().unwrap_or(Node::Empty) } else { Node::Alternation(branches) })
    }

    fn concatenation(&mut self) -> Result<Node, Error> {
        let mut items = Vec::new();
        while !matches!(self.peek(), None | Some('|') | Some(')')) {
            let Some(atom) = self.atom()? else { continue };
            items.push(self.repetition_of(atom)?);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap_or(Node::Empty),
            _ => Node::Concatenation(items),
        })
    }

    fn atom(&mut self) -> Result<Option<Node>, Error> {
        let start = self.cursor;
        let Some(character) = self.next() else { return Ok(None) };
        let node = match character {
            '(' => return self.group(),
            '[' => self.set()?,
            '.' => Node::Class(class::any(self.flags.dot_all)),
            '^' => Node::Assertion(if self.flags.multi_line { Assertion::LineStart } else { Assertion::TextStart }),
            '$' => Node::Assertion(if self.flags.multi_line { Assertion::LineEnd } else { Assertion::TextEndOrFinalNewline }),
            '\\' => self.escape()?,
            '*' | '+' | '?' => return Err(self.error_at(start, "nothing to repeat")),
            '{' => {
                self.cursor = start;
                if self.counted_repetition()?.is_some() {
                    return Err(self.error_at(start, "nothing to repeat"));
                }
                self.cursor = start + 1;
                Node::Char('{')
            }
            other => self.literal(other),
        };
        Ok(Some(node))
    }

    fn repetition_of(&mut self, atom: Node) -> Result<Node, Error> {
        let start = self.cursor;
        let (min, max) = match self.peek() {
            Some('*') => {
                self.cursor += 1;
                (0, None)
            }
            Some('+') => {
                self.cursor += 1;
                (1, None)
            }
            Some('?') => {
                self.cursor += 1;
                (0, Some(1))
            }
            Some('{') => match self.counted_repetition()? {
                Some(bounds) => bounds,
                None => {
                    self.cursor = start;
                    return Ok(atom);
                }
            },
            _ => return Ok(atom),
        };
        if let Node::Assertion(_) = atom {
            return Err(self.error_at(start, "nothing to repeat"));
        }
        let greedy = !self.eat('?');
        if self.peek() == Some('+') {
            return Err(self.error("possessive quantifiers are not supported"));
        }
        let after_quantifier = self.cursor;
        let repeated_again = match self.peek() {
            Some('*') | Some('+') | Some('?') => true,
            Some('{') => self.counted_repetition()?.is_some(),
            _ => false,
        };
        self.cursor = after_quantifier;
        if repeated_again {
            return Err(self.error("multiple repeat"));
        }
        Ok(Node::Repetition { node: Box::new(atom), min, max, greedy })
    }

    fn counted_repetition(&mut self) -> Result<Option<(u32, Option<u32>)>, Error> {
        let start = self.cursor;
        self.cursor += 1;
        if self.peek() == Some('}') {
            return Ok(None);
        }
        let low = self.repeat_count()?;
        let high = if self.eat(',') { self.repeat_count()? } else { low };
        if !self.eat('}') {
            return Ok(None);
        }
        let min = low.unwrap_or(0);
        if let Some(max) = high {
            if max < min {
                return Err(self.error_at(start, "min repeat greater than max repeat"));
            }
        }
        Ok(Some((min, high)))
    }

    fn repeat_count(&mut self) -> Result<Option<u32>, Error> {
        let mut count: Option<u32> = None;
        while let Some(digit) = self.peek().and_then(|character| character.to_digit(10)) {
            let value = count.unwrap_or(0).saturating_mul(10).saturating_add(digit);
            if value > MAX_REPEAT_COUNT {
                return Err(self.error("repeat count is too large"));
            }
            count = Some(value);
            self.cursor += 1;
        }
        Ok(count)
    }

    fn group(&mut self) -> Result<Option<Node>, Error> {
        self.depth += 1;
        if self.depth > MAX_GROUP_DEPTH {
            return Err(self.error("groups nest too deeply"));
        }
        let flags_outside = self.flags;
        let group = self.group_after_parenthesis();
        let only_sets_flags = matches!(group, Ok(None));
        if !only_sets_flags {
            self.flags = flags_outside;
        }
        self.depth -= 1;
        group
    }

    fn group_after_parenthesis(&mut self) -> Result<Option<Node>, Error> {
        if !self.eat('?') {
            return self.capture().map(Some);
        }
        let kind = self.peek();
        match kind {
            Some(':') => {
                self.cursor += 1;
                self.group_contents().map(Some)
            }
            Some('=') | Some('!') => {
                self.cursor += 1;
                let node = self.group_contents()?;
                Ok(Some(Node::Lookaround { node: Box::new(node), ahead: true, negated: kind == Some('!') }))
            }
            Some('<') if matches!(self.peek_ahead(1), Some('=') | Some('!')) => {
                let negated = self.peek_ahead(1) == Some('!');
                self.cursor += 2;
                let node = self.group_contents()?;
                Ok(Some(Node::Lookaround { node: Box::new(node), ahead: false, negated }))
            }
            Some('P') if self.peek_ahead(1) == Some('<') => {
                self.cursor += 2;
                self.named_capture()
            }
            Some('<') => {
                self.cursor += 1;
                self.named_capture()
            }
            Some('#') => {
                while let Some(character) = self.next() {
                    if character == ')' {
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

    fn capture(&mut self) -> Result<Node, Error> {
        self.capture_count += 1;
        let index = self.capture_count;
        let node = self.group_contents()?;
        Ok(Node::Capture { index, node: Box::new(node) })
    }

    fn named_capture(&mut self) -> Result<Option<Node>, Error> {
        let mut name_is_empty = true;
        loop {
            match self.next() {
                Some('>') if !name_is_empty => break,
                Some(character) if character == '_' || character.is_alphanumeric() => name_is_empty = false,
                _ => return Err(self.error("bad character in group name")),
            }
        }
        self.capture().map(Some)
    }

    fn flag_group(&mut self) -> Result<Option<Node>, Error> {
        let mut turning_on = true;
        let mut flags = self.flags;
        loop {
            let Some(character) = self.next() else { return Err(self.error("missing -, : or )")) };
            match character {
                'i' => flags.ignore_case = turning_on,
                'm' => flags.multi_line = turning_on,
                's' => flags.dot_all = turning_on,
                'u' => {}
                '-' if turning_on => turning_on = false,
                ':' => {
                    let flags_outside = self.flags;
                    self.flags = flags;
                    let node = self.group_contents();
                    self.flags = flags_outside;
                    return node.map(Some);
                }
                ')' if turning_on => {
                    self.flags = flags;
                    return Ok(None);
                }
                'a' | 'L' | 'x' => {
                    let flag = self.cursor - 1;
                    return Err(self.error_at(flag, "this flag is not supported"));
                }
                _ => {
                    let flag = self.cursor - 1;
                    return Err(self.error_at(flag, "unknown flag"));
                }
            }
        }
    }

    fn group_contents(&mut self) -> Result<Node, Error> {
        let node = self.alternation()?;
        if !self.eat(')') {
            return Err(self.error("missing ), unterminated subpattern"));
        }
        Ok(node)
    }

    fn escape(&mut self) -> Result<Node, Error> {
        let Some(character) = self.peek() else { return Err(self.error("bad escape (end of pattern)")) };
        let node = match character {
            'd' => self.perl_class(PerlClass::Digit),
            'D' => self.perl_class(PerlClass::NotDigit),
            'w' => self.perl_class(PerlClass::Word),
            'W' => self.perl_class(PerlClass::NotWord),
            's' => self.perl_class(PerlClass::Space),
            'S' => self.perl_class(PerlClass::NotSpace),
            'b' => Node::Assertion(Assertion::WordBoundary),
            'B' => Node::Assertion(Assertion::NotWordBoundary),
            'A' => Node::Assertion(Assertion::TextStart),
            'Z' => Node::Assertion(Assertion::TextEnd),
            '1'..='9' => return Err(self.error("backreferences are not supported")),
            _ => {
                let escaped = self.escaped_char()?;
                return Ok(self.literal(escaped));
            }
        };
        self.cursor += 1;
        Ok(node)
    }

    fn escaped_char(&mut self) -> Result<char, Error> {
        let start = self.cursor;
        let Some(character) = self.next() else { return Err(self.error("bad escape (end of pattern)")) };
        let escaped = match character {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\u{c}',
            'v' => '\u{b}',
            'a' => '\u{7}',
            '0' => self.octal_after_zero(),
            'x' => self.hex_char(2, start)?,
            'u' => self.hex_char(4, start)?,
            'U' => self.hex_char(8, start)?,
            other if other.is_ascii_alphanumeric() => return Err(self.error_at(start, "bad escape")),
            other => other,
        };
        Ok(escaped)
    }

    fn octal_after_zero(&mut self) -> char {
        let mut value = 0u32;
        for _ in 0..2 {
            let Some(digit) = self.peek().and_then(|character| character.to_digit(8)) else { break };
            value = value * 8 + digit;
            self.cursor += 1;
        }
        char::from_u32(value).unwrap_or('\0')
    }

    fn hex_char(&mut self, digit_count: usize, start: usize) -> Result<char, Error> {
        let mut value = 0u32;
        for _ in 0..digit_count {
            match self.next().and_then(|character| character.to_digit(16)) {
                Some(digit) => value = value.wrapping_mul(16).wrapping_add(digit),
                None => return Err(self.error_at(start, "incomplete escape")),
            }
        }
        match char::from_u32(value) {
            Some(character) => Ok(character),
            None => Err(self.error_at(start, "bad escape: not a character")),
        }
    }

    fn set(&mut self) -> Result<Node, Error> {
        let start = self.cursor;
        let negated = self.eat('^');
        let mut ranges = Vec::new();
        let mut perl_classes = Vec::new();
        let mut is_first_item = true;
        loop {
            let Some(character) = self.next() else { return Err(self.error_at(start, "unterminated character set")) };
            if character == ']' && !is_first_item {
                break;
            }
            is_first_item = false;
            let low = match self.set_item(character)? {
                SetItem::Perl(class) => {
                    perl_classes.push(class);
                    continue;
                }
                SetItem::Char(low) => low,
            };
            let starts_range = self.peek() == Some('-') && self.peek_ahead(1).is_some() && self.peek_ahead(1) != Some(']');
            if !starts_range {
                ranges.push((low, low));
                continue;
            }
            self.cursor += 1;
            let high = match self.next() {
                Some(character) => self.set_item(character)?,
                None => SetItem::Char(low),
            };
            match high {
                SetItem::Char(high) if high >= low => ranges.push((low, high)),
                _ => return Err(self.error("bad character range")),
            }
        }
        Ok(Node::Class(class::from_ranges(ranges, perl_classes, negated, self.flags.ignore_case)))
    }

    fn set_item(&mut self, character: char) -> Result<SetItem, Error> {
        if character == '\\' { self.set_escape() } else { Ok(SetItem::Char(character)) }
    }

    fn set_escape(&mut self) -> Result<SetItem, Error> {
        let class = match self.peek() {
            Some('d') => PerlClass::Digit,
            Some('D') => PerlClass::NotDigit,
            Some('w') => PerlClass::Word,
            Some('W') => PerlClass::NotWord,
            Some('s') => PerlClass::Space,
            Some('S') => PerlClass::NotSpace,
            Some('b') => {
                self.cursor += 1;
                return Ok(SetItem::Char('\u{8}'));
            }
            _ => return Ok(SetItem::Char(self.escaped_char()?)),
        };
        self.cursor += 1;
        Ok(SetItem::Perl(class))
    }
}
