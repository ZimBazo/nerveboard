use nerveboard_core::{MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use nerveboard_sync::blocks::{Editor, Note};
use y_octo::{Any, Doc, DocOptions};

use super::{ServerMessage, merge_update};

fn writer(snapshot: &[u8]) -> Doc {
    let mut doc = DocOptions::from_identity(2, String::new()).build();
    doc.apply_update_from_binary_v1(snapshot).unwrap();
    doc
}

fn refused(current: &[u8], packet: &[u8], code: &str) {
    let before = current.to_vec();
    let bytes = packet.to_vec();
    match merge_update(current, packet).unwrap_err() {
        ServerMessage::Error { error } => assert_eq!(error.code, code),
        other => panic!("expected {code}, got {other:?}"),
    }
    assert_eq!(current, before);
    assert_eq!(packet, bytes);
}

#[test]
fn empty_storage_opens_and_merges_the_common_paragraph_but_not_an_empty_packet() {
    let stored = Vec::new();
    let initial = crate::resources::snapshot_update(stored.clone()).unwrap();
    assert_eq!(initial, Note::new().unwrap().snapshot().unwrap());
    assert!(!initial.is_empty());
    assert!(stored.is_empty());
    let mut left = Editor::new(Note::from_snapshot(&initial).unwrap(), 3).unwrap();
    let mut right = Editor::new(Note::from_snapshot(&initial).unwrap(), 4).unwrap();
    let first = left.insert("p", 0, "Я").unwrap();
    let second = right.insert("p", 0, "🚲").unwrap();
    let accepted = merge_update(&stored, &first).unwrap();
    refused(&stored, &[], "invalid_update");
    refused(&accepted, &[], "invalid_update");
    let merged = merge_update(&accepted, &second).unwrap();
    assert_eq!(merge_update(&merged, &first).unwrap(), merged);
    let note = Note::from_snapshot(&merged).unwrap();
    assert_eq!(note.block_ids().unwrap(), ["p"]);
    let text = note.block("p").unwrap().unwrap().text;
    assert!(text == "Я🚲" || text == "🚲Я");
    assert_eq!(
        crate::resources::snapshot_update(merged.clone()).unwrap(),
        merged
    );
}

#[test]
fn codec_schema_and_incomplete_refusals_leave_the_accepted_state_intact() {
    let seed = Note::new().unwrap().snapshot().unwrap();
    let mut editor = Editor::new(Note::from_snapshot(&seed).unwrap(), 3).unwrap();
    let good = editor.insert("p", 0, "accepted").unwrap();
    let current = merge_update(&seed, &good).unwrap();
    let doc = writer(&current);
    let state = doc.get_state_vector();
    doc.get_or_create_text("p")
        .unwrap()
        .insert(0, "partial")
        .unwrap();
    doc.get_or_create_array("moves")
        .unwrap()
        .push(Any::from("bad"))
        .unwrap();
    let bad_schema = doc.encode_state_as_update_v1(&state).unwrap();

    let mut missing = Editor::new(Note::new().unwrap(), 5).unwrap();
    let dependency = missing.insert("p", 0, "missing").unwrap();
    let incomplete = missing.insert("p", 1, "dependent").unwrap();
    let mut trailing = good.clone();
    trailing.push(1);
    for packet in [
        vec![],
        vec![0xff],
        good[..good.len() - 1].to_vec(),
        trailing,
        bad_schema,
        // Valid Yjs V1 Y.Text "default", not the block schema.
        b"\x01\x01\x7e\x00\x04\x01\x07default\x01x\x00".to_vec(),
        incomplete.clone(),
    ] {
        refused(&current, &packet, "invalid_update");
        assert_eq!(
            Note::from_snapshot(&current)
                .unwrap()
                .block("p")
                .unwrap()
                .unwrap()
                .text,
            "accepted"
        );
    }
    refused(
        b"\x01\x01\x7e\x00\x04\x01\x07default\x01x\x00",
        &good,
        "invalid_update",
    );
    let next = merge_update(&current, &dependency).unwrap();
    assert!(merge_update(&next, &incomplete).is_ok());
    assert_eq!(merge_update(&current, &good).unwrap(), current);
}

#[test]
fn binary_packet_limit_is_inclusive_including_encoding_overhead() {
    let seed = Note::new().unwrap().snapshot().unwrap();
    let make = |n| {
        let doc = writer(&seed);
        let state = doc.get_state_vector();
        doc.get_or_create_text("p")
            .unwrap()
            .insert(0, "a".repeat(n))
            .unwrap();
        doc.encode_state_as_update_v1(&state).unwrap()
    };
    let overhead = make(MAX_UPDATE_BYTES).len() - MAX_UPDATE_BYTES;
    let exact = make(MAX_UPDATE_BYTES - overhead);
    let over = make(MAX_UPDATE_BYTES - overhead + 1);
    assert_eq!(exact.len(), MAX_UPDATE_BYTES);
    assert_eq!(over.len(), MAX_UPDATE_BYTES + 1);
    assert!(merge_update(&seed, &exact).is_ok());
    refused(&seed, &over, "invalid_update");
    refused(&seed, &vec![0; MAX_UPDATE_BYTES + 1], "invalid_update");
}

#[test]
fn merged_snapshot_limit_is_inclusive_and_maps_plus_one_to_page_full() {
    let seed = Note::new().unwrap().snapshot().unwrap();
    let make = |n| {
        let doc = writer(&seed);
        let mut text = doc.get_or_create_text("p").unwrap();
        text.insert(0, "a".repeat(n)).unwrap();
        let current = doc.encode_update_v1().unwrap();
        let state = doc.get_state_vector();
        text.insert(n as u64, "!").unwrap();
        (
            current,
            doc.encode_state_as_update_v1(&state).unwrap(),
            doc.encode_update_v1().unwrap(),
        )
    };
    let n = MAX_SNAPSHOT_BYTES - 1024;
    let overhead = make(n).2.len() - n;
    let (current, packet, full) = make(MAX_SNAPSHOT_BYTES - overhead);
    assert_eq!(full.len(), MAX_SNAPSHOT_BYTES);
    assert!(packet.len() < MAX_UPDATE_BYTES);
    assert_eq!(merge_update(&current, &packet).unwrap(), full);
    let (current, packet, over) = make(MAX_SNAPSHOT_BYTES - overhead + 1);
    assert_eq!(current.len(), MAX_SNAPSHOT_BYTES);
    assert_eq!(over.len(), MAX_SNAPSHOT_BYTES + 1);
    refused(&current, &packet, "page_full");
    refused(&over, &packet, "page_full");
    assert_eq!(
        Note::from_snapshot(&current).unwrap().snapshot().unwrap(),
        current
    );
}
