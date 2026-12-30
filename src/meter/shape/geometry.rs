use super::{flag, integer, named, numbers, segments::Flags, split, value};
use crate::{
    ini::Options,
    meter::fill::components,
    vector::{PathCommand, Primitive},
};
use anyhow::{Result, bail, ensure};
use lyon::{
    math::{Angle, point, vector},
    path::{ArcFlags, BuilderImpl, Path, Winding, builder::WithSvg, traits::SvgPathBuilder},
};

type Builder = WithSvg<BuilderImpl>;

pub(super) fn build(
    opts: &Options,
    kind: &str,
    args: &str,
    controls: &mut Vec<Flags>,
    primitive: &mut Option<Primitive>,
) -> Result<(Path, bool)> {
    match kind {
        "rectangle" => rectangle(&numbers(args)?, primitive),
        "ellipse" => ellipse(&numbers(args)?, primitive),
        "path" | "path1" => path(named(opts, args)?, controls, primitive, kind == "path1"),
        "arc" | "line" | "curve" => {
            let fields: Vec<_> = components(args).collect();
            ensure!(fields.len() >= 4, "missing {kind} coordinates");
            let mut builder = Path::builder().with_svg();
            let from = point(value(fields[0])?, value(fields[1])?);
            builder.move_to(from);
            let (command, closed) = segment(&mut builder, kind, &fields[2..], true)?;
            *primitive = Some(match command {
                PathCommand::Line(to) => Primitive::Line { from, to },
                _ => Primitive::Path {
                    start: from,
                    commands: [command].into(),
                    closed,
                    winding: false,
                },
            });
            if closed {
                builder.close();
            }
            Ok((builder.build(), closed))
        }
        _ => bail!("unsupported shape {kind}"),
    }
}

fn rectangle(fields: &[f32], primitive: &mut Option<Primitive>) -> Result<(Path, bool)> {
    let &[x, y, width, height, ref rest @ ..] = fields else {
        bail!("expected rectangle X,Y,W,H")
    };
    let (x, y) = (x + width.min(0.), y + height.min(0.));
    let (width, height) = (width.abs(), height.abs());
    let radius = rest.first().copied().unwrap_or(0.);
    let rx = radius.clamp(0., width / 2.);
    let ry = rest
        .get(1)
        .copied()
        .unwrap_or(radius)
        .clamp(0., height / 2.);
    let mut b = Path::builder().with_svg();
    let (r, bottom) = (x + width, y + height);
    *primitive = Some(Primitive::Rectangle {
        bounds: lyon::math::Box2D::new(point(x, y), point(r, bottom)),
        radii: vector(rx, ry),
    });
    if rx == 0. || ry == 0. {
        b.move_to(point(x, y));
        b.line_to(point(r, y));
        b.line_to(point(r, bottom));
        b.line_to(point(x, bottom));
    } else {
        let flags = ArcFlags {
            large_arc: false,
            sweep: true,
        };
        let radii = vector(rx, ry);
        b.move_to(point(x + rx, y));
        for (start, end) in [
            (point(r - rx, y), point(r, y + ry)),
            (point(r, bottom - ry), point(r - rx, bottom)),
            (point(x + rx, bottom), point(x, bottom - ry)),
            (point(x, y + ry), point(x + rx, y)),
        ] {
            b.line_to(start);
            b.arc_to(radii, Angle::zero(), flags, end);
        }
    }
    b.close();
    Ok((b.build(), true))
}

fn ellipse(fields: &[f32], primitive: &mut Option<Primitive>) -> Result<(Path, bool)> {
    let &[x, y, rx, ref rest @ ..] = fields else {
        bail!("expected ellipse X,Y,RadiusX")
    };
    let ry = rest.first().copied().unwrap_or(rx);
    ensure!(rx >= 0. && ry >= 0., "invalid ellipse radii");
    *primitive = Some(Primitive::Ellipse {
        center: point(x, y),
        radii: vector(rx, ry),
    });
    let mut builder = Path::builder();
    builder.add_ellipse(
        point(x, y),
        vector(rx, ry),
        Angle::zero(),
        Winding::Positive,
    );
    Ok((builder.build(), true))
}

fn path(
    raw: &str,
    controls: &mut Vec<Flags>,
    primitive: &mut Option<Primitive>,
    winding: bool,
) -> Result<(Path, bool)> {
    let mut parts = super::parts(raw);
    let coords = numbers(parts.next().unwrap_or_default())?;
    let [x, y] = coords.as_slice() else {
        bail!("expected path start X,Y")
    };
    let mut builder = Path::builder().with_svg();
    builder.move_to(point(*x, *y));
    let mut closed = false;
    let mut segments = 0;
    let mut commands = Vec::new();
    let mut flags = Flags::default();
    let mut runs = Vec::new();
    for part in parts {
        let (name, args) = split(part)?;
        if name == "closepath" {
            closed = flag(args);
            continue;
        }
        if matches!(name.as_str(), "setnostroke" | "setroundjoin") {
            let at = builder.current_position();
            runs.push((builder.build(), flags));
            builder = Path::builder().with_svg();
            builder.move_to(at);
            let enabled = flag(args);
            if name == "setnostroke" {
                flags.hidden = enabled;
            } else {
                flags.round = enabled;
            }
            commands.push(PathCommand::Flags {
                hidden: flags.hidden,
                round: flags.round,
            });
            continue;
        }
        let kind = name.strip_suffix("to").unwrap_or_default();
        let fields: Vec<_> = components(args).collect();
        let (command, _) = segment(&mut builder, kind, &fields, false)?;
        commands.push(command);
        segments += 1;
    }
    ensure!(segments > 0, "empty path");
    *primitive = Some(Primitive::Path {
        start: point(*x, *y),
        commands: commands.into(),
        closed,
        winding,
    });
    if runs.is_empty() {
        if closed {
            builder.close();
        }
        return Ok((builder.build(), closed));
    }
    runs.push((builder.build(), flags));
    let mut full = Path::builder();
    full.begin(point(*x, *y));
    for (run, state) in runs {
        for event in run.iter().filter(|e| e.is_edge()) {
            full.path_event(event);
            controls.push(state);
        }
    }
    if closed {
        controls.push(flags);
    }
    full.end(closed);
    Ok((full.build(), closed))
}

fn segment(b: &mut Builder, kind: &str, f: &[&str], ending: bool) -> Result<(PathCommand, bool)> {
    ensure!(f.len() >= 2, "expected end point");
    let to = point(value(f[0])?, value(f[1])?);
    let optional = |index: usize, default: f32| -> Result<f32> {
        match f.get(index) {
            None | Some(&"*") => Ok(default),
            Some(field) => value(field),
        }
    };
    let optional_integer = |index: usize, default: i32| match f.get(index) {
        None | Some(&"*") => default,
        Some(field) => integer(field),
    };
    match kind {
        "line" => {
            b.line_to(to);
            Ok((PathCommand::Line(to), false))
        }
        "arc" => {
            let rx = optional(2, (to - b.current_position()).length() / 2.)?;
            let ry = optional(3, rx)?;
            let radii = vector(rx.max(0.), ry.max(0.));
            let rotation = optional(4, 0.)?;
            let flags = ArcFlags {
                sweep: optional_integer(5, 0) == 0,
                large_arc: optional_integer(6, 0) != 0,
            };
            b.arc_to(radii, Angle::degrees(rotation), flags, to);
            Ok((
                PathCommand::Arc {
                    to,
                    radii,
                    rotation,
                    clockwise: flags.sweep,
                    large: flags.large_arc,
                },
                ending && optional_integer(7, 0) != 0,
            ))
        }
        "curve" => {
            let len = f.len().min(if ending { 7 } else { 6 });
            ensure!(len >= 4, "missing curve control point");
            let ctrl = point(value(f[2])?, value(f[3])?);
            let (command, closed) = if len >= 6 {
                let ctrl2 = point(value(f[4])?, value(f[5])?);
                b.cubic_bezier_to(ctrl, ctrl2, to);
                (
                    PathCommand::Cubic(ctrl, ctrl2, to),
                    ending && len == 7 && flag(f[6]),
                )
            } else {
                b.quadratic_bezier_to(ctrl, to);
                (
                    PathCommand::Quadratic(ctrl, to),
                    ending && len == 5 && flag(f[4]),
                )
            };
            Ok((command, closed))
        }
        _ => bail!("invalid path segment or arguments: {kind}"),
    }
}
