use super::*;
use crate::meter::Graph;

enum BarPaint {
    Solid(ID2D1SolidColorBrush),
    Image(ID2D1Bitmap1),
}

impl Canvas<'_> {
    pub(super) fn graph(&self, graph: &Graph, [x, y, w, h]: [f32; 4]) -> Result<()> {
        if let Some((stroke, markers)) = graph.line_style() {
            let transform = if graph.fixed_stroke() {
                D2D1_STROKE_TRANSFORM_TYPE_FIXED
            } else {
                D2D1_STROKE_TRANSFORM_TYPE_NORMAL
            };
            unsafe {
                let style = |join, limit| {
                    self.factory.CreateStrokeStyle(
                        &D2D1_STROKE_STYLE_PROPERTIES1 {
                            lineJoin: join,
                            miterLimit: limit,
                            transformType: transform,
                            ..Default::default()
                        },
                        None,
                    )
                };
                if let Some(ink) = markers {
                    let brush = self.target.CreateSolidColorBrush(&color(ink.start), None)?;
                    let grid = style(D2D1_LINE_JOIN_MITER, 10.)?;
                    for row in graph.grid_rows(h) {
                        self.target.DrawLine(
                            Vector2 { x, y: y + row },
                            Vector2 {
                                x: x + w - 1.,
                                y: y + row,
                            },
                            &brush,
                            1.,
                            &grid,
                        );
                    }
                }
                let style = style(line_join(stroke.line_join), stroke.miter_limit)?;
                graph.line_paths(w, h, |ink, start, points| {
                    let to_screen = |p: lyon::math::Point| Vector2 {
                        x: x + p.x,
                        y: y + p.y,
                    };
                    let brush = self.target.CreateSolidColorBrush(&color(ink.start), None)?;
                    let path = self.factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    sink.SetFillMode(D2D1_FILL_MODE_WINDING);
                    sink.BeginFigure(to_screen(start), D2D1_FIGURE_BEGIN_FILLED);
                    for pair in points.windows(2) {
                        sink.AddLine(to_screen(pair[0]));
                        sink.AddLine(to_screen(pair[1]));
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    self.target
                        .DrawGeometry(&path, &brush, stroke.line_width, &style);
                    Ok(())
                })?;
            }
        } else {
            let paints = graph
                .bar_brushes()
                .into_iter()
                .map(|brush| -> Result<_> {
                    Ok(match brush {
                        Brush::Image(image) => BarPaint::Image(self.pixmap(&image)?),
                        Brush::Color(ink) => BarPaint::Solid(unsafe {
                            self.target.CreateSolidColorBrush(&color(ink.start), None)?
                        }),
                        Brush::Gradient(_) => bail!("invalid histogram brush"),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            for (index, [left, top, right, bottom]) in graph.bars(w, h) {
                match &paints[index] {
                    BarPaint::Solid(brush) => unsafe {
                        self.target.FillRectangle(
                            &D2D_RECT_F {
                                left: x + left,
                                top: y + top,
                                right: x + right,
                                bottom: y + bottom,
                            },
                            brush,
                        );
                    },
                    BarPaint::Image(bitmap) => self.draw_bitmap(
                        bitmap,
                        [x + left, y + top, right - left, bottom - top],
                        D2D_RECT_F {
                            left,
                            top,
                            right,
                            bottom,
                        },
                    ),
                }
            }
        }
        Ok(())
    }
}
