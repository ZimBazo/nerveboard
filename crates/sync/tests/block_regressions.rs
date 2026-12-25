//! Format-independent guarantees retained from the retired text runtime tests.
use nerveboard_sync::{
    Error,
    blocks::{Bias, Editor, Note, Selection, merge_snapshot},
};
use y_octo::{Doc, DocOptions, validate_update_v1};

fn range(editor: &Editor, from: u64, to: u64) -> Result<Selection, Error> {
    Ok(Selection {
        anchor: editor.note().anchor("p", from, Bias::Before)?,
        head: editor.note().anchor("p", to, Bias::Before)?,
    })
}

#[test]
fn three_independent_peers_share_seed_and_converge_with_duplicate_delivery() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    let mut b = Editor::new(Note::new()?, 2)?;
    let mut c = Editor::new(Note::new()?, 3)?;
    assert_eq!(a.note().snapshot()?, b.note().snapshot()?);
    let x = a.insert("p", 0, "А")?;
    let y = b.insert("p", 0, "Б")?;
    let z = c.insert("p", 0, "🚲")?;
    for (peer, packets) in [(&mut a, [&y, &z]), (&mut b, [&z, &x]), (&mut c, [&x, &y])] {
        for packet in packets {
            peer.apply(packet)?;
            peer.apply(packet)?;
        }
    }
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    assert_eq!(a.note().blocks()?, c.note().blocks()?);
    let mut letters: Vec<_> = a.note().block("p")?.unwrap().text.chars().collect();
    letters.sort();
    assert_eq!(letters, ['А', 'Б', '🚲']);
    let mut stored = Vec::new();
    for packet in [&z, &y, &x, &x] {
        validate_update_v1(packet)?;
        stored = merge_snapshot(&stored, packet)?;
    }
    validate_update_v1(&stored)?;
    let mut reopened = Editor::new(Note::from_snapshot(&stored)?, 4)?;
    assert_eq!(reopened.note().blocks()?, a.note().blocks()?);
    assert!(reopened.undo()?.is_none() && reopened.redo()?.is_none());
    Ok(())
}

#[test]
fn undo_clear_after_snapshot_merge_preserves_concurrent_emoji() -> Result<(), Error> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    seed.insert("p", 0, "А🚲Б")?;
    let base = seed.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&base)?, 2)?;
    let mut b = Editor::new(Note::from_snapshot(&base)?, 3)?;
    let (_, clear) = a.replace_selection(&range(&a, 0, 4)?, "")?.unwrap();
    let insert = b.insert("p", 3, "🚀")?;
    let stored = merge_snapshot(&merge_snapshot(&base, &clear)?, &insert)?;
    a.merge(&Note::from_snapshot(&stored)?)?;
    b.apply(&clear)?;
    let mut restored = Note::from_snapshot(&stored)?;
    assert_eq!(a.note().block("p")?.unwrap().text, "🚀");
    let undo = a.undo()?.unwrap();
    b.apply(&undo)?;
    restored.apply(&undo)?;
    let stored = merge_snapshot(&stored, &undo)?;
    for note in [
        a.note(),
        b.note(),
        &restored,
        &Note::from_snapshot(&stored)?,
    ] {
        assert_eq!(note.block("p")?.unwrap().text, "А🚲🚀Б");
    }
    assert_eq!(
        Note::from_snapshot(&merge_snapshot(&stored, &b.undo()?.unwrap())?)?
            .block("p")?
            .unwrap()
            .text,
        "А🚲Б"
    );
    Ok(())
}

#[test]
fn unicode_replacements_are_one_step_each_and_roundtrip_through_server_merge() -> Result<(), Error>
{
    let mut a = Editor::new(Note::new()?, 1)?;
    let mut b = Editor::new(Note::new()?, 2)?;
    let mut stored = Note::new()?.snapshot()?;
    let versions = [
        "",
        "🦊Привет\n\nмир!\n",
        "🦊Приве́т\n\nмир!\n",
        "🦊Приве́т\r\n\n🌍!\n",
        "🦊Приве́т\r\n\n🌎!\n",
        "👩🏽‍💻Привет\nфинал 🛠️",
        "",
    ];
    for text in &versions[1..] {
        let len = a.note().block("p")?.unwrap().text.encode_utf16().count() as u64;
        let (_, packet) = a.replace_selection(&range(&a, 0, len)?, text)?.unwrap();
        b.apply(&packet)?;
        stored = merge_snapshot(&stored, &packet)?;
        assert_eq!(
            Note::from_snapshot(&stored)?.block("p")?.unwrap().text,
            *text
        );
        assert_eq!(a.note().blocks()?, b.note().blocks()?);
    }
    for text in versions.iter().rev().skip(1) {
        let undo = a.undo()?.unwrap();
        b.apply(&undo)?;
        stored = merge_snapshot(&stored, &undo)?;
        assert_eq!(
            Note::from_snapshot(&stored)?.block("p")?.unwrap().text,
            *text
        );
        assert_eq!(a.note().blocks()?, b.note().blocks()?);
    }
    assert!(a.undo()?.is_none() && b.undo()?.is_none());
    Ok(())
}

#[test]
fn insertion_after_deletion_does_not_resend_the_delete_set() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    let mut b = Editor::new(Note::new()?, 2)?;
    b.apply(&a.insert("p", 0, "начало конец")?)?;
    let (_, delete) = a.replace_selection(&range(&a, 6, 12)?, "")?.unwrap();
    let insert = a.insert("p", 0, "!")?;
    b.apply(&insert)?;
    assert_eq!(b.note().block("p")?.unwrap().text, "!начало конец");
    b.apply(&delete)?;
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    Ok(())
}

#[test]
fn malformed_truncated_hidden_and_erased_state_preserve_document_and_history() -> Result<(), Error>
{
    let mut a = Editor::new(Note::new()?, 1)?;
    let packet = a.insert("p", 0, "целая заметка")?;
    let current = a.note().snapshot()?;
    let selection = range(&a, 1, 3)?;
    a.set_selection(Some(selection.clone()))?;
    let mut trailing = packet.clone();
    trailing.push(0);
    let map = DocOptions::from_identity(126, String::new()).build();
    map.get_or_create_map("p")?.insert("key".into(), "hidden")?;
    let hidden = map.encode_update_v1()?;
    let erased = Doc::try_from_binary_v1(&current)?;
    erased.get_or_create_array("roots")?.remove(0, 1)?;
    let erased = erased.encode_update_v1()?;
    for bad in [
        b"garbage".as_slice(),
        &[],
        &[255; 16],
        &trailing,
        &hidden,
        &erased,
    ]
    .into_iter()
    .chain((1..packet.len()).map(|len| &packet[..len]))
    {
        assert!(merge_snapshot(&current, bad).is_err());
        assert!(a.apply(bad).is_err());
        if !bad.is_empty() {
            assert!(Note::from_snapshot(bad).is_err());
            assert!(merge_snapshot(bad, &packet).is_err());
        }
        assert_eq!(a.note().snapshot()?, current);
        assert_eq!(a.selection(), Some(&selection));
        assert!(a.can_undo() && !a.can_redo());
    }
    a.undo()?.unwrap();
    assert_eq!(a.note().block("p")?.unwrap().text, "");
    Ok(())
}
