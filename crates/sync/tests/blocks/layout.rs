use super::Bias;
use std::collections::{HashMap, HashSet};

#[derive(PartialEq, Eq)]
pub(super) struct Fragment {
    pub id: String,
    pub source: String,
    pub start: u64,
    pub text: String,
    // Next marker, or the source ID for the end of the text.
    pub end: String,
}

impl Fragment {
    pub fn new(id: &str, source: &str, start: u64) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            start,
            text: String::new(),
            end: source.into(),
        }
    }

    // The trailing edge stays with the rightmost piece after a split.
    fn join(&self, right: &str) -> String {
        format!("{}:{right}", self.end)
    }

    pub fn len(&self) -> u64 {
        self.text.encode_utf16().count() as u64
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Layout {
    pub parts: HashMap<String, Fragment>,
    pub order: Vec<String>,
    pub deleted: HashSet<String>,
    pub blocks: Vec<Vec<String>>,
}

// Temporary links for replaying moves. Index zero represents the end of
// the list, so moving a head to the first or last position works the same.
struct Order<'a> {
    heads: &'a [String],
    index: HashMap<&'a str, usize>,
    prev: Vec<usize>,
    next: Vec<usize>,
}

impl<'a> Order<'a> {
    fn new(heads: &'a [String]) -> Self {
        let index = heads
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i + 1))
            .collect();
        Self {
            heads,
            index,
            prev: std::iter::once(heads.len()).chain(0..heads.len()).collect(),
            next: (1..=heads.len()).chain([0]).collect(),
        }
    }

    fn move_before(&mut self, id: &str, before: &str) {
        let Some(&i) = self.index.get(id) else { return };
        let target = self.index.get(before).copied().unwrap_or(0);
        if i == target {
            return;
        }

        self.next[self.prev[i]] = self.next[i];
        self.prev[self.next[i]] = self.prev[i];

        let left = self.prev[target];
        self.next[left] = i;
        self.prev[i] = left;
        self.next[i] = target;
        self.prev[target] = i;
    }

    fn ids(&self) -> impl Iterator<Item = &String> {
        let mut i = self.next[0];
        (0..self.heads.len()).map(move |_| {
            let id = &self.heads[i - 1];
            i = self.next[i];
            id
        })
    }
}

impl Layout {
    pub fn build(
        fragments: Vec<Fragment>,
        splits: Vec<String>,
        moves: Vec<String>,
        deletions: Vec<String>,
        joins: Vec<String>,
    ) -> Self {
        let natural: Vec<_> = fragments.iter().map(|p| p.id.clone()).collect();
        let parts: HashMap<_, _> = fragments.into_iter().map(|p| (p.id.clone(), p)).collect();
        assert_eq!(parts.len(), natural.len(), "fragment IDs must be unique");
        let active: HashSet<_> = splits.into_iter().collect();
        // Ranges use immutable source boundaries. A concurrent cut inside a
        // range changes neither its extent nor its position in the move.
        let expand = |range: &str| {
            let (start, end) = range.split_once(':').unwrap();
            let mut ids = Vec::new();
            let mut next = start;
            while let Some(part) = parts.get(next) {
                ids.push(part.id.clone());
                if part.end == end || part.end == part.source {
                    break;
                }
                next = &part.end;
            }
            ids
        };
        let deleted: HashSet<_> = deletions.iter().flat_map(|range| expand(range)).collect();

        // An undone cut is internal to a fragment. Its address is still
        // needed if the two sides have different deletion states.
        let mut groups = HashMap::new();
        let mut heads = Vec::new();
        for group in natural.chunk_by(|left, right| {
            parts[right].source != *right
                && !active.contains(right)
                && deleted.contains(left) == deleted.contains(right)
        }) {
            heads.push(group[0].clone());
            groups.insert(&group[0], group);
        }

        let mut positions = Order::new(&heads);
        for movement in moves {
            let mut fields = movement.split(',');
            let before = fields.next().unwrap();
            for id in fields.flat_map(expand) {
                positions.move_before(&id, before);
            }
        }

        let joins: HashSet<_> = joins.into_iter().collect();
        let mut blocks: Vec<Vec<String>> = Vec::new();
        let mut order = Vec::new();
        for head in positions.ids() {
            let group = groups[head];
            order.extend_from_slice(group);
            if deleted.contains(head) {
                continue;
            }
            if let Some(previous) = blocks.last_mut() {
                let left = &parts[previous.last().unwrap()];
                if joins.contains(&left.join(head)) {
                    previous.extend_from_slice(group);
                    continue;
                }
            }
            blocks.push(group.to_vec());
        }
        Self {
            parts,
            order,
            deleted,
            blocks,
        }
    }

    // Plain text cannot change boundaries. Follow only this source's
    // fragments, regardless of their current display order.
    pub fn insert_text(&mut self, source: &str, offset: u64, text: &str) {
        let added = text.encode_utf16().count() as u64;
        let mut id = source.to_owned();
        loop {
            let part = self.parts.get_mut(&id).unwrap();
            if part.start > offset {
                part.start += added;
            } else if offset <= part.start + part.len() {
                let mut units = offset - part.start;
                let mut byte = 0;
                for ch in part.text.chars() {
                    if units == 0 {
                        break;
                    }
                    units -= ch.len_utf16() as u64;
                    byte += ch.len_utf8();
                }
                part.text.insert_str(byte, text);
            }
            if part.end == source {
                break;
            }
            id.clone_from(&part.end);
        }
    }

    pub fn ranges(&self, block: &str) -> Vec<String> {
        self.block(block)
            .iter()
            .map(|id| format!("{id}:{}", self.parts[id].end))
            .collect()
    }

    // A join binds the trailing edge of the left part to the right start.
    pub fn join(&self, left: &[String], right: &str) -> String {
        self.parts[left.last().unwrap()].join(right)
    }

    fn block(&self, id: &str) -> &[String] {
        self.blocks.iter().find(|parts| parts[0] == id).unwrap()
    }

    pub fn position(&self, block: &str, mut at: u64, bias: Bias) -> (String, u64) {
        let parts = self.block(block);
        for (i, id) in parts.iter().enumerate() {
            let part = &self.parts[id];
            let len = part.len();
            if at < len || (at == len && (matches!(bias, Bias::Before) || i + 1 == parts.len())) {
                return (part.source.clone(), part.start + at);
            }
            at -= len;
        }
        panic!("offset outside block")
    }
}
