//! How the dictionary biases decoding (DESIGN §1.2): an Aho-Corasick trie over token ids in which a token that
//! continues a dictionary phrase earns a bonus added to its logit.

use std::collections::{HashMap, VecDeque};
use std::fmt;

use crate::entry::Entry;
use crate::ln::{MAX_DEPTH, ln_depth};
use crate::text::{fold, upper1};
use crate::tokenizer::{Tokenizer, UNKNOWN_TOKEN, VOCABULARY_SIZE};

/// The blank's row in the joint network's token logits.
pub const BLANK: u32 = VOCABULARY_SIZE as u32;

/// The token logits the decision reads: the vocabulary's rows, then the blank.
pub const LOGIT_ROWS: usize = VOCABULARY_SIZE + 1;

/// α, the overall weight.
const ALPHA: f64 = 1.414;
/// C, the score of a phrase's first token.
const CONTEXT_SCORE: f64 = 1.0;
/// D, how much each further token of a phrase adds, logarithmically.
const DEPTH_SCALING: f64 = 3.0;

/// A token sequence the decoder is biased towards, and how strongly.
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    /// Token ids, each below 1024.
    pub tokens: Vec<u32>,
    /// Finite and positive.
    pub strength: f32,
}

/// The phrases `entries` boost. Each entry gives up to four surfaces, without repeats and in this order: its text,
/// the fold, `upper1` of the text, and each U+0020-separated word through `upper1`. A surface that encodes with
/// `<unk>` is skipped. A sequence two surfaces share keeps the larger strength. Sequences are in first-seen order.
pub fn phrases(entries: &[Entry], tokenizer: &Tokenizer) -> Vec<Phrase> {
    let mut found: Vec<Phrase> = Vec::new();
    let mut index: HashMap<Vec<u32>, usize> = HashMap::new();
    for entry in entries {
        for surface in surfaces(entry.text()) {
            let tokens = tokenizer.encode(&surface);
            if tokens.is_empty() || tokens.contains(&UNKNOWN_TOKEN) {
                continue;
            }
            match index.get(&tokens) {
                Some(&at) => found[at].strength = found[at].strength.max(entry.strength()),
                None => {
                    index.insert(tokens.clone(), found.len());
                    found.push(Phrase {
                        tokens,
                        strength: entry.strength(),
                    });
                }
            }
        }
    }
    found
}

fn surfaces(text: &str) -> Vec<String> {
    let each_word = text.split(' ').map(upper1).collect::<Vec<_>>().join(" ");
    let mut surfaces: Vec<String> = Vec::with_capacity(4);
    for surface in [text.to_owned(), fold(text), upper1(text), each_word] {
        if !surfaces.contains(&surface) {
            surfaces.push(surface);
        }
    }
    surfaces
}

/// Where the decoder is in the graph: how much of which phrases the tokens emitted so far continue. Each graph's
/// states are its own; a state from another graph is taken as some state of this one, never as an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BiasState(u32);

impl BiasState {
    /// Before any phrase has started: where every chunk's decode begins.
    pub const ROOT: BiasState = BiasState(0);
}

/// Where a token leads, and the bonus it earns there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// The state after the token.
    pub state: BiasState,
    /// What the token's logit gains: `α · score` of the new state, 0 at the root and for the blank.
    pub bonus: f32,
}

/// A phrase that cannot be a path in the graph: empty, longer than 256 tokens, with a token of 1024 or more, or with a
/// strength that is not finite and positive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidPhrase {
    /// Its position in the list.
    pub index: usize,
}

impl fmt::Display for InvalidPhrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "phrase {} is empty, longer than {MAX_DEPTH} tokens, has a token outside the vocabulary, or a bad strength",
            self.index
        )
    }
}

impl std::error::Error for InvalidPhrase {}

/// The bias graph of one set of phrases. Immutable once built, so one graph serves every decode of a dictionary
/// snapshot; the decoder carries its own [`BiasState`].
#[derive(Clone, Debug)]
pub struct BiasGraph {
    /// Where each state's transitions start in `edges`; one more entry than there are states.
    edge_start: Vec<u32>,
    /// Each state's transitions, sorted by token: `(token, destination)`.
    edges: Vec<(u32, u32)>,
    /// The root's transitions by token, 0 where there is none, for the common case of a step from the root.
    root: Vec<u32>,
    /// Each state's failure link: its longest proper suffix that is also a state.
    fail: Vec<u32>,
    /// What reaching each state earns: `α · score`, computed in f64.
    bonus: Vec<f32>,
}

impl BiasGraph {
    /// The graph of `phrases`, whatever their order. No phrases make a graph in which nothing earns a bonus. Fails on
    /// the first phrase that is empty, has more than 256 tokens, has a token of 1024 or more, or a strength that is
    /// not finite and positive.
    ///
    /// Each state `n` at depth `d` has `σ(n)`, the largest strength of the phrases through it, and
    /// `score(n) = max(σ(n) · (C + D · ln d), score(fail(n)))` in `f64`, with α = 1.414, C = 1 and D = 3, and ln d
    /// read from a fixed table of correctly rounded values rather than computed, so every platform gives the same
    /// bits. A state's bonus is `α · score(n)` rounded once to `f32`.
    pub fn new(phrases: &[Phrase]) -> Result<BiasGraph, InvalidPhrase> {
        let mut children: Vec<HashMap<u32, u32>> = vec![HashMap::new()];
        let mut depth: Vec<u32> = vec![0];
        let mut sigma: Vec<f64> = vec![0.0];
        for (index, phrase) in phrases.iter().enumerate() {
            let valid = !phrase.tokens.is_empty()
                && phrase.tokens.len() <= MAX_DEPTH
                && phrase.strength.is_finite()
                && phrase.strength > 0.0
                && phrase.tokens.iter().all(|&t| t < BLANK);
            if !valid {
                return Err(InvalidPhrase { index });
            }
            let strength = f64::from(phrase.strength);
            let mut node = 0usize;
            for &token in &phrase.tokens {
                let next = match children[node].get(&token) {
                    Some(&next) => next as usize,
                    None => {
                        let next = children.len();
                        children.push(HashMap::new());
                        depth.push(depth[node] + 1);
                        sigma.push(0.0);
                        children[node].insert(token, next as u32);
                        next
                    }
                };
                sigma[next] = sigma[next].max(strength);
                node = next;
            }
        }

        let states = children.len();
        let mut fail = vec![0u32; states];
        let mut score = vec![0f64; states];
        // Breadth first, so a failure link and its score are final before a deeper state reads them.
        let mut queue: VecDeque<usize> = children[0].values().map(|&c| c as usize).collect();
        while let Some(node) = queue.pop_front() {
            // Every state is 1 to MAX_DEPTH deep: the root is never queued and longer phrases were refused.
            let ln = ln_depth(depth[node] as usize).unwrap_or(0.0);
            let own = sigma[node] * (CONTEXT_SCORE + DEPTH_SCALING * ln);
            score[node] = own.max(score[fail[node] as usize]);
            for (&token, &child) in &children[node] {
                fail[child as usize] = transition(&children, &fail, fail[node] as usize, token);
                queue.push_back(child as usize);
            }
        }

        let mut edge_start = Vec::with_capacity(states + 1);
        let mut edges = Vec::with_capacity(states.saturating_sub(1));
        for node in &children {
            edge_start.push(edges.len() as u32);
            let mut out: Vec<(u32, u32)> = node.iter().map(|(&t, &c)| (t, c)).collect();
            out.sort_unstable();
            edges.extend(out);
        }
        edge_start.push(edges.len() as u32);
        let mut root = vec![0u32; VOCABULARY_SIZE];
        for (&token, &child) in &children[0] {
            root[token as usize] = child;
        }
        let bonus = score.iter().map(|&s| (ALPHA * s) as f32).collect();
        Ok(BiasGraph {
            edge_start,
            edges,
            root,
            fail,
            bonus,
        })
    }

    /// Where `token` taken from `state` leads and what it earns. A non-blank token goes to the deepest state it
    /// reaches from `state` or from the first state on its failure chain with a transition on it, earning that
    /// state's bonus, or back to the root with nothing. The blank ([`BLANK`]) keeps the state and earns nothing. A
    /// token above the blank is one no phrase holds.
    pub fn step(&self, state: BiasState, token: u32) -> Step {
        if token == BLANK {
            return Step { state, bonus: 0.0 };
        }
        let mut current = self.known(state);
        loop {
            if let Some(next) = self.child(current, token) {
                return Step {
                    state: BiasState(next as u32),
                    bonus: self.bonus[next],
                };
            }
            if current == 0 {
                return Step {
                    state: BiasState::ROOT,
                    bonus: 0.0,
                };
            }
            current = self.fail[current] as usize;
        }
    }

    /// The token to emit from `state`: the argmax over rows 0…1024 of `f64(logit) + f64(bonus)`, where a row's bonus
    /// is what [`BiasGraph::step`] gives it and the blank's is 0. The first maximum wins: rows are scanned upward with
    /// a strict `>` from −∞, so a NaN logit never wins, and if no row beats −∞ the token is 0.
    pub fn decide(&self, state: BiasState, logits: &[f32; LOGIT_ROWS]) -> u32 {
        // Strict `>` from −∞, so a NaN never wins, even in row 0; when nothing beats −∞ the token is 0.
        let mut best = 0usize;
        let mut best_value = f64::NEG_INFINITY;
        for (row, &logit) in logits.iter().enumerate() {
            if f64::from(logit) > best_value {
                best = row;
                best_value = f64::from(logit);
            }
        }
        // Only tokens with a transition on the failure chain earn anything. A token's deepest transition carries its
        // bonus, and a shallower one for the same token never carries more, so trying every transition on the chain
        // finds the same maximum as trying every row.
        let mut node = self.known(state);
        loop {
            for &(token, child) in self.edges_of(node) {
                let value =
                    f64::from(logits[token as usize]) + f64::from(self.bonus[child as usize]);
                if value > best_value || (value == best_value && (token as usize) < best) {
                    best = token as usize;
                    best_value = value;
                }
            }
            if node == 0 {
                return best as u32;
            }
            node = self.fail[node] as usize;
        }
    }

    /// `state` as an index of this graph; a state from another graph is the root.
    fn known(&self, state: BiasState) -> usize {
        let index = state.0 as usize;
        if index < self.fail.len() { index } else { 0 }
    }

    fn edges_of(&self, node: usize) -> &[(u32, u32)] {
        &self.edges[self.edge_start[node] as usize..self.edge_start[node + 1] as usize]
    }

    fn child(&self, node: usize, token: u32) -> Option<usize> {
        if node == 0 {
            return self
                .root
                .get(token as usize)
                .filter(|&&c| c != 0)
                .map(|&c| c as usize);
        }
        let edges = self.edges_of(node);
        edges
            .binary_search_by_key(&token, |&(t, _)| t)
            .ok()
            .map(|at| edges[at].1 as usize)
    }
}

/// The deepest state `token` reaches from `state` or the first state on its failure chain with a transition on it.
fn transition(children: &[HashMap<u32, u32>], fail: &[u32], mut state: usize, token: u32) -> u32 {
    loop {
        if let Some(&next) = children[state].get(&token) {
            return next;
        }
        if state == 0 {
            return 0;
        }
        state = fail[state] as usize;
    }
}
