//! Rewrites that keep what a tree matches but make it cheaper to run.
//!
//! An alternation of literal words, like the hundreds of top-level domains in a URL pattern,
//! becomes a trie, so that the VM follows one branch per shared prefix and not one per word.
//! Leftmost-first order is kept: the rewrite is skipped wherever a trie can't keep it.

use crate::ast::Node;

/// How deeply a trie may nest before the rewrite is skipped.
const MAX_TRIE_DEPTH: usize = 64;

/// Applies the rewrites throughout `node`.
pub fn simplify(node: Node) -> Node {
    match node {
        Node::Capture(i, inner) => Node::Capture(i, Box::new(simplify(*inner))),
        Node::Concat(items) => Node::Concat(items.into_iter().map(simplify).collect()),
        Node::Repeat { node, min, max, greedy } => Node::Repeat { node: Box::new(simplify(*node)), min, max, greedy },
        Node::Around { node, ahead, negated } => Node::Around { node: Box::new(simplify(*node)), ahead, negated },
        Node::Alt(branches) => {
            let branches: Vec<Node> = branches.into_iter().map(simplify).collect();
            match trie(&branches) {
                Some(node) => node,
                None => Node::Alt(branches),
            }
        }
        other => other,
    }
}

/// One character of a literal word: the characters it may be, and the node that matches it.
#[derive(Clone)]
struct Atom {
    members: Vec<char>,
    node: Node,
}

fn atom(node: &Node) -> Option<Atom> {
    let members = match node {
        Node::Char(c) => vec![*c],
        Node::Class(class) => class.members()?,
        _ => return None,
    };
    Some(Atom { members, node: node.clone() })
}

/// The atoms of a branch that is a literal word.
fn word(node: &Node) -> Option<Vec<Atom>> {
    match node {
        Node::Empty => Some(Vec::new()),
        Node::Concat(items) => items.iter().map(atom).collect(),
        other => atom(other).map(|a| vec![a]),
    }
}

struct Trie {
    /// The priority of the word that ends here, if one does.
    end: Option<usize>,
    children: Vec<(Atom, Trie)>,
    /// The lowest and highest priority of the words below and at this node.
    lowest: usize,
    highest: usize,
}

impl Trie {
    fn new(priority: usize) -> Trie {
        Trie { end: None, children: Vec::new(), lowest: priority, highest: priority }
    }

    /// Adds a word; gives `false` if one of its atoms overlaps a sibling without being equal.
    fn insert(&mut self, atoms: &[Atom], priority: usize) -> bool {
        self.lowest = self.lowest.min(priority);
        self.highest = self.highest.max(priority);
        let Some((first, rest)) = atoms.split_first() else {
            if self.end.is_none() {
                self.end = Some(priority);
            }
            return true;
        };
        for (a, child) in self.children.iter_mut() {
            if a.members == first.members {
                return child.insert(rest, priority);
            }
            if a.members.iter().any(|c| first.members.contains(c)) {
                return false;
            }
        }
        let mut child = Trie::new(priority);
        let ok = child.insert(rest, priority);
        self.children.push((first.clone(), child));
        ok
    }

    /// The tree for this node, or `None` if a word ending here falls between the priorities of
    /// longer words, which no order of branches can express.
    fn build(&self, depth: usize) -> Option<Node> {
        if depth > MAX_TRIE_DEPTH {
            return None;
        }
        let mut options: Vec<(usize, Node)> = Vec::new();
        for (a, child) in &self.children {
            if let Some(end) = self.end {
                if child.lowest < end && end < child.highest {
                    return None;
                }
            }
            let rest = child.build(depth + 1)?;
            let node = match rest {
                Node::Empty => a.node.clone(),
                Node::Concat(mut items) => {
                    items.insert(0, a.node.clone());
                    Node::Concat(items)
                }
                other => Node::Concat(vec![a.node.clone(), other]),
            };
            options.push((child.lowest, node));
        }
        if let Some(end) = self.end {
            options.push((end, Node::Empty));
        }
        options.sort_by(|a, b| a.0.cmp(&b.0));
        let mut nodes: Vec<Node> = options.into_iter().map(|(_, n)| n).collect();
        Some(if nodes.len() == 1 { nodes.pop().unwrap_or(Node::Empty) } else { Node::Alt(nodes) })
    }
}

/// A trie for an alternation of literal words, if that is what it is and a trie keeps its order.
fn trie(branches: &[Node]) -> Option<Node> {
    let words: Vec<Vec<Atom>> = branches.iter().map(word).collect::<Option<Vec<_>>>()?;
    let mut root = Trie::new(0);
    for (priority, atoms) in words.iter().enumerate() {
        if !root.insert(atoms, priority) {
            return None;
        }
    }
    if root.children.len() == words.len() {
        // No two words share a first character: nothing to gain.
        return None;
    }
    root.build(0)
}
