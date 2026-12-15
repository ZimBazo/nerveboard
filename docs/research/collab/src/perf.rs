use std::time::{Duration, Instant};

use gpdoc_plugin::EditorConfig;
use gpdoc_plugin::prelude::{DocPos, Selection};
use gpdoc_plugin_collaboration::{Collaboration, StateVector};
use gpdoc_plugin_paragraph::paragraph;

use crate::{Result, new_doc, paragraph_node};

fn percentiles(mut samples: Vec<Duration>) -> (f64, f64) {
    samples.sort_unstable();
    let ms = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.0;
    (ms(50), ms(95))
}

pub fn run() -> Result<()> {
    let config = EditorConfig::builder().plugin(paragraph()).build()?;
    println!("Абзацы | байты | локально p50/p95, мс | удалённо p50/p95, мс");
    for n in [10, 100, 500, 1000, 2000] {
        let blocks = (0..n)
            .map(|i| paragraph_node(&format!("{i:04} {}", "Доставка ".repeat(10))))
            .collect();
        let mut a = new_doc(&config, blocks)?;
        let seed = a.update_since(&StateVector::default())?;
        let mut b = Collaboration::from_update(&config, "default", &seed)?;
        a.select(Selection::caret(DocPos(1)))?;
        let mut local = vec![];
        let mut remote = vec![];
        for i in 0..45 {
            let start = Instant::now();
            let (_, bytes) = a.edit(|e| e.insert_text("я"))?;
            let t_local = start.elapsed();
            let start = Instant::now();
            b.apply_update(&bytes)?;
            let t_remote = start.elapsed();
            if i >= 5 {
                local.push(t_local);
                remote.push(t_remote);
            }
        }
        assert_eq!(a.editor().document(), b.editor().document());
        let (l50, l95) = percentiles(local);
        let (r50, r95) = percentiles(remote);
        println!(
            "{n:>6} | {:>5} | {l50:.3}/{l95:.3} | {r50:.3}/{r95:.3}",
            seed.len()
        );
    }
    Ok(())
}
