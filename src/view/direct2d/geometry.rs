use super::*;
use std::collections::HashMap;

mod hit;
pub(crate) use hit::shape_mask;

struct Geometry<'a> {
    factory: &'a ID2D1Factory1,
    combined: HashMap<*const crate::vector::Operand, ID2D1Geometry>,
}

impl<'a> Geometry<'a> {
    fn new(factory: &'a ID2D1Factory1) -> Self {
        Self {
            factory,
            combined: HashMap::new(),
        }
    }
}

pub(crate) fn stroke_bounds(
    primitive: &Primitive,
    width: f32,
    stroke: Option<&ShapeStroke>,
    transform: Option<lyon::math::Transform>,
) -> Result<lyon::math::Box2D> {
    let devices = Devices::current();
    let factory = &devices.get()?.factory;
    let geometry = Geometry::new(factory).primitive(primitive)?;
    let style = stroke.map(|s| fixed_stroke(factory, Some(s))).transpose()?;
    let matrix = transform.map(affine);
    let matrix = matrix.as_ref().map(std::ptr::from_ref);
    let mut bounds = unsafe {
        geometry.GetWidenedBounds(
            width,
            style.as_deref(),
            matrix,
            D2D1_DEFAULT_FLATTENING_TOLERANCE,
        )?
    };
    if stroke.is_some() {
        let fill = unsafe { geometry.GetBounds(matrix)? };
        bounds.left = bounds.left.min(fill.left);
        bounds.top = bounds.top.min(fill.top);
        bounds.right = bounds.right.max(fill.right);
        bounds.bottom = bounds.bottom.max(fill.bottom);
    }
    anyhow::ensure!(
        bounds.left <= bounds.right && bounds.top <= bounds.bottom,
        "empty stroke bounds"
    );
    Ok(lyon::math::Box2D::new(
        lyon::math::point(bounds.left, bounds.top),
        lyon::math::point(bounds.right, bounds.bottom),
    ))
}

impl Geometry<'_> {
    fn path_geometry(
        &self,
        start: lyon::math::Point,
        commands: &[PathCommand],
        closed: bool,
        winding: bool,
    ) -> Result<ID2D1Geometry> {
        let point = |p: lyon::math::Point| Vector2 { x: p.x, y: p.y };
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.SetFillMode(if winding {
                D2D1_FILL_MODE_WINDING
            } else {
                D2D1_FILL_MODE_ALTERNATE
            });
            sink.BeginFigure(point(start), D2D1_FIGURE_BEGIN_FILLED);
            for &command in commands {
                match command {
                    PathCommand::Line(to) => sink.AddLine(point(to)),
                    PathCommand::Quadratic(ctrl, to) => {
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: point(ctrl),
                            point2: point(to),
                        })
                    }
                    PathCommand::Cubic(first, second, to) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: point(first),
                        point2: point(second),
                        point3: point(to),
                    }),
                    PathCommand::Arc {
                        to,
                        radii,
                        rotation,
                        clockwise,
                        large,
                    } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: point(to),
                        size: D2D_SIZE_F {
                            width: radii.x,
                            height: radii.y,
                        },
                        rotationAngle: rotation,
                        sweepDirection: if clockwise {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    }),
                    PathCommand::Flags { hidden, round } => {
                        let mut flags = D2D1_PATH_SEGMENT_NONE;
                        if hidden {
                            flags |= D2D1_PATH_SEGMENT_FORCE_UNSTROKED;
                        }
                        if round {
                            flags |= D2D1_PATH_SEGMENT_FORCE_ROUND_LINE_JOIN;
                        }
                        sink.SetSegmentFlags(flags);
                    }
                }
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            sink.Close()?;
            Ok(path.cast()?)
        }
    }

    fn primitive(&mut self, primitive: &Primitive) -> Result<ID2D1Geometry> {
        unsafe {
            match primitive {
                Primitive::Line { from, to } => {
                    self.path_geometry(*from, &[PathCommand::Line(*to)], false, false)
                }
                Primitive::Path {
                    start,
                    commands,
                    closed,
                    winding,
                } => self.path_geometry(*start, commands, *closed, *winding),
                Primitive::Rectangle { bounds: b, radii } => {
                    let rect = D2D_RECT_F {
                        left: b.min.x,
                        top: b.min.y,
                        right: b.max.x,
                        bottom: b.max.y,
                    };
                    if radii.x == 0. || radii.y == 0. {
                        return Ok(self.factory.CreateRectangleGeometry(&rect)?.cast()?);
                    }
                    Ok(self
                        .factory
                        .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                            rect,
                            radiusX: radii.x,
                            radiusY: radii.y,
                        })?
                        .cast()?)
                }
                Primitive::Ellipse { center, radii } => Ok(self
                    .factory
                    .CreateEllipseGeometry(&D2D1_ELLIPSE {
                        point: Vector2 {
                            x: center.x,
                            y: center.y,
                        },
                        radiusX: radii.x,
                        radiusY: radii.y,
                    })?
                    .cast()?),
                Primitive::Combined(operands) => {
                    use i_overlay::core::overlay_rule::OverlayRule;
                    let key = operands.as_ptr();
                    if let Some(cached) = self.combined.get(&key) {
                        return Ok(cached.clone());
                    }
                    let mut result: ID2D1Geometry = self
                        .factory
                        .CreateRectangleGeometry(&D2D_RECT_F::default())?
                        .cast()?;
                    for operand in operands.iter() {
                        let mode = match operand.operation {
                            OverlayRule::Union => D2D1_COMBINE_MODE_UNION,
                            OverlayRule::Intersect => D2D1_COMBINE_MODE_INTERSECT,
                            OverlayRule::Difference => D2D1_COMBINE_MODE_EXCLUDE,
                            OverlayRule::Xor => D2D1_COMBINE_MODE_XOR,
                            _ => bail!("unsupported geometry operation"),
                        };
                        let next = self.factory.CreatePathGeometry()?;
                        let sink = next.Open()?;
                        result.CombineWithGeometry(
                            &self.primitive(&operand.primitive)?,
                            mode,
                            Some(&affine(operand.transform)),
                            D2D1_DEFAULT_FLATTENING_TOLERANCE,
                            &sink,
                        )?;
                        sink.Close()?;
                        result = next.cast()?;
                    }
                    self.combined.insert(key, result.clone());
                    Ok(result)
                }
            }
        }
    }
}

impl Canvas<'_> {
    pub(super) fn geometry(&self, mesh: &Mesh) -> Result<ID2D1Geometry> {
        if let Some(shape) = &mesh.shape {
            return Geometry::new(self.factory).primitive(&shape.primitive);
        }
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            for triangle in mesh.geometry.indices.as_chunks::<3>().0 {
                let [a, mut b, mut c] = triangle.map(|i| mesh.geometry.vertices[i as usize]);
                if (b - a).cross(c - a) < 0. {
                    std::mem::swap(&mut b, &mut c);
                }
                sink.BeginFigure(Vector2 { x: a.x, y: a.y }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&[Vector2 { x: b.x, y: b.y }, Vector2 { x: c.x, y: c.y }]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            sink.Close()?;
            Ok(path.cast()?)
        }
    }
}
