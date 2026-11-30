//! Associative path arrays (ARRAYPATH with `associative`, or the interactive command under
//! ARRAYASSOCIATIVITY): one block reference that keeps its path and follows the path object.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{ArrayKind, Drawing, Entity, EntityKind, Handle};
use cadcraft_engine::geom::{Mat3, Vec2};
use serde_json::json;

fn hx(v: &serde_json::Value) -> String {
    v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap_or_else(|| panic!("no handle in {v}")).to_string()
}

/// World centres of the circles `e` draws through nested block references.
fn circles(d: &Drawing, e: &Entity) -> Vec<Vec2> {
    fn walk(d: &Drawing, e: &Entity, m: Mat3, depth: usize, out: &mut Vec<Vec2>) {
        match &e.kind {
            EntityKind::Circle(c) => out.push(m.apply(c.center.xy())),
            EntityKind::Insert(i) if depth < 8 => {
                let b = d.block(&i.block).unwrap();
                let im = m.then_before(i.transform(b.base.xy()));
                for be in b.entities.iter() {
                    walk(d, be, im, depth + 1, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(d, e, Mat3::IDENTITY, 0, &mut out);
    out.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    out
}

fn array_circles(s: &Session, h: &str) -> Vec<Vec2> {
    let d = s.doc().unwrap();
    circles(d, d.entity(Handle::parse_hex(h).unwrap()).unwrap())
}

/// A dot above a 10-unit line, arrayed along it: the array and the line's handle.
fn dot_on_line(s: &mut Session, extra: serde_json::Value) -> (String, String) {
    let dot = hx(&s.execute("circle", &json!({"center": [0, 1], "radius": 0.25})).unwrap());
    let line = hx(&s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap());
    let mut p = json!({"handles": [dot], "path": line, "associative": true});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    let r = s.execute("arraypath", &p).unwrap();
    assert_eq!(r["associative"], true);
    (hx(&r), line)
}

#[test]
fn an_associative_path_array_is_one_object_with_its_items_on_the_path() {
    let mut s = Session::new();
    let (arr, _) = dot_on_line(&mut s, json!({"count": 3}));
    assert_eq!(s.doc().unwrap().model.len(), 2, "the line and the array");
    let c = array_circles(&s, &arr);
    assert_eq!(c.len(), 3);
    assert!(c.iter().all(|p| (p.y - 1.0).abs() < 1e-9), "{c:?}");
    assert!(c[0].x.abs() < 1e-9 && (c[2].x - 10.0).abs() < 1e-9, "{c:?}");
    let d = s.doc().unwrap();
    let p = d.array_params(d.entity(Handle::parse_hex(&arr).unwrap()).unwrap()).unwrap();
    assert!(matches!(p.kind, ArrayKind::Path(ref k) if k.items == 3 && k.divide));
}

#[test]
fn a_divided_path_array_spreads_over_its_lengthened_path() {
    let mut s = Session::new();
    let (arr, line) = dot_on_line(&mut s, json!({"count": 3}));
    let before = array_circles(&s, &arr);
    s.execute("scale", &json!({"handles": [line], "base": [0, 0], "factor": 2})).unwrap();
    let after = array_circles(&s, &arr);
    assert_eq!(after.len(), before.len());
    assert!(after[2].x > before[2].x + 1.0, "the last item moved out with the path's end: {after:?}");
    assert!(after[0].near(before[0], 1e-9), "the first stays at the path's start");
    // Undo puts the path and the array back together.
    s.execute("u", &json!({})).unwrap();
    assert_eq!(array_circles(&s, &arr), before);
}

#[test]
fn a_measured_path_array_drops_items_past_a_shortened_path() {
    let mut s = Session::new();
    let (arr, line) = dot_on_line(&mut s, json!({"spacing": 4}));
    assert_eq!(array_circles(&s, &arr).len(), 3);
    s.execute("scale", &json!({"handles": [line], "base": [0, 0], "factor": 0.5})).unwrap();
    let short = array_circles(&s, &arr);
    assert!(short.len() < 3, "{short:?}");
    assert!(short.iter().all(|p| p.x <= 5.0 + 1e-9), "every item is on the shorter path: {short:?}");
    s.execute("scale", &json!({"handles": [line], "base": [0, 0], "factor": 2})).unwrap();
    assert_eq!(array_circles(&s, &arr).len(), 3, "lengthened again, the items come back");
}

#[test]
fn an_aligned_path_array_turns_with_its_rotated_path() {
    let mut s = Session::new();
    let (arr, line) = dot_on_line(&mut s, json!({"count": 2}));
    s.execute("rotate", &json!({"handles": [line], "base": [0, 0], "angle": 90})).unwrap();
    let c = array_circles(&s, &arr);
    // The path now runs up the Y axis; the dot, a unit to the path's left, is now at x = -1.
    assert_eq!(c.len(), 2);
    assert!(c.iter().all(|p| (p.x + 1.0).abs() < 1e-9), "{c:?}");
    assert!(c.iter().any(|p| (p.y - 10.0).abs() < 1e-9), "{c:?}");
}

#[test]
fn moving_only_the_array_leaves_it_where_it_was_put() {
    let mut s = Session::new();
    let (arr, _) = dot_on_line(&mut s, json!({"count": 3}));
    let before = array_circles(&s, &arr);
    s.execute("move", &json!({"handles": [arr], "delta": [0, 5]})).unwrap();
    let after = array_circles(&s, &arr);
    assert!(after.iter().zip(&before).all(|(a, b)| a.near(*b + Vec2::new(0.0, 5.0), 1e-9)), "{after:?}");
}

#[test]
fn path_array_grips_set_the_spacing_and_the_count() {
    use cadcraft_engine::cmd::{ArrayGripKind, array_grip_edit, array_grips};
    let mut s = Session::new();
    let (arr, _) = dot_on_line(&mut s, json!({"count": 5}));
    let h = Handle::parse_hex(&arr).unwrap();
    let grips = array_grips(s.doc().unwrap(), h);
    let at = |k: ArrayGripKind| grips.iter().find(|g| g.kind == k).map(|g| g.at).unwrap_or_else(|| panic!("no {k:?} grip in {grips:?}"));
    // The spacing grip at the second item (2.5 along), the count grip at the last (10 along).
    assert!(at(ArrayGripKind::PathSpacing).near(Vec2::new(2.5, 0.0), 1e-9));
    assert!(at(ArrayGripKind::PathCount).near(Vec2::new(10.0, 0.0), 1e-9));
    // Dragged a little off the path, the spacing grip measures along it.
    let p = array_grip_edit(s.doc().unwrap(), h, ArrayGripKind::PathSpacing, Vec2::new(2.0, 0.7)).unwrap();
    assert!((p["spacing"].as_f64().unwrap() - 2.0).abs() < 1e-9 && p["divide"] == false, "{p}");
    let mut q = p.clone();
    q["handle"] = json!(arr);
    s.execute("arrayedit", &q).unwrap();
    let c = array_circles(&s, &arr);
    assert!(c.iter().any(|p| (p.x - 2.0).abs() < 1e-9), "items 2 apart now: {c:?}");
    // The count grip dragged back to 4 along gives 3 items (0, 2, 4).
    let p = array_grip_edit(s.doc().unwrap(), Handle::parse_hex(&arr).unwrap(), ArrayGripKind::PathCount, Vec2::new(4.0, 0.0)).unwrap();
    assert_eq!(p["items"], 3, "{p}");
}
