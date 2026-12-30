use super::{Arc, Issue, IssueStatus, Page, SPECTRUM, State, Studio, SvgRenderer, Uuid};

#[test]
fn spectrum_has_visible_color() {
    let image = SPECTRUM
        .to_image_data(SvgRenderer::new(Arc::new(())))
        .unwrap();
    let bytes = image.as_bytes(0).unwrap();
    let colors = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 60 && px[0].abs_diff(px[2]) > 24)
        .count();
    assert!(colors > 500, "{colors} color pixels");
}

#[test]
fn recent_notes_use_current_titles_and_skip_archived_or_missing_pages() {
    let space_id = Uuid::now_v7();
    let mut pages = ["Один", "Два", "Три", "Четыре", "Пять"].map(|title| Page {
        id: Uuid::now_v7(),
        space_id,
        title: title.into(),
        revision: 0,
        archived: false,
    });
    let mut studio = Studio::default();
    for index in [3, 4, 2, 3, 3] {
        studio.remember(&pages[index]);
    }
    pages[2].archived = true;
    pages[3].title = "Новая".into();
    let titles: Vec<_> = studio
        .pages(&pages[..4])
        .map(|page| page.title.as_str())
        .collect();
    assert_eq!(titles, ["Новая", "Один", "Два"]);
}

pub(super) fn issue(space_id: Uuid, due: Option<&str>) -> Issue {
    Issue {
        id: Uuid::now_v7(),
        space_id,
        title: "План".into(),
        key: "П-1".into(),
        version: 1,
        assignee: None,
        archived: false,
        status: IssueStatus::Todo,
        start_date: None,
        due_date: due.map(str::to_owned),
    }
}

#[test]
fn snapshot_filters_before_progress_and_orders_undated_tasks_last() {
    let space_id = Uuid::now_v7();
    let undated = issue(space_id, None);
    let done = Issue {
        status: IssueStatus::Done,
        ..issue(space_id, Some("2027-01-01"))
    };
    let first = issue(space_id, Some("2026-12-31"));
    let mut studio = Studio::default();
    studio.set_issues(
        space_id,
        vec![
            undated.clone(),
            done.clone(),
            first.clone(),
            Issue {
                archived: true,
                ..issue(space_id, None)
            },
            issue(Uuid::now_v7(), None),
        ],
    );
    let State::Ready(issues) = &studio.state else {
        panic!("No snapshot")
    };
    assert_eq!(issues, &[first, done, undated]);
    studio.close();
    assert!(matches!(studio.state, State::Closed));
}
