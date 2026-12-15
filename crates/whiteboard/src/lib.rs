//! The shared, camera-independent objects of a space's board, in world units.

use kurbo::{Ellipse, Line, ParamCurveNearest, Rect};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const ISSUE_WIDTH: f32 = 200.0;
pub const ISSUE_HEIGHT: f32 = 76.0;
pub const MAX_COORDINATE: f32 = 1_000_000.0;
pub const MIN_WIDTH: f32 = 0.25;
pub const MAX_WIDTH: f32 = 128.0;
pub const MAX_STROKE_POINTS: usize = 4096;
pub const MAX_SHAPE_BYTES: usize = 256 * 1024;
pub const MAX_BOARD_SHAPES: usize = 10_000;
/// Total size of the active objects' compact JSON payloads.
pub const MAX_BOARD_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub id: Uuid,
    /// RGB, 0xRRGGBB.
    pub color: u32,
    pub width: f32,
    pub kind: ShapeKind,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShapeKind {
    Stroke {
        points: Vec<Point>,
    },
    Rectangle {
        from: Point,
        to: Point,
    },
    Ellipse {
        from: Point,
        to: Point,
    },
    /// The top left corner and a reference resolved with the reader's permissions.
    Issue {
        at: Point,
        issue_id: Uuid,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("Shape and issue IDs must not be nil")]
    InvalidId,
    #[error("Color must be a 24-bit RGB value")]
    InvalidColor,
    #[error("Width must be between {MIN_WIDTH} and {MAX_WIDTH}")]
    InvalidWidth,
    #[error("Coordinates must be finite and within ±{MAX_COORDINATE}")]
    InvalidPoint,
    #[error("Strokes must contain between 1 and {MAX_STROKE_POINTS} points")]
    InvalidPointCount,
    #[error("Rectangles and ellipses must have nonzero width and height")]
    EmptyBounds,
}

impl Point {
    fn validate(self) -> Result<(), ValidationError> {
        if self.x.abs() <= MAX_COORDINATE && self.y.abs() <= MAX_COORDINATE {
            Ok(())
        } else {
            Err(ValidationError::InvalidPoint)
        }
    }

    fn position(self) -> kurbo::Point {
        kurbo::Point::new(self.x.into(), self.y.into())
    }
}

impl Shape {
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.id.is_nil() {
            return Err(ValidationError::InvalidId);
        }
        if self.color > 0xff_ffff {
            return Err(ValidationError::InvalidColor);
        }
        if !(MIN_WIDTH..=MAX_WIDTH).contains(&self.width) {
            return Err(ValidationError::InvalidWidth);
        }
        match &self.kind {
            ShapeKind::Stroke { points } => {
                if !(1..=MAX_STROKE_POINTS).contains(&points.len()) {
                    return Err(ValidationError::InvalidPointCount);
                }
                points.iter().copied().try_for_each(Point::validate)
            }
            ShapeKind::Rectangle { from, to } | ShapeKind::Ellipse { from, to } => {
                from.validate()?;
                to.validate()?;
                if from.x == to.x || from.y == to.y {
                    return Err(ValidationError::EmptyBounds);
                }
                Ok(())
            }
            ShapeKind::Issue { at, issue_id } => {
                if issue_id.is_nil() {
                    return Err(ValidationError::InvalidId);
                }
                at.validate()
            }
        }
    }

    /// Hit painted outlines or the whole issue card. Pass tolerance in world units.
    /// To pick the topmost object, test the board in reverse insertion order.
    pub fn hit_test(&self, point: Point, tolerance: f32) -> bool {
        let p = point.position();
        if !tolerance.is_finite() || tolerance < 0.0 || !p.is_finite() {
            return false;
        }
        let radius = f64::from(tolerance) + f64::from(self.width) / 2.0;
        let radius_sq = radius * radius;
        match &self.kind {
            ShapeKind::Stroke { points } => match points.as_slice() {
                [dot] => p.distance_squared(dot.position()) <= radius_sq,
                _ => points.windows(2).any(|pair| {
                    Line::new(pair[0].position(), pair[1].position())
                        .nearest(p, 0.0)
                        .distance_sq
                        <= radius_sq
                }),
            },
            ShapeKind::Rectangle { from, to } => {
                near_outline(Rect::from_points(from.position(), to.position()), p, radius)
            }
            ShapeKind::Ellipse { from, to } => {
                let bounds = Rect::from_points(from.position(), to.position());
                near_outline(Ellipse::from_rect(bounds), p, radius)
            }
            ShapeKind::Issue { at, .. } => {
                (at.x - tolerance..=at.x + ISSUE_WIDTH + tolerance).contains(&point.x)
                    && (at.y - tolerance..=at.y + ISSUE_HEIGHT + tolerance).contains(&point.y)
            }
        }
    }
}

fn near_outline(path: impl kurbo::Shape, point: kurbo::Point, radius: f64) -> bool {
    const ACCURACY: f64 = 0.001;
    let search = Rect::from_center_size(point, (radius * 2.0, radius * 2.0));
    path.bounding_box().overlaps(search)
        && path
            .path_segments(ACCURACY)
            .any(|segment| segment.nearest(point, ACCURACY).distance_sq <= radius * radius)
}
