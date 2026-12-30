use super::{Align, Kind, Meter};
use crate::{ini::Options, measure::string::parse_float};
use anyhow::Result;
use tiny_skia::Transform;

pub(super) fn parse(opts: &Options) -> Result<Transform> {
    let Some(raw) = opts
        .get("transformationmatrix")
        .filter(|s| !matches!(s.trim(), "" | "0"))
    else {
        return Ok(Transform::identity());
    };
    let mut fields = Some(raw.as_str());
    let mut values = [0.; 6];
    for value in &mut values {
        let Some(current) = fields else {
            return Ok(Transform::identity());
        };
        let (field, next) = match current.split_once(';') {
            Some((field, next)) => (field, Some(next)),
            None => (current, None),
        };
        *value = parse_float(field.trim(), 0.) as f32;
        if !value.is_finite() || value.abs() > 1_000_000. {
            return Ok(Transform::identity());
        }
        fields = next;
    }
    if fields.is_some_and(|rest| !rest.trim().is_empty()) {
        return Ok(Transform::identity());
    }
    let [a, b, c, d, x, y] = values;
    Ok(Transform::from_row(a, b, c, d, x, y))
}

impl Meter {
    pub fn needs_texture(&self) -> bool {
        self.edit.is_some()
            || !self.matrix.is_identity()
            || matches!(&self.kind,Kind::Bar(bar) if bar.has_image())
            || matches!(&self.kind, Kind::String(label) if label.angle!=0. || label.inline.painted())
    }

    pub fn content_matrix(&self) -> Transform {
        let Kind::String(label) = &self.kind else {
            return self.matrix;
        };
        if label.angle == 0. {
            return self.matrix;
        }
        let (w, _) = self.content_size();
        let anchor = match label.align {
            Align::Left => 0.,
            Align::Center => w * 0.5,
            Align::Right => w,
        };
        Transform::from_rotate_at(
            label.angle.to_degrees(),
            self.x + self.padding[0] + anchor,
            self.y + self.padding[1],
        )
        .post_concat(self.matrix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini::Ini;
    use tiny_skia::Point;

    fn meter(spec: &str) -> Result<Meter> {
        let ini = Ini::parse(format!("[Item]\n{spec}").as_bytes())?;
        Meter::parse(ini.section("item")?, None, &Default::default())
    }

    #[test]
    fn affine_matrix_uses_skin_coordinates_and_preserves_layout() -> Result<()> {
        let m = meter("Meter=Image\nX=5\nY=8\nW=24\nH=10\nTransformationMatrix=2;0.5;-1;1;10;12")?;
        let mut at = Point::from_xy(m.x, m.y);
        m.content_matrix().map_point(&mut at);
        assert_eq!((at.x, at.y), (12., 22.5));
        assert_eq!((m.x, m.y, m.w, m.h), (5., 8., 24., 10.));
        Ok(())
    }

    #[test]
    fn angle_rotates_the_text_around_the_top_of_its_aligned_content_then_applies_the_matrix()
    -> Result<()> {
        let m = meter(
            "Meter=String\nX=100\nY=80\nW=80\nH=14\nPadding=4,6,4,2\nStringAlign=CenterCenter\nAngle=1.57079632679\nTransformationMatrix=1;0;0;1;10;5\nText=Test",
        )?;
        assert_eq!((m.x, m.y), (56., 69.));
        let mut at = Point::from_xy(120., 75.);
        m.content_matrix().map_point(&mut at);
        assert!((at.x - 110.).abs() < 0.001 && (at.y - 100.).abs() < 0.001);
        let mut panel = Point::from_xy(120., 75.);
        m.matrix.map_point(&mut panel);
        assert_eq!((panel.x, panel.y), (130., 80.));
        Ok(())
    }

    #[test]
    fn invalid_matrices_fall_back_to_identity() -> Result<()> {
        for matrix in ["0;0;0", "1;0;0;1;0;0;1", "1;0;bad;1;0;0", "1;0;0;1;1e60;0"] {
            let m = meter(&format!(
                "Meter=Image\nW=1\nH=2\nTransformationMatrix={matrix}"
            ))?;
            assert!(m.matrix.is_identity(), "{matrix}");
        }
        let trailing = meter("Meter=Image\nW=1\nH=2\nTransformationMatrix=2;0;0;1;10;12;")?;
        assert!(!trailing.matrix.is_identity());
        Ok(())
    }
}
