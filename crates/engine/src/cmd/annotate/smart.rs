//! DIM: one command for the common dimensions, chosen from what is picked, as AutoCAD's DIM
//! does. A line (or a straight polyline segment) gives a linear or aligned dimension, or an
//! angular one when a second line is picked; a circle a diameter (Radius switches); an arc a
//! radius (Diameter, Angle and arc Length switch); two points a linear or aligned dimension.
//! Angular, Baseline, Continue and Ordinate run those commands inside DIM. DIM goes on until
//! Enter; Undo takes back the last dimension it made.

use super::common::{DimText, add_dim, circle_of, dim, pick_at, segment_at, text_at};
use super::{Accept, AngularM, ChainM, DimKind, EntityKind, Handle, Input, Interactive, OrdinateM, Prompt, Result, Segment, Session, Step, Vec2, json};

/// What DIM is dimensioning.
#[derive(Clone, Copy, Debug)]
enum Target {
    /// Nothing yet: pick an object or the first extension line origin.
    Start,
    /// The first extension line origin is given.
    Origin(Vec2),
    /// Two points, or a straight piece of an object (its handle, when it is a line).
    Points(Vec2, Vec2, Option<Handle>),
    /// A second line picked for an angle: the arc's location next.
    Angle(Handle, Handle),
    /// A circle or arc: centre, radius, its handle, whether it is an arc, and the dimension
    /// it gets (0 radius, 1 diameter, 2 angle, 3 arc length).
    Round(Vec2, f64, Handle, bool, u8),
}

pub(super) struct DimM {
    target: Target,
    text: DimText,
    /// A command run inside DIM (Angular, Baseline, Continue, Ordinate).
    inner: Option<Box<dyn Interactive>>,
    /// The dimensions made, for Undo.
    made: Vec<Handle>,
}

impl DimM {
    pub(super) fn new() -> Self {
        DimM { target: Target::Start, text: DimText::default(), inner: None, made: Vec::new() }
    }

    /// The linear or aligned dimension of `a`–`b` placed at `at`: aligned with an oblique pair
    /// when `at` is beside it (between the ends along it), horizontal or vertical otherwise.
    fn linear(&self, s: &Session, a: Vec2, b: Vec2, at: Vec2) -> EntityKind {
        let d = b - a;
        let oblique = d.x.abs() > 1e-9 * d.len() && d.y.abs() > 1e-9 * d.len();
        let t = if d.len2() > 0.0 { (at - a).dot(d) / d.len2() } else { -1.0 };
        let kind = if oblique && (0.0..=1.0).contains(&t) {
            DimKind::Aligned
        } else {
            super::common::linear_kind(a, b, at, None, false, s.input_ucs().rotation())
        };
        self.text.apply(dim(s, kind, at, a, b, Vec2::ZERO, ""))
    }

    /// A circle's or arc's dimension at `at`.
    fn round(&self, s: &Session, c: Vec2, r: f64, h: Handle, mode: u8, at: Vec2) -> Option<EntityKind> {
        let pt = c + (at - c).normalized() * r;
        let k = match mode {
            1 => dim(s, DimKind::Diameter, c + (c - pt), Vec2::ZERO, Vec2::ZERO, pt, ""),
            2 | 3 => {
                let a = match &s.doc().ok()?.entity(h)?.kind {
                    EntityKind::Arc(a) => cadcraft_geom::Arc::new(a.center.xy(), a.radius, a.start, a.end),
                    _ => return None,
                };
                if mode == 2 {
                    return Some(self.text.apply(dim(s, DimKind::Angular3P, at, a.start_point(), a.end_point(), a.center, "")));
                }
                return Some(self.text.apply(dim(s, DimKind::ArcLength, at, a.start_point(), a.end_point(), a.center, "")));
            }
            _ => dim(s, DimKind::Radius, c, Vec2::ZERO, Vec2::ZERO, pt, ""),
        };
        Some(text_at(self.text.apply(k), at))
    }

    fn add(&mut self, s: &mut Session, k: EntityKind) -> Result<()> {
        let h = add_dim(s, k)?;
        self.made.push(h);
        self.target = Target::Start;
        self.text = DimText::default();
        Ok(())
    }

    /// The straight piece of the object at `p`, if one is there.
    fn straight_at(s: &Session, h: Handle, p: Vec2) -> Option<(Vec2, Vec2)> {
        match segment_at(s, h, p)? {
            Segment::Line(l) => Some((l.a, l.b)),
            _ => None,
        }
    }
}

impl Interactive for DimM {
    fn name(&self) -> &'static str {
        "DIM"
    }

    fn prompt(&self, s: &Session) -> Prompt {
        if let Some(m) = &self.inner {
            return m.prompt(s);
        }
        if let Some(p) = self.text.prompt() {
            return p;
        }
        match self.target {
            Target::Start => Prompt::new("Select objects or specify first extension line origin", Accept::POINT).kw(&["Angular", "Baseline", "Continue", "Ordinate", "Undo"]),
            Target::Origin(a) => Prompt::new("Specify second extension line origin", Accept::POINT).kw(&["Undo"]).base(a),
            Target::Points(..) => Prompt::new("Specify dimension line location or second line for angle", Accept::POINT).kw(&["Mtext", "Text", "Angle", "Undo"]),
            Target::Angle(..) => Prompt::new("Specify angle dimension arc line location", Accept::POINT).kw(&["Undo"]),
            Target::Round(_, _, _, arc, mode) => {
                let (what, kw): (&str, &[&str]) = match (arc, mode) {
                    (false, 1) => ("Specify diameter dimension location", &["Radius", "Mtext", "Text", "Angle", "Undo"]),
                    (false, _) => ("Specify radius dimension location", &["Diameter", "Mtext", "Text", "Angle", "Undo"]),
                    (true, 1) => ("Specify diameter dimension location", &["Radius", "arc Length", "anGle", "Mtext", "Text", "Undo"]),
                    (true, 2) => ("Specify angle dimension arc line location", &["Radius", "Diameter", "arc Length", "Mtext", "Text", "Undo"]),
                    (true, 3) => ("Specify arc length dimension location", &["Radius", "Diameter", "anGle", "Mtext", "Text", "Undo"]),
                    (true, _) => ("Specify radius dimension location", &["Diameter", "arc Length", "anGle", "Mtext", "Text", "Undo"]),
                };
                Prompt::new(what, Accept::POINT).kw(kw)
            }
        }
    }

    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        // A command run inside DIM: when it ends, DIM goes on.
        if let Some(m) = self.inner.as_mut() {
            let enter = matches!(i, Input::Enter);
            let step = m.input(s, i)?;
            if step != Step::Continue {
                if step == Step::Done && let Some(h) = s.last_dim {
                    self.made.push(h);
                }
                self.inner = None;
                if enter && step == Step::Cancel {
                    s.echo("Back to DIM.");
                }
            }
            return Ok(Step::Continue);
        }
        if self.text.answer(s, &i) {
            return Ok(Step::Continue);
        }
        match (self.target, i) {
            (_, Input::Keyword(k)) if k.eq_ignore_ascii_case("Undo") => {
                match self.made.pop() {
                    Some(h) => {
                        s.doc_mut()?.remove_entity(h);
                        s.last_dim = self.made.last().copied();
                        s.echo("Dimension removed.");
                    }
                    None => s.echo("Nothing to undo."),
                }
                self.target = Target::Start;
                Ok(Step::Continue)
            }
            (Target::Start, Input::Keyword(k)) => {
                self.inner = match k.to_ascii_lowercase().as_str() {
                    "angular" => Some(Box::new(AngularM::default())),
                    "baseline" => Some(Box::new(ChainM::new(s, true))),
                    "continue" => Some(Box::new(ChainM::new(s, false))),
                    "ordinate" => Some(Box::new(OrdinateM::default())),
                    _ => None,
                };
                Ok(Step::Continue)
            }
            (Target::Start, Input::Point(p)) => {
                self.target = match pick_at(s, p) {
                    Some(h) => match (circle_of(s, h), Self::straight_at(s, h, p)) {
                        (Some((c, r)), _) => {
                            let arc = matches!(s.doc()?.entity(h).map(|e| &e.kind), Some(EntityKind::Arc(_)));
                            Target::Round(c, r, h, arc, if arc { 0 } else { 1 })
                        }
                        (None, Some((a, b))) => {
                            let line = matches!(s.doc()?.entity(h).map(|e| &e.kind), Some(EntityKind::Line(_)));
                            Target::Points(a, b, line.then_some(h))
                        }
                        (None, None) => Target::Origin(p),
                    },
                    None => Target::Origin(p),
                };
                Ok(Step::Continue)
            }
            (Target::Origin(a), Input::Point(b)) => {
                if a.near(b, 1e-12) {
                    s.echo("The second point must differ from the first.");
                } else {
                    self.target = Target::Points(a, b, None);
                }
                Ok(Step::Continue)
            }
            (Target::Points(a, b, line), Input::Point(at)) => {
                // A second line: an angle between the two.
                if let Some(h1) = line
                    && let Some(h2) = pick_at(s, at).filter(|h| *h != h1)
                    && matches!(s.doc()?.entity(h2).map(|e| &e.kind), Some(EntityKind::Line(_)))
                {
                    self.target = Target::Angle(h1, h2);
                    return Ok(Step::Continue);
                }
                let k = self.linear(s, a, b, at);
                self.add(s, k)?;
                Ok(Step::Continue)
            }
            (Target::Points(..), Input::Keyword(k)) => {
                self.text.keyword(&k);
                Ok(Step::Continue)
            }
            (Target::Angle(h1, h2), Input::Point(at)) => {
                let r = super::run_angular(s, &json!({ "lines": [h1.hex(), h2.hex()], "at": [at.x, at.y] }));
                match r.ok().and_then(|v| v["handle"].as_str().and_then(Handle::parse_hex)) {
                    Some(h) => self.made.push(h),
                    None => s.echo("The lines are parallel: no angle to dimension."),
                }
                self.target = Target::Start;
                Ok(Step::Continue)
            }
            (Target::Round(c, r, h, arc, _), Input::Keyword(k)) => {
                // Radius, Diameter, and for an arc anGle and arc Length; the rest are text options
                // (a circle's Angle is the text angle).
                let m = match k.to_ascii_lowercase().as_str() {
                    "radius" => Some(0),
                    "diameter" => Some(1),
                    "angle" if arc => Some(2),
                    "arc length" | "length" if arc => Some(3),
                    _ => None,
                };
                match m {
                    Some(m) => self.target = Target::Round(c, r, h, arc, m),
                    None => {
                        self.text.keyword(&k);
                    }
                }
                Ok(Step::Continue)
            }
            (Target::Round(c, r, h, _, mode), Input::Point(at)) => {
                if let Some(k) = self.round(s, c, r, h, mode, at) {
                    self.add(s, k)?;
                }
                Ok(Step::Continue)
            }
            (Target::Start, Input::Enter) => Ok(Step::Done),
            (_, Input::Enter) => {
                self.target = Target::Start;
                Ok(Step::Continue)
            }
            _ => Ok(Step::Continue),
        }
    }

    fn preview(&self, s: &Session, c: Vec2) -> Vec<EntityKind> {
        if let Some(m) = &self.inner {
            return m.preview(s, c);
        }
        match self.target {
            Target::Points(a, b, _) => vec![self.linear(s, a, b, c)],
            Target::Round(ctr, r, h, _, mode) => self.round(s, ctr, r, h, mode, c).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}
