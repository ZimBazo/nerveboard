//! Pure projection of validated v1 records, also used by the editing prototype.
use super::{Block, Error, Kind, format};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use y_octo::{Any, RelativePosition, TextInsert};

#[derive(PartialEq, Eq)]
pub(super) struct Fragment {
    pub id: String,
    pub source: String,
    pub start: u64,
    pub text: String,
    pub tasks: Vec<(u64, uuid::Uuid)>,
    // Next marker, or the source ID for the end of the text.
    pub end: String,
}

impl Fragment {
    fn new(id: &str, source: &str, start: u64) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            start,
            text: String::new(),
            tasks: Vec::new(),
            end: source.into(),
        }
    }

    pub fn read(
        source: &str,
        runs: impl IntoIterator<Item = TextInsert>,
    ) -> Result<Vec<Self>, Error> {
        let mut fragments = Vec::new();
        let mut part = Fragment::new(source, source, 0);
        let mut offset = 0;
        for insert in runs {
            match insert {
                TextInsert::Text(text) => {
                    offset += text.encode_utf16().count() as u64;
                    part.text.push_str(&text);
                }
                TextInsert::Embed(values) => {
                    for value in values {
                        let Any::String(id) = value else {
                            let task = format::task_id(&value).ok_or(Error::InvalidNote)?;
                            part.tasks.push((offset, task));
                            offset += 1;
                            part.text.push('\u{fffc}');
                            continue;
                        };
                        let start = part.start + offset + 1;
                        part.end = id.clone();
                        fragments.push(part);
                        part = Fragment::new(&id, source, start);
                        offset = 0;
                    }
                }
            }
        }
        fragments.push(part);
        Ok(fragments)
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
        moves: Vec<Any>,
        deletions: Vec<Any>,
        joins: Vec<Any>,
    ) -> Self {
        let natural: Vec<_> = fragments.iter().map(|p| p.id.clone()).collect();
        let parts: HashMap<_, _> = fragments.into_iter().map(|p| (p.id.clone(), p)).collect();
        debug_assert_eq!(parts.len(), natural.len());
        let active: HashSet<_> = splits.into_iter().collect();
        // Ranges use immutable source boundaries. A concurrent cut inside a
        // range changes neither its extent nor its position in the move.
        let expand = |range: &Any| {
            let (start, end) = format::pair(range).expect("validated range");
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
        let deleted: HashSet<_> = deletions.iter().flat_map(&expand).collect();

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
            let (before, ranges) = format::movement(&movement).expect("validated move");
            for id in ranges.iter().flat_map(expand) {
                positions.move_before(&id, before.unwrap_or_default());
            }
        }

        let joins: HashSet<_> = joins
            .iter()
            .map(|join| format::pair(join).expect("validated join"))
            .collect();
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
                if joins.contains(&(left.end.as_str(), head.as_str())) {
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

    pub(super) fn visible_parts(&self, block: &str) -> Option<&Vec<String>> {
        self.blocks.iter().find(|parts| parts[0] == block)
    }

    fn ranges(&self, parts: &[String]) -> impl Iterator<Item = Any> {
        parts
            .iter()
            .map(|id| format::encode_pair(id, &self.parts[id].end))
    }

    pub(super) fn deletions(&self, blocks: &[&str]) -> Result<Vec<Any>, Error> {
        let mut selected: HashSet<_> = blocks.iter().copied().collect();
        if selected.is_empty() || selected.len() != blocks.len() {
            return Err(Error::InvalidUpdate);
        }
        let mut ranges = Vec::new();
        for parts in &self.blocks {
            if selected.remove(parts[0].as_str()) {
                ranges.extend(self.ranges(parts));
            }
        }
        if !selected.is_empty() {
            return Err(Error::InvalidUpdate);
        }
        Ok(ranges)
    }

    pub(super) fn movement(&self, block: &str, before: Option<&str>) -> Result<Any, Error> {
        let range = self.move_range(&[block], before)?;
        Ok(self.move_record(range, before))
    }

    pub(super) fn move_range(
        &self,
        blocks: &[&str],
        before: Option<&str>,
    ) -> Result<Range<usize>, Error> {
        let first = *blocks.first().ok_or(Error::InvalidUpdate)?;
        let start = self
            .blocks
            .iter()
            .position(|parts| parts[0] == first)
            .ok_or(Error::InvalidUpdate)?;
        let range = start..start + blocks.len();
        let rows = self.blocks.get(range.clone()).ok_or(Error::InvalidUpdate)?;
        // Check every head, including the interior of the selected range.
        // A stale group must never pick up an intervening block.
        if !rows
            .iter()
            .map(|parts| parts[0].as_str())
            .eq(blocks.iter().copied())
            || before.is_some_and(|id| blocks.contains(&id) || self.visible_parts(id).is_none())
        {
            return Err(Error::InvalidUpdate);
        }
        Ok(range)
    }

    pub(super) fn move_record(&self, range: Range<usize>, before: Option<&str>) -> Any {
        let mut record = vec![before.map_or(Any::Null, Any::from)];
        for parts in &self.blocks[range] {
            record.extend(self.ranges(parts));
        }
        Any::Array(record)
    }

    // Bind the trailing edge, so a later split keeps the join on the tail.
    pub(super) fn join(&self, left: &[String], right: &str) -> Any {
        format::encode_pair(&self.parts[left.last().unwrap()].end, right)
    }

    pub(super) fn join_previous(&self, right: &str) -> Result<Any, Error> {
        let pair = self
            .blocks
            .windows(2)
            .find(|pair| pair[1][0] == right)
            .ok_or(Error::InvalidUpdate)?;
        Ok(self.join(&pair[0], right))
    }

    pub fn render<'a>(
        &self,
        parts: &[String],
        kind: Kind,
        number: Option<usize>,
        bold: impl Fn(&str) -> Result<&'a [bool], Error>,
    ) -> Result<Block, Error> {
        let mut block = Block {
            id: parts[0].clone(),
            kind,
            number,
            text: String::new(),
            tasks: Vec::new(),
            bold: Vec::new(),
        };
        let mut base = 0;
        for id in parts {
            let part = &self.parts[id];
            block
                .tasks
                .extend(part.tasks.iter().map(|(at, task)| (base + at, *task)));
            block.text.push_str(&part.text);
            let start = part.start as usize;
            let len = part.len() as usize;
            let flags = &bold(&part.source)?[start..start + len];
            for run in flags.chunk_by(|a, b| a == b) {
                let end = base + run.len() as u64;
                if run[0] {
                    if let Some(last) = block.bold.last_mut().filter(|last| last.end == base) {
                        last.end = end;
                    } else {
                        block.bold.push(base..end);
                    }
                }
                base = end;
            }
        }
        Ok(block)
    }
}

// A position often occurs in many records. Resolve it once per source.
pub(super) fn apply_bold(
    records: Vec<Any>,
    mut resolve: impl FnMut(&RelativePosition) -> Option<u64>,
    mut apply: impl FnMut(Range<usize>, bool),
) -> Result<HashMap<RelativePosition, usize>, Error> {
    let mut positions = HashMap::new();
    let mut index = |anchor: RelativePosition| -> Result<usize, Error> {
        if let Some(&at) = positions.get(&anchor) {
            return Ok(at);
        }
        let at = resolve(&anchor).ok_or(Error::InvalidNote)? as usize;
        positions.insert(anchor, at);
        Ok(at)
    };
    for value in records {
        let (start, end, enabled) = format::bold_record(&value).ok_or(Error::InvalidNote)?;
        let (start, end) = (index(start)?, index(end)?);
        if start <= end {
            apply(start..end, enabled);
        }
    }
    Ok(positions)
}
