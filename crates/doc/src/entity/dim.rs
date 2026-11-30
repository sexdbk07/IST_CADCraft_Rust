use super::block::Insert;
use super::common::Handle;
use super::text::MText;
use super::{Deserialize, GSpline, Serialize, Vec2, Vec3, one, standard, yes};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DimKind {
    /// Rotated linear dimension (horizontal = 0, vertical = 90°).
    Linear {
        rotation: f64,
    },
    Aligned,
    Angular,
    Angular3P,
    Diameter,
    Radius,
    Ordinate {
        x_type: bool,
    },
    ArcLength,
}

/// A dimension. Definition points follow DXF: `defpt` (10: dimension line point),
/// `p13`/`p14` (extension origins), `p15`/`p16` (arc/angle points), `text_mid` (11).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dimension {
    pub kind: DimKind,
    pub defpt: Vec3,
    pub text_mid: Vec3,
    #[serde(default)]
    pub p13: Vec3,
    #[serde(default)]
    pub p14: Vec3,
    #[serde(default)]
    pub p15: Vec3,
    #[serde(default)]
    pub p16: Vec3,
    /// "" = measured value, "<>" inside = measurement placeholder, " " = suppressed.
    #[serde(default)]
    pub text: String,
    #[serde(default = "standard")]
    pub style: String,
    #[serde(default)]
    pub measurement: f64,
    #[serde(default)]
    pub text_rotation: f64,
    /// User moved the text (text_mid is authoritative).
    #[serde(default)]
    pub user_text_pos: bool,
    /// Anonymous block with the rendered geometry (from files); regenerated when edited.
    #[serde(default)]
    pub block: Option<String>,
    /// Insertion point (DXF group 12): a dimension moved by an older AutoCAD keeps its offset
    /// here with the `*D` block's contents left where they were, and is drawn translated by it.
    /// Zero once the geometry is regenerated from the definition points.
    #[serde(default)]
    pub insertion_point: Vec3,
    /// Per-dimension style overrides (DIMOVERRIDE): DimStyle field names (camelCase) → values,
    /// merged over the named style.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub overrides: serde_json::Map<String, serde_json::Value>,
    /// Associativity: which definition points follow which objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assoc: Vec<DimAssoc>,
    /// Oblique extension lines, jogs, breaks and inspection frames.
    #[serde(default, skip_serializing_if = "DimMarks::is_empty")]
    pub marks: DimMarks,
}

/// What dimension edits add to a dimension's drawing: DIMEDIT Oblique, DIMJOGLINE, DIMJOGGED,
/// DIMBREAK and DIMINSPECT.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DimMarks {
    /// Angle (radians) of the extension lines of a linear or aligned dimension; None =
    /// perpendicular to the dimension line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oblique: Option<f64>,
    /// A jog on the dimension line of a linear or aligned dimension, at this point (DIMJOGLINE).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jog_line: Option<Vec3>,
    /// A jogged radius dimension (DIMJOGGED).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jogged: Option<JoggedRadius>,
    /// Gaps in the dimension and extension lines (DIMBREAK).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub breaks: Vec<DimBreak>,
    /// Inspection frame, label and rate (DIMINSPECT).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspect: Option<Inspection>,
    /// The first and second arrowheads turned the other way (a dimension arrow grip's Flip
    /// Arrow; DXF groups 74 and 75): an arrow drawn inside points out from outside, and the
    /// other way round.
    #[serde(skip_serializing_if = "no_flip")]
    pub flip_arrows: [bool; 2],
}

fn no_flip(f: &[bool; 2]) -> bool {
    !f[0] && !f[1]
}

impl Dimension {
    /// A linear or aligned dimension's line direction (unit), from the first extension line
    /// towards the second for an aligned one.
    pub fn line_dir(&self) -> Option<Vec2> {
        match self.kind {
            DimKind::Linear { rotation } => Some(Vec2::from_angle(rotation)),
            DimKind::Aligned => {
                let d = self.p14.xy() - self.p13.xy();
                (d.len() > 1e-12).then(|| d * (1.0 / d.len()))
            }
            _ => None,
        }
    }

    /// The arrow grips after the four definition grips (p13, p14, defpt, text), each with the
    /// arrow it flips (0 first, 1 second): a linear or aligned dimension's first arrow (its
    /// second is defpt), a radius's arrow, a diameter's two, an angular dimension's two arc ends.
    pub fn arrow_grips(&self) -> Vec<(Vec2, usize)> {
        match self.kind {
            DimKind::Linear { .. } | DimKind::Aligned => self.first_arrow_point().map(|p| (p, 0)).into_iter().collect(),
            DimKind::Radius => vec![(self.p15.xy(), 1)],
            DimKind::Diameter => vec![(self.defpt.xy(), 0), (self.p15.xy(), 1)],
            DimKind::Angular | DimKind::Angular3P => self.angular_ends().map(|(a, b)| vec![(a, 0), (b, 1)]).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// An angular dimension's vertex, its arc's radius, and the arc's ends paired with leg 1 and
    /// leg 2, as it is drawn.
    pub fn angular_arc(&self) -> Option<(Vec2, f64, Vec2, Vec2)> {
        let (vertex, a1, a2, at) = match self.kind {
            DimKind::Angular3P => (self.p15.xy(), self.p13.xy(), self.p14.xy(), self.defpt.xy()),
            DimKind::Angular => {
                let v = cadcraft_geom::line_line_infinite(self.p13.xy(), self.p14.xy(), self.defpt.xy(), self.p15.xy()).map_or(self.p14.xy(), |x| x.0);
                (v, self.p14.xy(), self.p15.xy(), self.p16.xy())
            }
            _ => return None,
        };
        let r = vertex.dist(at);
        if !(r > 1e-12 && r.is_finite()) {
            return None;
        }
        // Whichever way round the arc runs, each end is on its own leg's ray.
        let at_leg = |p: Vec2| vertex + (p - vertex).normalized() * r;
        Some((vertex, r, at_leg(a1), at_leg(a2)))
    }

    fn angular_ends(&self) -> Option<(Vec2, Vec2)> {
        self.angular_arc().map(|(_, _, a, b)| (a, b))
    }

    /// Where a linear or aligned dimension's line meets its first extension line: the first
    /// arrow's tip (the second is at `defpt`).
    pub fn first_arrow_point(&self) -> Option<Vec2> {
        let u = self.line_dir()?;
        let d = self.defpt.xy();
        let p = d + u * (self.p13.xy() - d).dot(u);
        p.is_finite().then_some(p)
    }
}

impl DimMarks {
    pub fn is_empty(&self) -> bool {
        *self == DimMarks::default()
    }

    /// Transform the points and angles (part of [`super::EntityKind::transform`]).
    pub(super) fn transform(&mut self, t3: &dyn Fn(&mut Vec3), rot: f64, s: f64, mirror: bool) {
        if let Some(a) = &mut self.oblique {
            *a = cadcraft_geom::norm_angle(if mirror { rot - (*a - rot) } else { *a + rot });
        }
        if let Some(j) = &mut self.jog_line {
            t3(j);
        }
        if let Some(j) = &mut self.jogged {
            t3(&mut j.center);
            t3(&mut j.jog);
        }
        for b in &mut self.breaks {
            t3(&mut b.at);
            b.size *= s;
        }
    }
}

/// The definition of a jogged radius dimension: the dimension line starts at an overriding
/// centre and jogs on its way to the arc.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JoggedRadius {
    /// Where the dimension line starts instead of the true centre.
    pub center: Vec3,
    /// The middle of the jog.
    pub jog: Vec3,
}

/// A gap in a dimension's lines: everything within `size / 2` of `at` is left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DimBreak {
    pub at: Vec3,
    pub size: f64,
    /// Made by DIMBREAK Auto (recomputed by the next Auto) rather than picked by hand.
    pub auto: bool,
}

/// An inspection dimension (DIMINSPECT).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Inspection {
    /// Frame shape: 0 round ends, 1 angular ends, 2 none.
    pub shape: u8,
    /// Text left of the value ("" = none).
    pub label: String,
    /// Inspection rate right of the value ("" = none).
    pub rate: String,
}

/// A dimension definition point that follows an object (associative dimensions).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DimAssoc {
    /// Definition point: "defpt", "p13", "p14", "p15" or "p16".
    pub point: String,
    /// The object it is attached to.
    pub handle: Handle,
    pub snap: AssocSnap,
}

/// Where on the object an associative definition point sits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssocSnap {
    /// Start point of a line/arc (or polyline vertex 0).
    Start,
    /// End point of a line/arc.
    End,
    Mid,
    /// Centre of a circle/arc.
    Center,
    /// On a circle/arc at a fixed angle (radians) from its centre.
    OnCircle {
        angle: f64,
    },
    /// Intersection of this (line) object with another line.
    Intersection {
        other: Handle,
    },
    /// Vertex `index` of a polyline.
    Vertex {
        index: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Leader {
    pub vertices: Vec<Vec3>,
    #[serde(default = "yes")]
    pub arrow: bool,
    #[serde(default)]
    pub spline: bool,
    #[serde(default = "standard")]
    pub style: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MLeader {
    pub leaders: Vec<Vec<Vec3>>,
    pub landing: Vec3,
    pub dogleg: f64,
    pub text: Option<MText>,
    #[serde(default = "standard")]
    pub style: String,
    #[serde(default = "one")]
    pub arrow_size: f64,
    /// Leader lines are smooth curves through their points (leader type Spline). An empty
    /// `leaders` is a multileader without a leader line (leader type None).
    #[serde(default)]
    pub spline: bool,
    /// Block content in place of the text: a block reference placed at the landing.
    #[serde(default)]
    pub block: Option<Insert>,
    /// Further leader roots: leaders that meet the content at a landing of their own (on the
    /// other side of the text, say), each with a dogleg toward the content.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roots: Vec<LeaderRoot>,
}

/// A further landing of a multileader and the leaders that run to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaderRoot {
    pub landing: Vec3,
    pub leaders: Vec<Vec<Vec3>>,
}

/// What grip `index` of a multileader is (see [`MLeader::grip_ref`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MLeaderGrip {
    /// Vertex `v` of leader `l` of the main landing.
    Point(usize, usize),
    /// The main landing (it carries the content).
    Landing,
    /// Vertex `v` of leader `l` of further root `r`.
    RootPoint(usize, usize, usize),
    /// The landing of further root `r`.
    RootLanding(usize),
}

impl MLeader {
    /// Each leader line as drawn: through its points to its landing, smoothed for spline leaders.
    /// The main landing's leaders come first, then each further root's.
    pub fn leader_paths(&self) -> Vec<Vec<Vec2>> {
        let path = |l: &Vec<Vec3>, land: Vec3| {
            let pts: Vec<Vec2> = l.iter().map(|v| v.xy()).chain(std::iter::once(land.xy())).collect();
            if self.spline && pts.len() > 2 { GSpline::from_fit_points(&pts).tessellate(1e-3) } else { pts }
        };
        self.leaders
            .iter()
            .map(|l| path(l, self.landing))
            .chain(self.roots.iter().flat_map(|r| r.leaders.iter().map(move |l| path(l, r.landing))))
            .collect()
    }

    /// Every leader (the main landing's, then each further root's), arrow end first.
    pub fn all_leaders(&self) -> impl Iterator<Item = &Vec<Vec3>> + '_ {
        self.leaders.iter().chain(self.roots.iter().flat_map(|r| r.leaders.iter()))
    }

    /// Every leader point and landing, mutable (for transforms).
    pub fn points_mut(&mut self) -> impl Iterator<Item = &mut Vec3> + '_ {
        self.leaders
            .iter_mut()
            .flatten()
            .chain(std::iter::once(&mut self.landing))
            .chain(self.roots.iter_mut().flat_map(|r| r.leaders.iter_mut().flatten().chain(std::iter::once(&mut r.landing))))
    }

    /// The landing each leader runs to, by [`all_leaders`](Self::all_leaders) index.
    pub fn landing_of(&self, leader: usize) -> Option<Vec3> {
        let mut i = leader;
        if i < self.leaders.len() {
            return Some(self.landing);
        }
        i -= self.leaders.len();
        for r in &self.roots {
            if i < r.leaders.len() {
                return Some(r.landing);
            }
            i -= r.leaders.len();
        }
        None
    }

    /// Remove leader `i` (by [`all_leaders`](Self::all_leaders) index); a further root left with
    /// no leader goes too. False when there is no such leader.
    pub fn remove_leader(&mut self, i: usize) -> bool {
        if i < self.leaders.len() {
            self.leaders.remove(i);
            // The main landing keeps the content: with no leader of its own left, a further
            // root's landing takes its place.
            if self.leaders.is_empty() && !self.roots.is_empty() {
                let r = self.roots.remove(0);
                self.landing = r.landing;
                self.leaders = r.leaders;
            }
            return true;
        }
        let mut j = i - self.leaders.len();
        for k in 0..self.roots.len() {
            let n = self.roots[k].leaders.len();
            if j < n {
                self.roots[k].leaders.remove(j);
                if self.roots[k].leaders.is_empty() {
                    self.roots.remove(k);
                }
                return true;
            }
            j -= n;
        }
        false
    }

    /// The grips in order: the main landing's leader points, the main landing, then each further
    /// root's leader points and its landing.
    pub fn grip_points(&self) -> Vec<Vec2> {
        let mut out: Vec<Vec2> = self.leaders.iter().flatten().map(|v| v.xy()).collect();
        out.push(self.landing.xy());
        for r in &self.roots {
            out.extend(r.leaders.iter().flatten().map(|v| v.xy()));
            out.push(r.landing.xy());
        }
        out
    }

    /// What grip `index` of [`grip_points`](Self::grip_points) is.
    pub fn grip_ref(&self, index: usize) -> Option<MLeaderGrip> {
        let mut at = 0usize;
        for (l, pts) in self.leaders.iter().enumerate() {
            if index < at + pts.len() {
                return Some(MLeaderGrip::Point(l, index - at));
            }
            at += pts.len();
        }
        if index == at {
            return Some(MLeaderGrip::Landing);
        }
        at += 1;
        for (r, root) in self.roots.iter().enumerate() {
            for (l, pts) in root.leaders.iter().enumerate() {
                if index < at + pts.len() {
                    return Some(MLeaderGrip::RootPoint(r, l, index - at));
                }
                at += pts.len();
            }
            if index == at {
                return Some(MLeaderGrip::RootLanding(r));
            }
            at += 1;
        }
        None
    }

    /// The content's box as far as the multileader alone tells: the text's approximate box, or
    /// the block's insertion point. `None` without content.
    pub fn content_box(&self) -> Option<cadcraft_geom::Bounds2> {
        if let Some(t) = &self.text {
            if crate::extents::blank(&t.contents) {
                return Some(cadcraft_geom::Bounds2::from_points([t.insert.xy()]));
            }
            return Some(crate::extents::mtext_box(t));
        }
        self.block.as_ref().map(|b| cadcraft_geom::Bounds2::from_points([b.insert.xy()]))
    }

    /// Add a leader from `arrow`. An arrow beyond the content from the main landing gets a landing
    /// on that side (a further root, mirrored from the main landing across `content`, the content's
    /// box; the multileader's own estimate when `None`); otherwise the leader runs to the main
    /// landing.
    pub fn add_leader(&mut self, arrow: Vec3, content: Option<cadcraft_geom::Bounds2>) {
        let b = content.filter(|b| b.min.is_finite() && b.max.is_finite() && b.min.x <= b.max.x).or_else(|| self.content_box());
        let Some(b) = b.filter(|_| !self.leaders.is_empty()) else {
            self.leaders.push(vec![arrow]);
            return;
        };
        let c = b.center();
        // The side of the content the main landing is on: -1 left, +1 right.
        let side = if self.landing.x <= c.x { -1.0 } else { 1.0 };
        if (arrow.x - c.x) * side >= 0.0 {
            self.leaders.push(vec![arrow]);
            return;
        }
        if let Some(r) = self.roots.iter_mut().find(|r| (r.landing.x - c.x) * side < 0.0) {
            r.leaders.push(vec![arrow]);
            return;
        }
        let (near, far) = if side < 0.0 { (b.min.x, b.max.x) } else { (b.max.x, b.min.x) };
        let off = (near - self.landing.x).abs();
        let landing = Vec3::new(far - side * off, self.landing.y, self.landing.z);
        self.roots.push(LeaderRoot { landing, leaders: vec![vec![arrow]] });
    }

    /// The [`all_leaders`](Self::all_leaders) index of the leader whose arrow end is grip `index`.
    pub fn leader_at_grip(&self, index: usize) -> Option<usize> {
        match self.grip_ref(index)? {
            MLeaderGrip::Point(l, 0) => Some(l),
            MLeaderGrip::RootPoint(r, l, 0) => Some(self.leaders.len() + self.roots.iter().take(r).map(|x| x.leaders.len()).sum::<usize>() + l),
            _ => None,
        }
    }
}
