use super::{InlineTask, TASK_WIDTH};
use gpui::{LineLayout, Pixels, WrapBoundary, WrappedLine, WrappedLineLayout, px};
use icu_segmenter::{GraphemeClusterSegmenter, LineSegmenter};
use std::{collections::HashSet, sync::Arc};

/// Replace each object's advance in paint order, leaving GPUI's cached layout alone.
pub(super) fn reserve(shaped: &mut WrappedLine, tasks: &[InlineTask], width: Pixels) {
    let objects: HashSet<_> = tasks.iter().map(|task| task.byte).collect();
    let old = &shaped.unwrapped_layout;
    let mut runs = old.runs.clone();
    let mut shift = px(0.);
    let mut object = None;
    for run in &mut runs {
        let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
        for glyph in &mut glyphs {
            if let Some((index, right)) = object
                && glyph.index != index
            {
                shift = right - glyph.position.x;
                object = None;
            }
            glyph.position.x += shift;
            if object.is_none() && objects.contains(&glyph.index) {
                object = Some((glyph.index, glyph.position.x + TASK_WIDTH));
            }
        }
        run.glyphs = gpui::ShapedGlyphs::from_vec(glyphs);
    }
    let layout = LineLayout {
        width: object.map_or(old.width + shift, |(_, right)| right),
        runs,
        ..**old
    };
    let mut wrapped = WrappedLineLayout {
        unwrapped_layout: Arc::new(layout),
        wrap_width: Some(width),
        wrap_boundaries: Default::default(),
    };
    if wrapped.unwrapped_layout.width > width {
        // Like GPUI inline elements, attach objects to adjacent words. Only the
        // segmentation input changes; byte offsets and literal U+FFFC survive.
        let mut text = shaped.text.to_string();
        for byte in objects {
            text.replace_range(byte..byte + '\u{fffc}'.len_utf8(), "aaa");
        }
        wrap(&mut wrapped, &text, width);
    }
    **shaped = Arc::new(wrapped);
}

/// LineWrapper measures individual characters in one font. Use the advances
/// already shaped across all weights, fallback fonts and inline objects instead.
fn wrap(wrapped: &mut WrappedLineLayout, text: &str, width: Pixels) {
    let layout = &wrapped.unwrapped_layout;
    let mut breaks = LineSegmenter::new_for_non_complex_scripts(Default::default())
        .segment_str(text)
        .peekable();
    let mut graphemes = GraphemeClusterSegmenter::new().segment_str(text).peekable();
    // A break needs both a grapheme start and a real glyph. Consume each
    // boundary once, skipping repeated or backwards indices in paint order.
    let mut clusters = layout
        .runs
        .iter()
        .enumerate()
        .flat_map(|(run_ix, run)| {
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(glyph_ix, glyph)| (WrapBoundary { run_ix, glyph_ix }, glyph))
        })
        .filter(|(_, glyph)| {
            while graphemes.next_if(|i| *i < glyph.index).is_some() {}
            glyph.index < text.len() && graphemes.next_if_eq(&glyph.index).is_some()
        })
        .peekable();

    let mut left = px(0.);
    let mut word = None;
    clusters.next(); // Never break before the first cluster.
    while let Some((boundary, glyph)) = clusters.next() {
        let x = glyph.position.x;
        if x <= left {
            continue;
        }
        while breaks.next_if(|i| *i < glyph.index).is_some() {}
        if breaks.next_if_eq(&glyph.index).is_some() {
            word = Some((boundary, x));
        }
        let right = clusters
            .peek()
            .map_or(layout.width, |(_, next)| next.position.x);
        if right - left > width {
            let (at, origin) = word
                .take()
                .filter(|(_, start)| right - *start <= width)
                .unwrap_or((boundary, x));
            wrapped.wrap_boundaries.push(at);
            left = origin;
        }
    }
}
