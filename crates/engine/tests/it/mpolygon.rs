//! MPOLYGON: one filled polygon with holes from closed objects, flagged so it draws its boundary.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle};
use serde_json::json;

fn hx(v: &serde_json::Value) -> String {
    v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap_or_else(|| panic!("no handle in {v}")).to_string()
}

#[test]
fn mpolygon_takes_in_an_outline_and_its_hole() {
    let mut s = Session::new();
    let outer = hx(&s.execute("rectang", &json!({ "p1": [0, 0], "p2": [10, 10] })).unwrap());
    let hole = hx(&s.execute("circle", &json!({ "center": [5, 5], "radius": 2 })).unwrap());
    let r = s.execute("mpolygon", &json!({ "handles": [outer, hole] })).unwrap();
    let d = s.doc().unwrap();
    let e = d.entity(Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap()).unwrap();
    let EntityKind::Hatch(h) = &e.kind else { panic!("not a hatch: {:?}", e.kind) };
    assert!(h.mpolygon && h.solid && !h.associative);
    assert_eq!(h.loops.len(), 2, "the outline and the hole");
    assert_eq!(e.kind.type_name(), "MPolygon");
    assert_eq!(e.kind.dxf_name(), "MPOLYGON");
    assert_eq!(d.model.len(), 1, "the objects became the MPolygon");

    // `keep` leaves them; a pattern can be given.
    let mut s = Session::new();
    let outer = hx(&s.execute("rectang", &json!({ "p1": [0, 0], "p2": [10, 10] })).unwrap());
    let r = s.execute("mpolygon", &json!({ "handles": [outer], "pattern": "ANSI31", "keep": true })).unwrap();
    let d = s.doc().unwrap();
    assert_eq!(d.model.len(), 2);
    let e = d.entity(Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap()).unwrap();
    assert!(matches!(&e.kind, EntityKind::Hatch(h) if h.mpolygon && h.pattern == "ANSI31"));
    // An open object makes no MPolygon.
    let mut s = Session::new();
    let l = hx(&s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap());
    assert!(s.execute("mpolygon", &json!({ "handles": [l] })).is_err());
}
