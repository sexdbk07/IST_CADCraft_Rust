//! Grips of an associative array, as AutoCAD shows them on a selected array: a rectangular
//! array's column and row spacing (at the second column and row) and counts (at the last), a
//! polar array's angle between items (at the second item) and fill angle (at the last), and a path
//! array's item spacing (at the second item) and item count (at the last), measured along its path.
//! Dragging one runs ARRAYEDIT with the new value ([`Session::start_array_grip`]).

use cadcraft_doc::{ArrayKind, ArrayParams, Drawing, EntityKind, Handle};
use cadcraft_geom::{Mat3, Vec2};
use serde_json::{Value, json};

use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Running, Session, Step};

/// What an array grip changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayGripKind {
    ColSpacing,
    Cols,
    RowSpacing,
    Rows,
    /// Polar: the angle between items.
    ItemAngle,
    /// Polar: the angle the items fill.
    Fill,
    /// Path: the distance between items along the path.
    PathSpacing,
    /// Path: the number of items.
    PathCount,
}

impl ArrayGripKind {
    /// The grip's tooltip.
    pub fn label(self) -> &'static str {
        match self {
            ArrayGripKind::ColSpacing => "Column spacing",
            ArrayGripKind::Cols => "Column count",
            ArrayGripKind::RowSpacing => "Row spacing",
            ArrayGripKind::Rows => "Row count",
            ArrayGripKind::ItemAngle => "Angle between items",
            ArrayGripKind::Fill => "Fill angle",
            ArrayGripKind::PathSpacing => "Item spacing",
            ArrayGripKind::PathCount => "Item count",
        }
    }
}

/// One array grip: where it is (world) and the way its value grows on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrayGrip {
    pub kind: ArrayGripKind,
    pub at: Vec2,
    pub dir: Vec2,
}

/// The array block reference `h`: its block-to-world transform and parameters.
fn array(d: &Drawing, h: Handle) -> Option<(Mat3, ArrayParams)> {
    let e = d.entity(h)?;
    let p = d.array_params(e)?;
    let EntityKind::Insert(ins) = &e.kind else { return None };
    let base = d.block(&ins.block).map_or(Vec2::ZERO, |b| b.base.xy());
    Some((ins.transform(base), p))
}

/// The grips of the associative array `h` (none for another object).
pub fn array_grips(d: &Drawing, h: Handle) -> Vec<ArrayGrip> {
    let Some((m, p)) = array(d, h) else { return Vec::new() };
    let g = |kind, at: Vec2, dir: Vec2| ArrayGrip { kind, at: m.apply(at), dir: m.apply_vec(dir).normalized() };
    let mut out = Vec::new();
    match &p.kind {
        ArrayKind::Rect(r) => {
            let (u, v) = (Vec2::from_angle(r.axis_angle), Vec2::from_angle(r.axis_angle).perp());
            if r.cols > 2 {
                out.push(g(ArrayGripKind::ColSpacing, u * r.col_spacing, u));
            }
            if r.cols > 1 {
                out.push(g(ArrayGripKind::Cols, u * (r.col_spacing * f64::from(r.cols - 1)), u));
            }
            if r.rows > 2 {
                out.push(g(ArrayGripKind::RowSpacing, v * r.row_spacing, v));
            }
            if r.rows > 1 {
                out.push(g(ArrayGripKind::Rows, v * (r.row_spacing * f64::from(r.rows - 1)), v));
            }
        }
        ArrayKind::Path(pa) => {
            // At the second item (the spacing) and the last (the count), pointing along the path.
            let items = p.items().unwrap_or_default();
            let row: Vec<_> = items.iter().filter(|it| it.level == 0).collect();
            let along = |i: u32| pa.at_length(pa.spacing * f64::from(i)).map(|(_, t)| t);
            if row.len() > 2
                && let (Some(it), Some(t)) = (row.get(1), along(1))
            {
                out.push(g(ArrayGripKind::PathSpacing, it.insert.xy(), t));
            }
            if row.len() > 1
                && let Some(it) = row.last()
                && let Some(t) = along(it.i)
            {
                out.push(g(ArrayGripKind::PathCount, it.insert.xy(), t));
            }
        }
        ArrayKind::Polar(_) => {
            let items = p.items().unwrap_or_default();
            let ring: Vec<_> = items.iter().filter(|it| it.j == 0 && it.level == 0).collect();
            let ArrayKind::Polar(pa) = &p.kind else { return out };
            let tangent = |at: Vec2| (at - pa.center).perp() * pa.fill.signum();
            if ring.len() > 2
                && let Some(it) = ring.get(1)
            {
                out.push(g(ArrayGripKind::ItemAngle, it.insert.xy(), tangent(it.insert.xy())));
            }
            if ring.len() > 1
                && let Some(it) = ring.last()
            {
                out.push(g(ArrayGripKind::Fill, it.insert.xy(), tangent(it.insert.xy())));
            }
        }
    }
    out.retain(|g| g.at.is_finite() && g.dir.is_finite());
    out
}

/// `{key: v}`.
fn one(key: &str, v: Value) -> Value {
    let mut o = serde_json::Map::new();
    o.insert(key.into(), v);
    Value::Object(o)
}

/// ARRAYEDIT's parameters for array grip `kind` of `h` dragged to `to` (world), if it changes
/// anything.
pub fn array_grip_edit(d: &Drawing, h: Handle, kind: ArrayGripKind, to: Vec2) -> Option<Value> {
    let (m, p) = array(d, h)?;
    let local = m.inverse()?.apply(to);
    let deg = |a: f64| a.to_degrees();
    match (&p.kind, kind) {
        (ArrayKind::Rect(r), ArrayGripKind::ColSpacing | ArrayGripKind::Cols | ArrayGripKind::RowSpacing | ArrayGripKind::Rows) => {
            let (u, v) = (Vec2::from_angle(r.axis_angle), Vec2::from_angle(r.axis_angle).perp());
            let (along, spacing, count) = match kind {
                ArrayGripKind::ColSpacing | ArrayGripKind::Cols => (local.dot(u), r.col_spacing, r.cols),
                _ => (local.dot(v), r.row_spacing, r.rows),
            };
            let cols = matches!(kind, ArrayGripKind::ColSpacing | ArrayGripKind::Cols);
            match kind {
                // The spacing grip sits at the second item: its distance is the spacing.
                ArrayGripKind::ColSpacing | ArrayGripKind::RowSpacing => {
                    (along.abs() > 1e-9 && (along - spacing).abs() > 1e-12).then(|| one(if cols { "colSpacing" } else { "rowSpacing" }, json!(along)))
                }
                // The count grip: as many items as fit up to it at the spacing.
                _ => {
                    if spacing.abs() < 1e-12 {
                        return None;
                    }
                    let n = (along / spacing).round().max(0.0) as u64 + 1;
                    let n = n.min(100_000) as u32;
                    (n != count).then(|| one(if cols { "cols" } else { "rows" }, json!(n)))
                }
            }
        }
        (ArrayKind::Polar(pa), ArrayGripKind::ItemAngle | ArrayGripKind::Fill) => {
            let a0 = (Vec2::ZERO - pa.center).angle();
            let a1 = (local - pa.center).angle();
            if !(a0.is_finite() && a1.is_finite()) || local.dist(pa.center) < 1e-12 {
                return None;
            }
            // The turn from the base point to the grip, the way the array goes.
            let mut turn = (a1 - a0).rem_euclid(std::f64::consts::TAU);
            if pa.fill < 0.0 {
                turn -= std::f64::consts::TAU;
            }
            if turn.abs() < 1e-9 {
                return None;
            }
            match kind {
                ArrayGripKind::ItemAngle => Some(json!({ "angleBetween": deg(turn) })),
                _ => Some(json!({ "angle": deg(turn) })),
            }
        }
        (ArrayKind::Path(pa), ArrayGripKind::PathSpacing | ArrayGripKind::PathCount) => {
            let along = pa.length_at(local);
            if kind == ArrayGripKind::PathSpacing {
                // The spacing is set: the items no longer divide the path.
                return (along > 1e-9 && (along - pa.spacing).abs() > 1e-12).then(|| json!({ "spacing": along, "divide": false }));
            }
            if pa.spacing.abs() < 1e-12 {
                return None;
            }
            let n = ((along / pa.spacing).round().max(0.0) as u64 + 1).min(100_000) as u32;
            (n != pa.items).then(|| json!({ "items": n }))
        }
        _ => None,
    }
}

/// Dragging an array grip.
struct ArrayGripM {
    handle: Handle,
    kind: ArrayGripKind,
    from: Vec2,
}

impl Interactive for ArrayGripM {
    fn name(&self) -> &'static str {
        "ARRAY GRIP"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        Prompt::new(format!("** {} ** Specify new location", self.kind.label().to_uppercase()), Accept::POINT).kw(&["eXit"]).base(self.from)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        match i {
            Input::Point(to) => {
                let Some(mut p) = array_grip_edit(s.doc()?, self.handle, self.kind, to) else { return Ok(Step::Done) };
                p["handle"] = json!(self.handle.hex());
                super::edit::run_arrayedit(s, &p)?;
                Ok(Step::Done)
            }
            Input::Enter | Input::Keyword(_) => Ok(Step::Cancel),
            _ => Ok(Step::Continue),
        }
    }
}

impl Session {
    /// Start dragging array grip `kind` of the associative array `handle` (the UI's array
    /// grips); the point picked next sets the new value through ARRAYEDIT.
    pub fn start_array_grip(&mut self, handle: Handle, kind: ArrayGripKind) -> Result<()> {
        if self.running.is_some() {
            self.cancel();
        }
        let g = array_grips(self.doc()?, handle).into_iter().find(|g| g.kind == kind).ok_or_else(|| EngineError::Other("no such grip".into()))?;
        let machine = crate::guard::Guarded::wrap(Box::new(ArrayGripM { handle, kind, from: g.at }));
        let st = self.state()?;
        let (before, selection_before) = (st.doc.clone(), st.selection.clone());
        self.running = Some(Running { id: "grip".into(), machine, before, selection_before });
        self.pending_window = None;
        self.point_mods.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle(v: &Value) -> Handle {
        Handle::parse_hex(v["handle"].as_str().expect("an associative array")).unwrap()
    }

    /// A rectangular array's spacing and count grips sit at the second and last items and drag
    /// to a new spacing or count; a polar array's to a new angle between items or fill.
    #[test]
    fn array_grips_change_spacing_counts_and_angles() {
        let mut s = Session::new();
        s.execute("circle", &json!({ "center": [0, 0], "radius": 1 })).unwrap();
        let c = s.doc().unwrap().model.last().unwrap().handle;
        let a = handle(&s.execute("arrayrect", &json!({ "handles": [c.hex()], "rows": 3, "cols": 4, "rowSpacing": 5, "colSpacing": 10, "base": [0, 0] })).unwrap());
        let grips = array_grips(s.doc().unwrap(), a);
        let at = |k: ArrayGripKind| grips.iter().find(|g| g.kind == k).map(|g| g.at).expect("the grip");
        assert!(at(ArrayGripKind::ColSpacing).near(Vec2::new(10.0, 0.0), 1e-9));
        assert!(at(ArrayGripKind::Cols).near(Vec2::new(30.0, 0.0), 1e-9));
        assert!(at(ArrayGripKind::Rows).near(Vec2::new(0.0, 10.0), 1e-9));
        let params = |s: &Session| s.doc().unwrap().entity(a).and_then(|e| s.doc().unwrap().array_params(e)).unwrap();
        s.start_array_grip(a, ArrayGripKind::Cols).unwrap();
        s.input(Input::Point(Vec2::new(51.0, 3.0))).unwrap();
        let ArrayKind::Rect(r) = params(&s).kind else { panic!() };
        assert_eq!(r.cols, 6, "as many columns as fit to the grip");
        s.start_array_grip(a, ArrayGripKind::ColSpacing).unwrap();
        s.input(Input::Point(Vec2::new(12.0, 0.0))).unwrap();
        let ArrayKind::Rect(r) = params(&s).kind else { panic!() };
        assert!((r.col_spacing - 12.0).abs() < 1e-9);

        s.execute("circle", &json!({ "center": [100, 0], "radius": 1 })).unwrap();
        let c2 = s.doc().unwrap().model.last().unwrap().handle;
        let p = handle(&s.execute("arraypolar", &json!({ "handles": [c2.hex()], "center": [80, 0], "count": 4, "angle": 90, "base": [100, 0] })).unwrap());
        let pg = array_grips(s.doc().unwrap(), p);
        let fill = pg.iter().find(|g| g.kind == ArrayGripKind::Fill).expect("fill grip");
        assert!(fill.at.near(Vec2::new(80.0, 20.0), 1e-6), "{:?}", fill.at);
        s.start_array_grip(p, ArrayGripKind::Fill).unwrap();
        s.input(Input::Point(Vec2::new(60.0, 0.0))).unwrap();
        let ArrayKind::Polar(pa) = params_of(&s, p).kind else { panic!() };
        assert!((pa.fill - 180.0).abs() < 1e-6, "{}", pa.fill);
    }

    fn params_of(s: &Session, h: Handle) -> ArrayParams {
        s.doc().unwrap().entity(h).and_then(|e| s.doc().unwrap().array_params(e)).unwrap()
    }
}
