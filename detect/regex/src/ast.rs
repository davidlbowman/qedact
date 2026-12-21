use crate::class::Class;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Assertion {
    TextStart,
    TextEnd,
    LineStart,
    LineEnd,
    TextEndOrFinalNewline,
    WordBoundary,
    NotWordBoundary,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Empty,
    Char(char),
    Class(Class),
    Assertion(Assertion),
    Capture { index: usize, node: Box<Node> },
    Concatenation(Vec<Node>),
    Alternation(Vec<Node>),
    Repetition { node: Box<Node>, min: u32, max: Option<u32>, greedy: bool },
    Lookaround { node: Box<Node>, ahead: bool, negated: bool },
}
