use y_octo::{Doc, Map, Value};

use crate::Result;

fn shape(doc: &Doc) -> Result<Map> {
    let value = doc
        .get_or_create_map("shapes")?
        .get("shape-1")
        .expect("Нет фигуры");
    Ok(value.to_map().expect("Ожидалась карта свойств фигуры"))
}

fn exchange(a: &mut Doc, b: &mut Doc) -> Result<()> {
    let for_a = b.encode_state_as_update_v1(&a.get_state_vector())?;
    let for_b = a.encode_state_as_update_v1(&b.get_state_vector())?;
    a.apply_update_from_binary_v1(for_a)?;
    b.apply_update_from_binary_v1(for_b)?;
    Ok(())
}

pub fn run() -> Result<()> {
    let mut alice = Doc::new();
    let mut shapes = alice.get_or_create_map("shapes")?;
    let mut object = alice.create_map()?;
    shapes.insert("shape-1".into(), object.clone())?;
    object.insert("xy".into(), "0,0")?;
    object.insert("color".into(), "blue")?;
    let mut bob = Doc::new();
    bob.apply_update_from_binary_v1(alice.encode_update_v1()?)?;

    shape(&alice)?.insert("xy".into(), "120,36")?;
    shape(&bob)?.insert("color".into(), "green")?;
    exchange(&mut alice, &mut bob)?;
    for replica in [&alice, &bob] {
        assert_eq!(shape(replica)?.get("xy"), Some(Value::from("120,36")));
        assert_eq!(shape(replica)?.get("color"), Some(Value::from("green")));
    }
    shapes.remove("shape-1");
    shape(&bob)?.insert("color".into(), "red")?;
    exchange(&mut alice, &mut bob)?;
    for replica in [&alice, &bob] {
        assert!(!replica.get_or_create_map("shapes")?.contains_key("shape-1"));
    }
    println!(
        "Сдвиг и смена цвета совместились. Повторная смена цвета не вернула удалённую фигуру."
    );
    Ok(())
}
