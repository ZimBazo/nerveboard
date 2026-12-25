use super::format::{self, Kind, id, movement, pair};
use crate::Error;
use std::collections::{BTreeMap, HashMap, HashSet};
use y_octo::{Any, Doc, TextInsert, TypeIdentity, Value};

const ARRAYS: [&str; 5] = ["roots", "splits", "moves", "joins", "deletions"];

pub(super) fn array(doc: &Doc, name: &str) -> Result<Vec<Any>, Error> {
    doc.get_or_create_array(name)?
        .iter()
        .map(|item| match item {
            Value::Any(value) => Ok(value),
            _ => Err(Error::InvalidNote),
        })
        .collect()
}

// Keep the source and natural position even for hidden or inactive boundaries.
pub(super) type Positions = HashMap<String, (String, usize)>;

pub(super) fn validate(doc: &Doc) -> Result<Positions, Error> {
    use Error::InvalidNote;
    if doc.has_pending_updates() {
        return Err(Error::Incomplete);
    }
    let mut parts = Positions::new();
    let sources = doc.get_or_create_array("roots")?;
    let roots = array(doc, "roots")?;
    if roots.first() != Some(&Any::from("p")) || doc.get_state_vector().get(&0) != 1 {
        return Err(InvalidNote);
    }
    let mut units = roots.len() as u128;
    // Visible text runs already identify their owner. Looking up an offset
    // for every formatting anchor would walk the source for each record.
    let mut visible = BTreeMap::new();
    for (index, root) in roots.iter().enumerate() {
        let Any::String(source) = root else {
            return Err(InvalidNote);
        };
        let item = sources
            .relative_position(index as u64, 0)?
            .item
            .ok_or(InvalidNote)?;
        let expected = if item.client == 0 {
            "p".to_owned()
        } else {
            id(item.client, item.clock)
        };
        if *source != expected || parts.insert(source.clone(), (source.clone(), 0)).is_some() {
            return Err(InvalidNote);
        }
        let text = doc.get_or_create_text(source)?;
        let mut pos = 0;
        for run in text.identity_runs()? {
            if !run.attributes.is_empty() {
                return Err(InvalidNote);
            }
            let len = match &run.insert {
                TextInsert::Text(text) => text.encode_utf16().count(),
                TextInsert::Embed(ids) => ids.len(),
            };
            units += len as u128;
            visible.insert(
                (run.id.client, run.id.clock),
                (run.id.clock + len as u64, source.as_str()),
            );
            if let TextInsert::Embed(ids) = run.insert {
                for (offset, marker) in ids.into_iter().enumerate() {
                    let Any::String(marker) = marker else {
                        format::task_id(&marker).ok_or(InvalidNote)?;
                        continue;
                    };
                    pos += 1;
                    if marker != id(run.id.client, run.id.clock + offset as u64)
                        || parts.insert(marker, (source.clone(), pos)).is_some()
                    {
                        return Err(InvalidNote);
                    }
                }
            }
        }
    }
    for key in doc.keys() {
        if let Some(block) = key.strip_prefix(format::KIND) {
            if !parts.contains_key(block) {
                return Err(InvalidNote);
            }
            for record in array(doc, &key)? {
                let Any::String(kind) = record else {
                    return Err(InvalidNote);
                };
                Kind::decode(&kind).ok_or(InvalidNote)?;
                units += 1;
            }
        } else if let Some(source) = key.strip_prefix(format::BOLD) {
            if !matches!(parts.get(source), Some((_, 0))) {
                return Err(InvalidNote);
            }
            let target = TypeIdentity::Root(source.to_owned());
            for record in array(doc, &key)? {
                let (start, end, _) = format::bold_record(&record).ok_or(InvalidNote)?;
                for anchor in [start, end] {
                    let owner = anchor.item.and_then(|id| {
                        let (_, &(end, owner)) = visible
                            .range((id.client, 0)..=(id.client, id.clock))
                            .next_back()?;
                        (id.clock < end).then_some(owner)
                    });
                    // Deleted anchors and document edges still need y-octo's resolver.
                    let valid = match owner {
                        Some(owner) => owner == source,
                        None => doc
                            .resolve_relative_position(&anchor, false)
                            .is_some_and(|pos| pos.r#type == target),
                    };
                    if !valid {
                        return Err(InvalidNote);
                    }
                }
                units += 1;
            }
        } else if !ARRAYS.contains(&key.as_str()) && !matches!(parts.get(&key), Some((_, 0))) {
            return Err(InvalidNote);
        }
    }
    let mut active = HashSet::new();
    for split in array(doc, "splits")? {
        let Any::String(id) = split else {
            return Err(InvalidNote);
        };
        if !matches!(parts.get(&id), Some((_, 1..))) || !active.insert(id) {
            return Err(InvalidNote);
        }
        units += 1;
    }
    let valid_range = |value: &Any| {
        let Some((left, end)) = pair(value) else {
            return false;
        };
        let (Some((a, i)), Some((b, j))) = (parts.get(left), parts.get(end)) else {
            return false;
        };
        // The source ID doubles as the trailing boundary.
        a == b && (*j == 0 || i < j)
    };
    for value in array(doc, "moves")? {
        let (before, ranges) = movement(&value).ok_or(InvalidNote)?;
        if before.is_some_and(|id| !parts.contains_key(id)) || !ranges.iter().all(valid_range) {
            return Err(InvalidNote);
        }
        units += 1;
    }
    for value in array(doc, "deletions")? {
        if !valid_range(&value) {
            return Err(InvalidNote);
        }
        units += 1;
    }
    for value in array(doc, "joins")? {
        let (left, right) = pair(&value).ok_or(InvalidNote)?;
        if !parts.contains_key(left) || !parts.contains_key(right) {
            return Err(InvalidNote);
        }
        units += 1;
    }

    // V1 can hide map entries and formatting from the list/text readers.
    let clocks: u128 = doc
        .get_state_vector()
        .iter()
        .map(|(_, &n)| u128::from(n))
        .sum();
    let deleted: u128 = doc
        .get_delete_sets()
        .values()
        .flatten()
        .map(|range| u128::from(range.end - range.start))
        .sum();
    if clocks.checked_sub(deleted) != Some(units) {
        return Err(InvalidNote);
    }
    Ok(parts)
}
