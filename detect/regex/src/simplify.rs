use crate::ast::Node;
use crate::class;

const MAX_TRIE_DEPTH: usize = 64;

pub fn simplify(node: Node) -> Node {
    match node {
        Node::Capture { index, node } => Node::Capture { index, node: Box::new(simplify(*node)) },
        Node::Concatenation(items) => Node::Concatenation(items.into_iter().map(simplify).collect()),
        Node::Repetition { node, min, max, greedy } => Node::Repetition { node: Box::new(simplify(*node)), min, max, greedy },
        Node::Lookaround { node, ahead, negated } => Node::Lookaround { node: Box::new(simplify(*node)), ahead, negated },
        Node::Alternation(branches) => {
            let branches: Vec<Node> = branches.into_iter().map(simplify).collect();
            match trie_of_literal_words(&branches) {
                Some(trie) => trie,
                None => Node::Alternation(branches),
            }
        }
        other => other,
    }
}

#[derive(Clone)]
struct LiteralChar<'nodes> {
    members: Vec<char>,
    node: &'nodes Node,
}

fn literal_char(node: &Node) -> Option<LiteralChar<'_>> {
    let members = match node {
        Node::Char(character) => vec![*character],
        Node::Class(class) => class::small_members(class)?,
        _ => return None,
    };
    Some(LiteralChar { members, node })
}

fn literal_word(node: &Node) -> Option<Vec<LiteralChar<'_>>> {
    match node {
        Node::Empty => Some(Vec::new()),
        Node::Concatenation(items) => items.iter().map(literal_char).collect(),
        other => literal_char(other).map(|character| vec![character]),
    }
}

struct Trie<'nodes> {
    priority_of_word_ending_here: Option<usize>,
    children: Vec<(LiteralChar<'nodes>, Trie<'nodes>)>,
    lowest_priority: usize,
    highest_priority: usize,
}

impl<'nodes> Trie<'nodes> {
    fn new(priority: usize) -> Trie<'nodes> {
        Trie { priority_of_word_ending_here: None, children: Vec::new(), lowest_priority: priority, highest_priority: priority }
    }

    fn insert(&mut self, word: &[LiteralChar<'nodes>], priority: usize) -> bool {
        self.lowest_priority = self.lowest_priority.min(priority);
        self.highest_priority = self.highest_priority.max(priority);
        let Some((first, rest)) = word.split_first() else {
            if self.priority_of_word_ending_here.is_none() {
                self.priority_of_word_ending_here = Some(priority);
            }
            return true;
        };
        for (character, child) in self.children.iter_mut() {
            if character.members == first.members {
                return child.insert(rest, priority);
            }
            let overlaps_sibling = character.members.iter().any(|member| first.members.contains(member));
            if overlaps_sibling {
                return false;
            }
        }
        let mut child = Trie::new(priority);
        let inserted = child.insert(rest, priority);
        self.children.push((first.clone(), child));
        inserted
    }

    fn to_node(&self, depth: usize) -> Option<Node> {
        if depth > MAX_TRIE_DEPTH {
            return None;
        }
        let mut options: Vec<(usize, Node)> = Vec::new();
        for (character, child) in &self.children {
            if let Some(ending) = self.priority_of_word_ending_here {
                let ending_falls_between_longer_words = child.lowest_priority < ending && ending < child.highest_priority;
                if ending_falls_between_longer_words {
                    return None;
                }
            }
            let node = match child.to_node(depth + 1)? {
                Node::Empty => character.node.clone(),
                Node::Concatenation(mut items) => {
                    items.insert(0, character.node.clone());
                    Node::Concatenation(items)
                }
                rest => Node::Concatenation(vec![character.node.clone(), rest]),
            };
            options.push((child.lowest_priority, node));
        }
        if let Some(ending) = self.priority_of_word_ending_here {
            options.push((ending, Node::Empty));
        }
        options.sort_by(|left, right| left.0.cmp(&right.0));
        let mut nodes: Vec<Node> = options.into_iter().map(|(_, node)| node).collect();
        Some(if nodes.len() == 1 { nodes.pop().unwrap_or(Node::Empty) } else { Node::Alternation(nodes) })
    }
}

fn trie_of_literal_words(branches: &[Node]) -> Option<Node> {
    let words: Vec<Vec<LiteralChar<'_>>> = branches.iter().map(literal_word).collect::<Option<Vec<_>>>()?;
    let mut root = Trie::new(0);
    for (priority, word) in words.iter().enumerate() {
        if !root.insert(word, priority) {
            return None;
        }
    }
    let no_shared_first_char = root.children.len() == words.len();
    if no_shared_first_char {
        return None;
    }
    root.to_node(0)
}
