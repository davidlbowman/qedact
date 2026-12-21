//! The tree that the parser builds. Flags are already applied: case folding is in the classes,
//! and `^`, `$` and `.` have their final meaning.

use crate::class::Class;

/// An assertion about the position between two characters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// `\A`, or `^` without the multi-line flag.
    Start,
    /// `\Z`.
    End,
    /// `^` with the multi-line flag: the start, or just after `\n`.
    LineStart,
    /// `$` with the multi-line flag: the end, or just before `\n`.
    LineEnd,
    /// `$` without it: the end, or just before a `\n` that ends the text.
    EndOrFinalNewline,
    /// `\b`.
    Word,
    /// `\B`.
    NotWord,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Empty,
    Char(char),
    Class(Class),
    Look(Look),
    /// A capturing group, numbered from 1.
    Capture(usize, Box<Node>),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat { node: Box<Node>, min: u32, max: Option<u32>, greedy: bool },
    /// `(?=..)`, `(?!..)`, `(?<=..)` or `(?<!..)`.
    Around { node: Box<Node>, ahead: bool, negated: bool },
}
