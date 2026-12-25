use anyhow::{Result, ensure};
use lyon::{
    algorithms::measure::{PathMeasurements, SampleType},
    math::Vector,
    path::{Path, PathEvent},
};

pub(super) struct Dashed {
    pub path: Path,
    pub zero_tangents: Vec<Option<Vector>>,
}

pub(super) fn cut(path: &Path, pattern: Vec<f32>, width: f32, offset: f32) -> Result<Dashed> {
    ensure!(
        !pattern.is_empty() && pattern.len().is_multiple_of(2),
        "expected dash-gap pairs"
    );
    ensure!(pattern.iter().all(|n| *n >= 0.), "negative dash or gap");
    let scale = f64::from(width);
    let period = pattern.iter().map(|n| f64::from(*n)).sum::<f64>() * scale;
    ensure!(period > 0., "zero-length dash pattern");
    let mut builder = Path::builder();
    let mut subpath = Path::builder();
    let mut work = 0.;
    let mut zero_tangents = Vec::new();
    for event in path.iter() {
        subpath.path_event(event);
        if !matches!(event, PathEvent::End { .. }) {
            continue;
        }
        let path = std::mem::replace(&mut subpath, Path::builder()).build();
        let lengths = PathMeasurements::from_path(&path, 0.05);
        let mut sampler = lengths.create_sampler(&path, SampleType::Distance);
        let distance = f64::from(lengths.length());
        work += (distance / period).ceil() * pattern.len() as f64;
        ensure!(work <= 65536., "too many dashes");
        let mut pos = -(f64::from(offset) * scale).rem_euclid(period);
        while pos < distance {
            for &[dash, gap] in pattern.as_chunks::<2>().0 {
                let end = pos + f64::from(dash) * scale;
                let start = pos.max(0.) as f32;
                let stop = end.min(distance) as f32;
                if start < stop {
                    sampler.split_range(start..stop, &mut builder);
                    zero_tangents.push(None);
                } else if dash == 0. && pos >= 0. && pos < distance {
                    let sample = sampler.sample(start);
                    let point = sample.position();
                    let tangent = sample.tangent();
                    builder.begin(point);
                    builder.line_to(point);
                    builder.end(false);
                    zero_tangents.push(Some(tangent));
                }
                pos = end + f64::from(gap) * scale;
            }
        }
    }
    Ok(Dashed {
        path: builder.build(),
        zero_tangents,
    })
}
