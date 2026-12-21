use lyon::{
    math::Point,
    path::{Path, PathEvent},
};
use std::collections::HashSet;

#[derive(Clone, Copy, Default)]
pub(super) struct Flags {
    pub hidden: bool,
    pub round: bool,
}

pub(super) fn outline(
    path: Path,
    flags: &[Flags],
    closed: bool,
    dashed: bool,
) -> (Path, Vec<bool>) {
    if flags.is_empty() {
        return (path, Vec::new());
    }

    let mut edges: Vec<_> = path.iter().filter(PathEvent::is_edge).zip(flags).collect();
    let gap = edges.iter().position(|(_, flag)| flag.hidden);
    if closed
        && !dashed
        && let Some(gap) = gap
    {
        edges.rotate_left(gap);
    }
    let mut path = Path::builder();
    let mut joins = Vec::new();
    let mut started = false;
    for (i, &(event, flag)) in edges.iter().enumerate() {
        if flag.hidden {
            if started {
                path.end(false);
                started = false;
            }
            continue;
        }
        if !started {
            path.begin(event.from());
            joins.push(closed && i == 0 && flags.last().is_some_and(|f| f.round));
            started = true;
        }
        if let PathEvent::End { first, .. } = event {
            if gap.is_none() {
                path.end(true);
                started = false;
                continue;
            }
            path.line_to(first);
        } else {
            path.path_event(event);
        }
        joins.push(edges.get(i + 1).is_some_and(|(_, next)| next.round));
    }
    if started {
        path.end(false);
    }
    (path.build(), joins)
}

pub(super) fn dashed_joins(original: &Path, joins: &[bool], dashed: &Path) -> Vec<bool> {
    if !joins.iter().any(|r| *r) {
        return Vec::new();
    }
    let position = |p: Point| (p.x.to_bits(), p.y.to_bits());
    let rounded: HashSet<_> = original
        .iter()
        .filter(|event| !matches!(event, PathEvent::End { .. }))
        .zip(joins)
        .filter(|(_, round)| **round)
        .map(|(event, _)| position(event.to()))
        .collect();
    dashed
        .iter()
        .filter(|event| !matches!(event, PathEvent::End { .. }))
        .map(|event| rounded.contains(&position(event.to())))
        .collect()
}
