use gpdoc_plugin::EditorConfig;
use gpdoc_plugin::prelude::{DocPos, Selection};
use gpdoc_plugin_collaboration::Collaboration;
use gpdoc_plugin_paragraph::paragraph;
use nerveboard_sync::{Error, Note, merge_snapshot};
use y_octo::{Doc, validate_update_v1};

#[test]
fn independent_peers_share_the_seed_and_converge_in_any_order() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    let mut c = Note::from_snapshot(&[])?;
    assert_eq!(a.snapshot()?, b.snapshot()?);
    assert_eq!(a.text(), "");
    assert_eq!(a.edit("")?, None);
    assert_eq!(a.undo()?, None);

    let x = a.edit("А")?.unwrap();
    let y = b.edit("Б")?.unwrap();
    let z = c.edit("🚲")?.unwrap();
    a.apply(&y)?;
    a.apply(&z)?;
    b.apply(&z)?;
    b.apply(&x)?;
    c.apply(&x)?;
    c.apply(&y)?;
    c.apply(&y)?;
    assert_eq!(a.text(), b.text());
    assert_eq!(a.text(), c.text());
    let mut letters: Vec<_> = a.text().chars().collect();
    letters.sort();
    assert_eq!(letters, ['А', 'Б', '🚲']);

    let mut stored = Vec::new();
    for update in [&z, &y, &x, &x] {
        validate_update_v1(update)?;
        stored = merge_snapshot(&stored, update)?;
    }
    validate_update_v1(&stored)?;
    let mut restored = Note::from_snapshot(&stored)?;
    assert_eq!(restored.text(), a.text());
    assert_eq!(restored.undo()?, None);
    Ok(())
}

#[test]
fn offline_edits_and_personal_undo_survive_snapshot_roundtrips() -> Result<(), Error> {
    let mut author = Note::new();
    let first = author.edit("План 🚲")?.unwrap();
    let base = merge_snapshot(&[], &first)?;
    let mut a = Note::from_snapshot(&base)?;
    let mut b = Note::from_snapshot(&base)?;
    let x = a.edit("🚀 План 🚲")?.unwrap();
    let y = b.edit("План доставки 🚲")?.unwrap();
    let snapshot = merge_snapshot(&merge_snapshot(&base, &y)?, &x)?;
    let mut c = Note::from_snapshot(&snapshot)?;
    a.apply(&snapshot)?;
    b.apply(&x)?;
    for peer in [&a, &b, &c] {
        assert_eq!(peer.text(), "🚀 План доставки 🚲");
    }

    let revert = a.undo()?.unwrap();
    b.apply(&revert)?;
    c.apply(&revert)?;
    assert_eq!(a.undo()?, None);
    assert_eq!(c.undo()?, None);
    let stored = merge_snapshot(&snapshot, &revert)?;
    let mut reopened = Note::from_snapshot(&stored)?;
    reopened.apply(&x)?;
    for peer in [&a, &b, &c, &reopened] {
        assert_eq!(peer.text(), "План доставки 🚲");
    }
    let revert = b.undo()?.unwrap();
    a.apply(&revert)?;
    assert_eq!(a.text(), "План 🚲");
    Ok(())
}

#[test]
fn undoing_the_first_insertion_preserves_later_remote_typing() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    b.apply(&a.edit("AC")?.unwrap())?;
    a.apply(&b.edit("ABC")?.unwrap())?;
    b.apply(&a.undo()?.unwrap())?;
    assert_eq!(a.text(), "B");
    assert_eq!(b.text(), "B");
    Ok(())
}

#[test]
fn clearing_text_does_not_delete_a_concurrent_insertion() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    b.apply(&a.edit("я")?.unwrap())?;
    let clear = a.edit("")?.unwrap();
    let append = b.edit("я!")?.unwrap();
    a.apply(&append)?;
    b.apply(&clear)?;
    assert_eq!(a.text(), "!");
    assert_eq!(b.text(), "!");
    b.apply(&a.undo()?.unwrap())?;
    assert_eq!(a.text(), "я!");
    assert_eq!(b.text(), "я!");
    Ok(())
}

#[test]
fn undoing_a_clear_after_snapshot_merge_preserves_a_concurrent_emoji() -> Result<(), Error> {
    let base = merge_snapshot(&[], &Note::new().edit("А🚲Б")?.unwrap())?;
    let mut a = Note::from_snapshot(&base)?;
    let mut b = Note::from_snapshot(&base)?;
    let clear = a.edit("")?.unwrap();
    let insert = b.edit("А🚲🚀Б")?.unwrap();
    let stored = merge_snapshot(&merge_snapshot(&base, &clear)?, &insert)?;
    let mut restored = Note::from_snapshot(&stored)?;
    a.apply(&stored)?;
    b.apply(&clear)?;
    for peer in [&a, &b, &restored] {
        assert_eq!(peer.text(), "🚀");
    }

    let undo_clear = a.undo()?.unwrap();
    b.apply(&undo_clear)?;
    restored.apply(&undo_clear)?;
    let stored = merge_snapshot(&stored, &undo_clear)?;
    for peer in [&a, &b, &restored, &Note::from_snapshot(&stored)?] {
        assert_eq!(peer.text(), "А🚲🚀Б");
    }
    let stored = merge_snapshot(&stored, &b.undo()?.unwrap())?;
    assert_eq!(Note::from_snapshot(&stored)?.text(), "А🚲Б");
    Ok(())
}

#[test]
fn replacements_use_utf16_and_one_undo_step_per_call() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    let mut stored = Vec::new();
    let versions = [
        "",
        "🦊Привет\n\nмир!\n",
        "🦊Приве́т\n\nмир!\n",
        "🦊Приве́т\r\n\n🌍!\n",
        "🦊Приве́т\r\n\n🌎!\n",
        "👩🏽‍💻Привет\nфинал 🛠️",
        "",
    ];
    for &version in &versions[1..] {
        let change = a.edit(version)?.unwrap();
        assert_eq!(a.edit(version)?, None);
        b.apply(&change)?;
        stored = merge_snapshot(&stored, &change)?;
        assert_eq!(Note::from_snapshot(&stored)?.text(), version);
        assert_eq!(b.text(), version);
    }
    for &version in versions.iter().rev().skip(1) {
        let undo = a.undo()?.unwrap();
        b.apply(&undo)?;
        stored = merge_snapshot(&stored, &undo)?;
        assert_eq!(Note::from_snapshot(&stored)?.text(), version);
        assert_eq!(a.text(), version);
        assert_eq!(b.text(), version);
    }
    assert_eq!(a.undo()?, None);
    assert_eq!(b.undo()?, None);
    Ok(())
}

#[test]
fn rejected_edits_preserve_peer_changes_and_personal_undo() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    b.apply(&a.edit_limited("АБ", 256)?.unwrap())?;
    a.apply(&b.edit("А🚲Б")?.unwrap())?;
    let before = a.snapshot()?;
    assert_eq!(a.edit_limited("А🚲Б", 0)?, None);
    let clear = Note::from_snapshot(&before)?.edit("")?.unwrap();
    for text in ["", "очень длинная\nвставка 🚀"] {
        assert!(matches!(
            a.edit_limited(text, clear.len() - 1),
            Err(Error::UpdateTooLarge { .. })
        ));
        assert_eq!(a.snapshot()?, before);
        assert_eq!(a.text(), "А🚲Б");
    }

    b.apply(&a.edit_limited("А🚲Б!", 256)?.unwrap())?;
    assert_eq!(b.text(), "А🚲Б!");
    for expected in ["А🚲Б", "🚲"] {
        b.apply(&a.undo()?.unwrap())?;
        assert_eq!(a.text(), expected);
        assert_eq!(b.text(), expected);
    }
    assert_eq!(a.undo()?, None);
    Ok(())
}

#[test]
fn disjoint_changes_leave_the_middle_editable_and_off_the_wire() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    let middle = "Середина🦋\n".repeat(200);
    b.apply(&a.edit(&format!("a{middle}b"))?.unwrap())?;
    let ends = a.edit(&format!("A{middle}B"))?.unwrap();
    assert!(ends.len() < 128);
    let edited = middle.replacen('🦋', "🦋!", 1);
    let insert = b.edit(&format!("a{edited}b"))?.unwrap();
    a.apply(&insert)?;
    b.apply(&ends)?;
    assert_eq!(a.text(), b.text());
    assert_eq!(a.text(), format!("A{edited}B"));
    b.apply(&a.undo()?.unwrap())?;
    assert_eq!(b.text(), format!("a{edited}b"));
    Ok(())
}

#[test]
fn a_missing_predecessor_can_be_retried_without_persisting_a_partial_note() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    let first = a.edit("один")?.unwrap();
    let second = a.edit("один, два")?.unwrap();
    assert!(matches!(b.apply(&second), Err(Error::Incomplete)));
    assert!(matches!(
        merge_snapshot(&[], &second),
        Err(Error::Incomplete)
    ));
    assert!(Note::from_snapshot(&second).is_err());
    b.apply(&first)?;
    assert_eq!(b.text(), "один");
    b.apply(&second)?;
    let stored = merge_snapshot(&merge_snapshot(&[], &first)?, &second)?;
    assert_eq!(Note::from_snapshot(&stored)?.text(), "один, два");
    assert_eq!(b.text(), a.text());
    Ok(())
}

#[test]
fn insertion_after_deletion_does_not_resend_the_delete_set() -> Result<(), Error> {
    let mut a = Note::new();
    let mut b = Note::new();
    b.apply(&a.edit("начало конец")?.unwrap())?;
    let delete = a.edit("начало")?.unwrap();
    let insert = a.edit("!начало")?.unwrap();
    b.apply(&insert)?;
    assert_eq!(b.text(), "!начало конец");
    b.apply(&delete)?;
    assert_eq!(a.text(), b.text());
    Ok(())
}

#[test]
fn malformed_updates_are_rejected_without_changing_text_or_history() -> Result<(), Error> {
    let mut a = Note::new();
    let change = a.edit("целая заметка")?.unwrap();
    let current = a.snapshot()?;
    let mut trailing = change.clone();
    trailing.push(0);
    let other = Doc::new();
    other
        .get_or_create_text("other")?
        .insert(0, "wrong schema")?;
    let wrong = other.encode_update_v1()?;
    // V1 doesn't carry the root kind. Even with the expected name, a map is
    // not part of the note and must not be silently stored alongside the text.
    let map = Doc::new();
    map.get_or_create_map("default")?
        .insert("key".into(), "value")?;
    let hidden = map.encode_update_v1()?;
    let damaged = Doc::try_from_binary_v1(&current)?;
    damaged
        .get_or_create_xml_fragment("default")?
        .remove(0, 1)?;
    let erased = damaged.encode_update_v1()?;
    let bad = [
        b"garbage".as_slice(),
        &[],
        &[0xff; 16],
        &trailing,
        &wrong,
        &hidden,
        &erased,
    ];
    for bytes in bad
        .into_iter()
        .chain((1..change.len()).map(|len| &change[..len]))
    {
        assert!(merge_snapshot(&current, bytes).is_err());
        assert!(a.apply(bytes).is_err());
        if !bytes.is_empty() {
            assert!(Note::from_snapshot(bytes).is_err());
            assert!(merge_snapshot(bytes, &change).is_err());
        }
    }
    assert_eq!(a.snapshot()?, current);
    assert_eq!(a.text(), "целая заметка");
    assert!(a.undo()?.is_some());
    assert_eq!(a.text(), "");
    Ok(())
}

#[test]
fn headless_gpdoc_opens_snapshots_and_exchanges_text_deltas()
-> Result<(), Box<dyn std::error::Error>> {
    let config = EditorConfig::builder().plugin(paragraph()).build()?;
    let mut note = Note::new();
    let mut editor = Collaboration::from_update(&config, "default", &note.snapshot()?)?;
    editor.apply_update(&note.edit("План\n🚲")?.unwrap())?;
    assert_eq!(
        editor.editor().document().root().text_content(),
        note.text()
    );
    editor.select(Selection::caret(DocPos(5)))?;
    let (_, update) = editor.edit(|e| e.insert_text(" дня"))?;
    note.apply(&update)?;
    assert_eq!(note.text(), "План дня\n🚲");
    editor.apply_update(&note.undo()?.unwrap())?;
    assert_eq!(editor.editor().document().root().text_content(), " дня");
    Ok(())
}
