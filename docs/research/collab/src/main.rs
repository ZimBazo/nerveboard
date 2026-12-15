//! Воспроизводимые проверки для docs/stack.md. Работают с репликами в памяти.

mod board;
mod moves;
mod perf;

use gpdoc_plugin::EditorConfig;
use gpdoc_plugin::prelude::{
    AttrSpec, AttrType, DocPos, Editor, Node, NodeSpec, Plugin, Selection,
};
use gpdoc_plugin_collaboration::{Collaboration, StateVector};
use gpdoc_plugin_paragraph::paragraph;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn paragraph_node(text: &str) -> Node {
    Node::textblock("paragraph", text)
}

fn new_doc(config: &EditorConfig, blocks: Vec<Node>) -> Result<Collaboration> {
    let editor = Editor::from_document(config, blocks)?;
    Ok(Collaboration::new(editor, "default")?)
}

fn restore(config: &EditorConfig, doc: &Collaboration) -> Result<Collaboration> {
    let bytes = doc.update_since(&StateVector::default())?;
    Ok(Collaboration::from_update(config, "default", &bytes)?)
}

fn text(doc: &Collaboration) -> String {
    doc.editor().document().root().text_content()
}

fn note() -> Result<()> {
    let reference = Plugin::<()>::new("resource_ref", |p| {
        let attrs = [("resource_id".into(), AttrSpec::required(AttrType::String))];
        p.node(
            NodeSpec::block("resource_ref")
                .group("block")
                .attrs(attrs.into()),
        );
    });
    let config = EditorConfig::builder()
        .plugin(paragraph())
        .plugin(reference)
        .build()?;
    let id = "019535d9-3df7-79fb-b466-fa907fa17f9e";
    let link = Node::leaf("resource_ref", [("resource_id".into(), id.into())].into());
    let mut alice = new_doc(&config, vec![paragraph_node("План 🚲"), link.clone()])?;
    let basic = EditorConfig::builder().plugin(paragraph()).build()?;
    match restore(&basic, &alice) {
        Err(e) if e.to_string().contains("unknown node resource_ref") => {
            println!("Без объявления resource_ref получили {e}");
        }
        Err(e) => return Err(e),
        Ok(doc) => assert_eq!(doc.editor().document(), alice.editor().document()),
    }
    let mut bob = restore(&config, &alice)?;
    alice.select(Selection::caret(DocPos(1)))?;
    bob.select(Selection::caret(DocPos(5)))?;
    alice.edit(|e| e.insert_text("🚀 "))?;
    bob.edit(|e| e.insert_text(" доставки"))?;

    let for_bob = alice.update_since(&bob.state_vector())?;
    let for_alice = bob.update_since(&alice.state_vector())?;
    bob.apply_update(&for_bob)?;
    alice.apply_update(&for_alice)?;
    alice.apply_update(&for_alice)?;
    assert_eq!(text(&alice), "🚀 План доставки 🚲");
    assert_eq!(alice.editor().document(), bob.editor().document());

    let mut third = restore(&config, &alice)?;
    assert_eq!(third.editor().document(), bob.editor().document());
    let undo = alice.undo()?;
    bob.apply_update(&undo)?;
    third.apply_update(&undo)?;
    for peer in [&alice, &bob, &third] {
        assert_eq!(
            peer.editor().document().blocks(),
            &[paragraph_node("План доставки 🚲"), link.clone()]
        );
    }
    println!(
        "После повторной доставки, восстановления и Undo получили {}",
        third.editor().document().to_json()?
    );
    Ok(())
}

fn main() -> Result<()> {
    note()?;
    moves::run()?;
    board::run()?;
    if std::env::args().any(|arg| arg == "--bench") {
        perf::run()?;
    }
    Ok(())
}
