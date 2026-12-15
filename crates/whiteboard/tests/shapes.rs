use nerveboard_whiteboard::{
    MAX_COORDINATE, MAX_STROKE_POINTS, MAX_WIDTH, MIN_WIDTH, Point, Shape, ShapeKind,
    ValidationError,
};
use serde_json::json;
use uuid::Uuid;

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn shape(kind: ShapeKind) -> Shape {
    Shape {
        id: Uuid::now_v7(),
        color: 0x13_579b,
        width: 4.0,
        kind,
    }
}

fn stroke(points: Vec<Point>) -> Shape {
    shape(ShapeKind::Stroke { points })
}

#[test]
fn stroke_tests_segments_and_caps_including_repeated_points() {
    let line = stroke(vec![p(0., 0.), p(0., 0.), p(30., 40.), p(80., 40.)]);
    assert!(line.hit_test(p(15., 20.), 0.));
    assert!(line.hit_test(p(55., 42.), 0.));
    assert!(!line.hit_test(p(55., 43.), 0.));
    assert!(line.hit_test(p(55., 43.), 1.));
    assert!(!line.hit_test(p(83., 40.), 0.));
    assert!(!line.hit_test(p(40., 20.), 1.));
    let dot = stroke(vec![p(1., -2.)]);
    assert!(dot.validate().is_ok());
    assert!(dot.hit_test(p(3., -2.), 0.));
    assert!(!dot.hit_test(p(3., 0.), 0.));
}

#[test]
fn reversed_drag_hits_only_the_rectangle_outline() {
    let rect = shape(ShapeKind::Rectangle {
        from: p(40., 10.),
        to: p(-40., -10.),
    });
    assert!(rect.validate().is_ok());
    for point in [p(-40., 0.), p(42., 0.), p(0., -10.), p(0., 10.)] {
        assert!(rect.hit_test(point, 0.));
    }
    assert!(!rect.hit_test(p(0., 0.), 3.));
    assert!(!rect.hit_test(p(43., 10.), 0.));
    assert!(rect.hit_test(p(43., 10.), 1.));
}

#[test]
fn ellipse_uses_world_distance_even_when_stretched() {
    let oval = shape(ShapeKind::Ellipse {
        from: p(200., -10.),
        to: p(-200., 10.),
    });
    assert!(oval.hit_test(p(120., 8.), 0.));
    assert!(oval.hit_test(p(201., 0.), 0.));
    assert!(!oval.hit_test(p(204., 0.), 0.));
    assert!(oval.hit_test(p(0., -13.), 1.1));
    assert!(!oval.hit_test(p(0., -13.), 0.));
    assert!(!oval.hit_test(p(0., 0.), 0.));
    assert!(!oval.hit_test(p(200., 10.), 0.));
}

#[test]
fn issue_card_is_200_by_76_from_its_top_left_corner() {
    let card = shape(ShapeKind::Issue {
        at: p(-20., 5.),
        issue_id: Uuid::now_v7(),
    });
    for point in [p(-20., 5.), p(80., 43.), p(180., 81.)] {
        assert!(card.hit_test(point, 0.));
    }
    for point in [p(-21., 5.), p(-20., 4.), p(181., 5.), p(180., 82.)] {
        assert!(!card.hit_test(point, 0.));
        assert!(card.hit_test(point, 1.));
    }
}

#[test]
fn styles_and_ids_are_bounded() {
    let mut s = stroke(vec![p(0., 0.)]);
    for width in [MIN_WIDTH, MAX_WIDTH] {
        s.width = width;
        assert!(s.validate().is_ok());
    }
    for width in [f32::NAN, f32::INFINITY, -1., 0., MAX_WIDTH + 1.] {
        s.width = width;
        assert_eq!(s.validate(), Err(ValidationError::InvalidWidth));
    }
    s.width = 1.;
    s.color = 0x0100_0000;
    assert_eq!(s.validate(), Err(ValidationError::InvalidColor));
    s.color = 0xff_ffff;
    s.id = Uuid::nil();
    assert_eq!(s.validate(), Err(ValidationError::InvalidId));
    let card = shape(ShapeKind::Issue {
        at: p(0., 0.),
        issue_id: Uuid::nil(),
    });
    assert_eq!(card.validate(), Err(ValidationError::InvalidId));
}

#[test]
fn validates_every_point_and_rejects_empty_geometry() {
    let from = p(MAX_COORDINATE, -MAX_COORDINATE);
    assert!(stroke(vec![from; MAX_STROKE_POINTS]).validate().is_ok());
    for count in [0, MAX_STROKE_POINTS + 1] {
        assert_eq!(
            stroke(vec![from; count]).validate(),
            Err(ValidationError::InvalidPointCount)
        );
    }
    for to in [
        p(f32::NAN, 0.),
        p(0., f32::NEG_INFINITY),
        p(MAX_COORDINATE + 1., 0.),
    ] {
        for s in [
            stroke(vec![from, to]),
            shape(ShapeKind::Rectangle { from, to }),
            shape(ShapeKind::Ellipse { from: to, to: from }),
            shape(ShapeKind::Issue {
                at: to,
                issue_id: Uuid::now_v7(),
            }),
        ] {
            assert_eq!(s.validate(), Err(ValidationError::InvalidPoint));
        }
    }
    for kind in [
        ShapeKind::Rectangle {
            from,
            to: p(0., from.y),
        },
        ShapeKind::Ellipse {
            from,
            to: p(from.x, 0.),
        },
    ] {
        assert_eq!(shape(kind).validate(), Err(ValidationError::EmptyBounds));
    }
}

#[test]
fn card_json_round_trips_ids_and_excludes_local_or_private_data() {
    let issue_id = Uuid::now_v7();
    let card = shape(ShapeKind::Issue {
        at: p(1.5, -2.),
        issue_id,
    });
    let mut value = serde_json::to_value(&card).unwrap();
    assert_eq!(
        value["kind"],
        json!({
            "type": "issue", "issue_id": issue_id, "at": {"x": 1.5, "y": -2.0}
        })
    );
    assert_eq!(
        serde_json::from_value::<Shape>(value.clone()).unwrap(),
        card
    );
    value["kind"]["title"] = json!("Private title");
    assert!(serde_json::from_value::<Shape>(value).is_err());
    let mut value = serde_json::to_value(&card).unwrap();
    value["camera"] = json!({"zoom": 2});
    assert!(serde_json::from_value::<Shape>(value).is_err());
}
