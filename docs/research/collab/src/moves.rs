use std::collections::BTreeMap;

use gpdoc_plugin::EditorConfig;
use gpdoc_plugin::prelude::{DocPos, Edit, Selection};
use gpdoc_plugin_collaboration::Collaboration;
use gpdoc_plugin_paragraph::paragraph;
use y_octo::{Any, Doc, Value};

use crate::{Result, new_doc, paragraph_node, restore, text};

fn type_in_a(doc: &mut Collaboration) -> Result<Vec<u8>> {
    doc.select(Selection::caret(DocPos(2)))?;
    let (_, update) = doc.edit(|ed| ed.insert_text("!"))?;
    Ok(update)
}

fn delete_insert(config: &EditorConfig) -> Result<String> {
    let blocks = ["A", "B", "C"].map(paragraph_node);
    let mut alice = new_doc(config, blocks.to_vec())?;
    let mut bob = restore(config, &alice)?;
    let (_, moved) = alice.edit(|ed| {
        // У абзаца из одной буквы три позиции с учётом границ узла.
        let mut tx = ed.transaction();
        tx.push(Edit::ReplaceNodes {
            range: DocPos(0)..DocPos(3),
            nodes: vec![],
        });
        tx.push(Edit::ReplaceNodes {
            range: DocPos(6)..DocPos(6),
            nodes: vec![blocks[0].clone()],
        });
        ed.apply(tx)
    })?;
    let typed = type_in_a(&mut bob)?;
    assert_eq!(text(&alice), "BCA");
    assert_eq!(text(&bob), "A!BC");
    alice.apply_update(&typed)?;
    bob.apply_update(&moved)?;
    assert_eq!(alice.editor().document(), bob.editor().document());
    Ok(text(&bob))
}

struct Page {
    order: Doc,
    sections: BTreeMap<&'static str, Collaboration>,
}

impl Page {
    fn render(&self) -> Result<String> {
        let mut ranks: Vec<_> = self.order.get_or_create_map("rank")?.entries().collect();
        ranks.sort_by_key(|(_, value)| match value {
            Value::Any(Any::Integer(rank)) => *rank,
            _ => panic!("Ожидалась целочисленная позиция секции"),
        });
        Ok(ranks
            .iter()
            .map(|(id, _)| text(&self.sections[id.as_str()]))
            .collect())
    }
}

fn stable_ids(config: &EditorConfig) -> Result<String> {
    let mut alice = Page {
        order: Doc::new(),
        sections: BTreeMap::new(),
    };
    let mut bob = Page {
        order: Doc::new(),
        sections: BTreeMap::new(),
    };
    let mut ranks = alice.order.get_or_create_map("rank")?;
    for (id, label, rank) in [("s1", "A", 10), ("s2", "B", 20), ("s3", "C", 30)] {
        ranks.insert(id.into(), rank)?;
        let section = new_doc(config, vec![paragraph_node(label)])?;
        bob.sections.insert(id, restore(config, &section)?);
        alice.sections.insert(id, section);
    }
    bob.order
        .apply_update_from_binary_v1(alice.order.encode_update_v1()?)?;

    ranks.insert("s1".into(), 40)?;
    let typed = type_in_a(bob.sections.get_mut("s1").unwrap())?;
    assert_eq!(alice.render()?, "BCA");
    assert_eq!(bob.render()?, "A!BC");
    let moved = alice
        .order
        .encode_state_as_update_v1(&bob.order.get_state_vector())?;
    alice.sections.get_mut("s1").unwrap().apply_update(&typed)?;
    bob.order.apply_update_from_binary_v1(moved)?;
    let result = bob.render()?;
    assert_eq!(alice.render()?, result);
    Ok(result)
}

pub fn run() -> Result<()> {
    let config = EditorConfig::builder().plugin(paragraph()).build()?;
    let reinserted = delete_insert(&config)?;
    let reordered = stable_ids(&config)?;
    println!(
        "После удаления и вставки получили {reinserted}, при смене позиции по ID получили {reordered}"
    );
    assert_eq!(reordered, "BCA!");
    Ok(())
}
