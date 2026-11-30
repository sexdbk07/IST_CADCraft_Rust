use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::{Arc, Vec2};
use serde_json::{Value, json};

use super::{GripMode, stretch_grip};
use crate::Session;

fn h(r: &Value) -> Handle {
    Handle::parse_hex(r["handle"].as_str().or_else(|| r["handles"][0].as_str()).unwrap()).unwrap()
}

fn kind(s: &Session, h: Handle) -> EntityKind {
    s.doc().unwrap().entity(h).unwrap().kind.clone()
}

fn near(a: Vec2, x: f64, y: f64) -> bool {
    a.near(Vec2::new(x, y), 1e-6)
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

#[test]
fn line_and_circle_grips() {
    let mut s = Session::new();
    let l = h(&s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap());
    s.grip_edit(l, 0, v(1.0, 1.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.a.xy(), 1.0, 1.0) && near(x.b.xy(), 10.0, 0.0)));
    // Midpoint grip moves the whole line.
    let mid = s.grips_of(l).unwrap()[1];
    s.grip_edit(l, 1, mid + v(0.0, 5.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.a.xy(), 1.0, 6.0) && near(x.b.xy(), 10.0, 5.0)));
    s.execute("grip.move", &json!({"handle": l.hex(), "index": 2, "to": [20, 5]})).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.b.xy(), 20.0, 5.0)));
    // Each edit is one undo step.
    s.undo().unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.b.xy(), 10.0, 5.0)));

    let c = h(&s.execute("circle", &json!({"center": [0, 0], "radius": 2})).unwrap());
    s.grip_edit(c, 2, v(0.0, 5.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, c), EntityKind::Circle(x) if (x.radius - 5.0).abs() < 1e-9));
    s.grip_edit(c, 0, v(3.0, 3.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, c), EntityKind::Circle(x) if near(x.center.xy(), 3.0, 3.0) && (x.radius - 5.0).abs() < 1e-9));
    assert!(s.grip_edit(c, 1, v(3.0, 3.0), GripMode::Stretch).is_err(), "zero radius refused");
    assert!(s.grip_edit(c, 99, v(3.0, 3.0), GripMode::Stretch).is_err());
}

#[test]
fn arc_and_ellipse_grips() {
    let mut s = Session::new();
    let a = h(&s.execute("arc", &json!({"center": [0, 0], "radius": 1, "start": 0, "end": 180})).unwrap());
    // Midpoint grip: three-point reshape through the new point.
    s.grip_edit(a, 1, v(0.0, 2.0), GripMode::Stretch).unwrap();
    let EntityKind::Arc(x) = kind(&s, a) else { panic!() };
    let g = Arc::new(x.center.xy(), x.radius, x.start, x.end);
    assert!(near(g.start_point(), 1.0, 0.0) && near(g.end_point(), -1.0, 0.0) && near(g.mid_point(), 0.0, 2.0));
    // End grip.
    s.grip_edit(a, 2, v(-3.0, 0.0), GripMode::Stretch).unwrap();
    let EntityKind::Arc(x) = kind(&s, a) else { panic!() };
    assert!(near(Arc::new(x.center.xy(), x.radius, x.start, x.end).end_point(), -3.0, 0.0));
    // Center grip moves.
    let c0 = s.grips_of(a).unwrap()[3];
    s.grip_edit(a, 3, c0 + v(10.0, 0.0), GripMode::Stretch).unwrap();
    let EntityKind::Arc(y) = kind(&s, a) else { panic!() };
    assert!((y.center.x - x.center.x - 10.0).abs() < 1e-9 && (y.radius - x.radius).abs() < 1e-9);

    let e = h(&s.execute("ellipse", &json!({"center": [0, 0], "major": [4, 0], "ratio": 0.5})).unwrap());
    s.grip_edit(e, 2, v(0.0, 1.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, e), EntityKind::Ellipse(x) if (x.ratio - 0.25).abs() < 1e-9));
    s.grip_edit(e, 1, v(0.0, 6.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, e), EntityKind::Ellipse(x) if near(x.major.xy(), 0.0, 6.0) && (x.ratio - 1.0 / 6.0).abs() < 1e-9));
    // Dragging the minor grip past the major length swaps the axes.
    s.grip_edit(e, 2, v(-8.0, 0.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, e), EntityKind::Ellipse(x) if (x.major.xy().len() - 8.0).abs() < 1e-9 && (x.ratio - 0.75).abs() < 1e-9));
}

#[test]
fn degenerate_ellipse_cannot_move_from_its_center_grip() {
    let ellipse = EntityKind::Ellipse(cadcraft_doc::Ellipse {
        center: cadcraft_geom::Vec3::ZERO,
        major: cadcraft_geom::Vec3::ZERO,
        ratio: 0.5,
        start: 0.0,
        end: cadcraft_geom::TAU,
    });
    assert!(super::stretch_grip(&ellipse, 0, v(1.0, 1.0)).is_none());
}

#[test]
fn polyline_grips() {
    let mut s = Session::new();
    let p = h(&s.execute("pline", &json!({"vertices": [[0, 0], {"p": [10, 0], "bulge": 0.0}, {"p": [10, 10], "bulge": 1.0}, [0, 10]]})).unwrap());
    // Grips: v0, m0, v1, m1, v2, m2, v3.
    assert_eq!(s.grips_of(p).unwrap().len(), 7);
    s.grip_edit(p, 0, v(-1.0, -1.0), GripMode::Stretch).unwrap();
    let EntityKind::LwPolyline(pl) = kind(&s, p) else { panic!() };
    assert!(near(pl.vertices[0].p, -1.0, -1.0));
    // Line segment midpoint: moves the segment.
    let m1 = s.grips_of(p).unwrap()[3];
    s.grip_edit(p, 3, m1 + v(2.0, 0.0), GripMode::Stretch).unwrap();
    let EntityKind::LwPolyline(pl) = kind(&s, p) else { panic!() };
    assert!(near(pl.vertices[1].p, 12.0, 0.0) && near(pl.vertices[2].p, 12.0, 10.0));
    // Arc segment midpoint: adjusts the bulge so the arc passes through the point.
    s.grip_edit(p, 5, v(6.0, 12.0), GripMode::Stretch).unwrap();
    let EntityKind::LwPolyline(pl) = kind(&s, p) else { panic!() };
    assert!(near(pl.vertices[2].p, 12.0, 10.0) && near(pl.vertices[3].p, 0.0, 10.0));
    let segs = cadcraft_geom::Polyline { vertices: pl.vertices.clone(), closed: false }.segments();
    assert!(segs[2].mid().near(v(6.0, 12.0), 1e-6), "{:?}", segs[2].mid());
    assert!(s.grip_edit(p, 7, v(0.0, 0.0), GripMode::Stretch).is_err());
    // Closed polylines have a closing-segment midpoint grip.
    let r = h(&s.execute("rectang", &json!({"p1": [20, 0], "p2": [24, 2]})).unwrap());
    assert_eq!(s.grips_of(r).unwrap().len(), 8);
    s.grip_edit(r, 7, v(19.0, 1.0), GripMode::Stretch).unwrap();
    let EntityKind::LwPolyline(pl) = kind(&s, r) else { panic!() };
    assert!(near(pl.vertices[3].p, 19.0, 2.0) && near(pl.vertices[0].p, 19.0, 0.0));
    // A zero-length segment keeps grip indices aligned with EntityKind::grips().
    let d = h(&s.execute("pline", &json!({"vertices": [[0, 50], [0, 50], [5, 50]]})).unwrap());
    let g = s.grips_of(d).unwrap();
    assert_eq!(g.len(), 4);
    s.grip_edit(d, 3, v(5.0, 55.0), GripMode::Stretch).unwrap();
    let EntityKind::LwPolyline(pl) = kind(&s, d) else { panic!() };
    assert!(near(pl.vertices[2].p, 5.0, 55.0), "{pl:?}");
}

#[test]
fn spline_text_insert_and_dimension_grips() {
    let mut s = Session::new();
    let sp = h(&s.execute("spline", &json!({"fit": [[0, 0], [2, 2], [4, 0]]})).unwrap());
    s.grip_edit(sp, 1, v(2.0, 4.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, sp), EntityKind::Spline(x) if near(x.fit[1], 2.0, 4.0) && near(x.eval(x.domain().0), 0.0, 0.0)));
    let cv = h(&s.execute("spline", &json!({"control": [[0, 10], [2, 12], [4, 10]]})).unwrap());
    s.grip_edit(cv, 2, v(5.0, 9.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, cv), EntityKind::Spline(x) if near(x.control[2], 5.0, 9.0)));

    let t = h(&s.execute("text", &json!({"at": [1, 1], "text": "Hi", "justify": "C"})).unwrap());
    s.grip_edit(t, 0, v(3.0, 4.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, t), EntityKind::Text(x) if near(x.insert.xy(), 3.0, 4.0) && near(x.align_pt.unwrap().xy(), 3.0, 4.0)));

    let dot = h(&s.execute("circle", &json!({"center": [0, 0], "radius": 0.1})).unwrap());
    s.execute("block", &json!({"name": "B", "base": [0, 0], "handles": [dot.hex()], "keep": "delete"})).unwrap();
    let ins = h(&s.execute("insert", &json!({"name": "B", "at": [5, 5]})).unwrap());
    s.grip_edit(ins, 0, v(6.0, 7.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, ins), EntityKind::Insert(x) if near(x.insert.xy(), 6.0, 7.0)));

    let d = h(&s.execute("dimlinear", &json!({"p1": [0, 0], "p2": [10, 0], "at": [5, 2]})).unwrap());
    let g = s.grips_of(d).unwrap();
    // Two extension line origins, the two arrows (defpt and the first arrow's) and the text.
    assert_eq!(g.len(), 5);
    s.grip_edit(d, 3, v(5.0, 6.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, d), EntityKind::Dimension(x) if x.user_text_pos && near(x.text_mid.xy(), 5.0, 6.0)));
    s.grip_edit(d, 1, v(12.0, 0.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, d), EntityKind::Dimension(x) if near(x.p14.xy(), 12.0, 0.0)));
}

#[test]
fn other_entity_grips() {
    let mut s = Session::new();
    let x = h(&s.execute("xline", &json!({"base": [0, 0], "angle": 0})).unwrap());
    s.grip_edit(x, 1, v(0.0, 3.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, x), EntityKind::XLine(r) if near(r.dir.xy(), 0.0, 1.0)));
    let p3 = h(&s.execute("3dpoly", &json!({"points": [[0, 0, 4], [1, 0, 5]]})).unwrap());
    s.grip_edit(p3, 1, v(2.0, 2.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, p3), EntityKind::Polyline3d(p) if near(p.points[1].xy(), 2.0, 2.0) && p.points[1].z == 5.0));
    let w = h(&s.execute("wipeout", &json!({"points": [[0, 0], [2, 0], [2, 2]]})).unwrap());
    s.grip_edit(w, 2, v(3.0, 3.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, w), EntityKind::Wipeout(p) if near(p.boundary[2], 3.0, 3.0)));
    let pt = h(&s.execute("point", &json!({"at": [1, 1]})).unwrap());
    s.grip_edit(pt, 0, v(2.0, 2.0), GripMode::Stretch).unwrap();
    assert!(matches!(kind(&s, pt), EntityKind::Point(p) if near(p.p.xy(), 2.0, 2.0)));
}

#[test]
fn wipeout_grips_reject_the_closing_marker_and_hostile_input() {
    let kind = EntityKind::Wipeout(cadcraft_doc::Wipeout { boundary: vec![v(0.0, 0.0), v(7.0, 1.0), v(3.0, 7.0), v(0.0, 0.0)] });
    for (index, to) in [(3, v(2.0, 2.0)), (usize::MAX, v(2.0, 2.0)), (0, v(f64::NAN, 0.0)), (0, v(0.0, f64::INFINITY))] {
        assert!(stretch_grip(&kind, index, to).is_none());
    }
    for boundary in [vec![], vec![v(0.0, 0.0)], vec![v(0.0, 0.0), v(0.0, 0.0)]] {
        let kind = EntityKind::Wipeout(cadcraft_doc::Wipeout { boundary });
        for index in [0, 1, usize::MAX] {
            let result = stretch_grip(&kind, index, v(2.0, 2.0));
            assert_eq!(result.is_some(), index < kind.grips().len());
        }
    }
}

#[test]
fn grip_modes() {
    let mut s = Session::new();
    let l = h(&s.execute("line", &json!({"points": [[0, 0], [2, 0]]})).unwrap());
    // Move about grip 0.
    s.grip_edit(l, 0, v(1.0, 1.0), GripMode::Move).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.a.xy(), 1.0, 1.0) && near(x.b.xy(), 3.0, 1.0)));
    // Rotate about grip 0 by the angle to the new point (90°).
    s.grip_edit(l, 0, v(1.0, 5.0), GripMode::Rotate).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.b.xy(), 1.0, 3.0)));
    // Scale about grip 0 by the distance (3).
    s.grip_edit(l, 0, v(4.0, 1.0), GripMode::Scale).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.b.xy(), 1.0, 7.0)));
    // Mirror about the line from grip 0 to (2, 1): a horizontal line through y=1.
    s.grip_edit(l, 0, v(2.0, 1.0), GripMode::Mirror).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.b.xy(), 1.0, -5.0)));
    assert_eq!(s.state().unwrap().undo.len(), 5);
    // JSON forms with explicit base, angle, factor and copy.
    let r = s.execute("grip.rotate", &json!({"handles": [l.hex()], "base": [1, 1], "angle": 180, "copy": true})).unwrap();
    assert_eq!(r["handles"].as_array().unwrap().len(), 1);
    assert_eq!(s.doc().unwrap().model.len(), 2);
    s.execute("grip.scale", &json!({"handles": [l.hex()], "base": [1, 1], "factor": 0.5})).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.b.xy(), 1.0, -2.0)));
    s.execute("grip.move", &json!({"handles": [l.hex()], "base": [1, 1], "to": [2, 2]})).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.a.xy(), 2.0, 2.0)));
    s.execute("grip.mirror", &json!({"handles": [l.hex()], "baseHandle": l.hex(), "index": 0, "to": [3, 2]})).unwrap();
    s.execute("grip.stretch", &json!({"handle": l.hex(), "index": 2, "to": [9, 9]})).unwrap();
    assert!(matches!(kind(&s, l), EntityKind::Line(x) if near(x.b.xy(), 9.0, 9.0)));
    assert!(s.execute("grip.scale", &json!({"handles": [l.hex()], "base": [1, 1], "factor": 0})).is_err());
    assert!(s.execute("grip.mirror", &json!({"handles": [l.hex()], "base": [1, 1], "to": [1, 1]})).is_err());
    assert!(s.execute("grip.move", &json!({"handle": l.hex(), "to": [1, 1]})).is_err(), "stretch needs an index");
}

#[test]
fn grips_on_locked_layers_and_hostile_values() {
    let mut s = Session::new();
    let l = h(&s.execute("line", &json!({"points": [[0, 0], [2, 0]]})).unwrap());
    for (i, p) in [(0usize, v(f64::NAN, 0.0)), (1, v(f64::INFINITY, 1.0)), (usize::MAX, v(1.0, 1.0))] {
        assert!(s.grip_edit(l, i, p, GripMode::Stretch).is_err());
    }
    for mode in [GripMode::Move, GripMode::Rotate, GripMode::Scale, GripMode::Mirror] {
        let _ = s.grip_edit(l, 0, v(0.0, 0.0), mode);
        let _ = s.grip_edit(l, 42, v(1e308, -1e308), mode);
    }
    s.execute("layer.new", &json!({"name": "L"})).ok();
    s.doc_mut().unwrap().ensure_layer("LOCKED");
    s.doc_mut().unwrap().layer_mut("LOCKED").unwrap().locked = true;
    s.doc_mut().unwrap().modify_entity(l, |e| e.common.layer = "LOCKED".into()).unwrap();
    assert!(s.grip_edit(l, 0, v(5.0, 5.0), GripMode::Stretch).is_err());
    // Every kind accepts every grip index without panicking.
    let mut s = Session::new();
    crate::cmd::command_specs();
    let sample = crate::sample::bracket();
    s.open_drawing(sample, "sample", None);
    let hs: Vec<(Handle, usize)> = s.doc().unwrap().model.iter().map(|e| (e.handle, e.kind.grips().len())).collect();
    for (hd, n) in hs {
        for i in 0..n + 1 {
            for to in [v(0.0, 0.0), v(1e9, -1e9), v(3.0, 4.0)] {
                if let Some(k) = s.doc().unwrap().entity(hd).map(|e| e.kind.clone()) {
                    let _ = stretch_grip(&k, i, to);
                }
            }
        }
    }
}

#[test]
fn add_vertex_on_an_arc_segment_keeps_it_curved() {
    use super::{GripAction, grip_action};
    use cadcraft_doc::LwPolyline;
    use cadcraft_geom::PolyVertex;
    // A half circle from (0,0) to (2,0) through (1,-1), split at its middle: two quarter arcs.
    let p = LwPolyline {
        vertices: vec![PolyVertex { p: Vec2::new(0.0, 0.0), bulge: 1.0, ..PolyVertex::default() }, PolyVertex { p: Vec2::new(2.0, 0.0), ..PolyVertex::default() }],
        closed: false,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    };
    let k = EntityKind::LwPolyline(p);
    let Some(EntityKind::LwPolyline(out)) = grip_action(&k, 1, GripAction::AddVertex, Some(Vec2::new(1.0, -1.0)), None) else {
        panic!("Add Vertex applies on the arc's midpoint grip");
    };
    let quarter = (std::f64::consts::PI / 8.0).tan();
    assert_eq!(out.vertices.len(), 3);
    assert!((out.vertices[0].bulge - quarter).abs() < 1e-9 && (out.vertices[1].bulge - quarter).abs() < 1e-9, "{out:?}");
}

#[test]
fn dimensions_multileaders_and_hatches_have_grip_options() {
    use super::{GripAction, grip_action, grip_actions};
    let mut s = Session::new();
    let d = h(&s.execute("dimlinear", &json!({ "p1": [0, 0], "p2": [10, 0], "at": [5, 3] })).unwrap());
    let dim = kind(&s, d);
    assert_eq!(grip_actions(&dim, 3), vec![GripAction::MoveTextOnly, GripAction::ResetText]);
    let Some(EntityKind::Dimension(moved)) = grip_action(&dim, 3, GripAction::MoveTextOnly, Some(v(20.0, 9.0)), None) else { panic!("moves the text") };
    assert!(near(moved.text_mid.xy(), 20.0, 9.0) && moved.user_text_pos);
    let Some(EntityKind::Dimension(back)) = grip_action(&EntityKind::Dimension(moved), 3, GripAction::ResetText, None, None) else { panic!("resets") };
    assert!(!back.user_text_pos);

    let m = h(&s.execute("mleader", &json!({ "points": [[0, 0], [10, 10]], "text": "A" })).unwrap());
    let ml = kind(&s, m);
    let EntityKind::MLeader(m0) = &ml else { panic!() };
    let landing = m0.leaders.iter().map(Vec::len).sum::<usize>();
    let Some(two) = grip_action(&ml, landing, GripAction::AddLeader, Some(v(-5.0, 0.0)), None) else { panic!("adds a leader") };
    let EntityKind::MLeader(m2) = &two else { panic!() };
    assert_eq!(m2.leaders.len(), m0.leaders.len() + 1);
    assert!(grip_actions(&two, 0).contains(&GripAction::RemoveLeader));
    let Some(EntityKind::MLeader(m1)) = grip_action(&two, 0, GripAction::RemoveLeader, None, None) else { panic!("removes one") };
    assert_eq!(m1.leaders.len(), m0.leaders.len());

    s.execute("rectang", &json!({ "p1": [100, 0], "p2": [110, 10] })).unwrap();
    let ha = h(&s.execute("hatch", &json!({ "points": [[105, 5]], "pattern": "ANSI31" })).unwrap());
    let hk = kind(&s, ha);
    let Some(EntityKind::Hatch(turned)) = grip_action(&hk, 0, GripAction::HatchAngle, None, Some(30.0)) else { panic!("turns the pattern") };
    assert!((turned.angle.to_degrees() - 30.0).abs() < 1e-9);
    assert!(grip_action(&hk, 0, GripAction::HatchScale, None, Some(0.0)).is_none(), "a zero scale is refused");
}

/// A linear dimension's arrow grips: the first arrow's grip sits where the dimension line meets
/// the first extension line and moves the line like defpt; both offer Flip Arrow, which turns
/// that arrowhead only, and the drawing changes with it.
#[test]
fn dimension_arrow_grips_flip_their_arrow() {
    use super::{GripAction, grip_action, grip_actions};
    let mut s = Session::new();
    let d = h(&s.execute("dimlinear", &json!({ "p1": [0, 0], "p2": [100, 0], "at": [50, 10] })).unwrap());
    let dim = kind(&s, d);
    let grips = dim.grips();
    assert_eq!(grips.len(), 5, "{grips:?}");
    assert!(near(grips[4], 0.0, 10.0), "the first arrow at the first extension line: {grips:?}");
    assert_eq!(grip_actions(&dim, 4), vec![GripAction::FlipArrow]);
    assert_eq!(grip_actions(&dim, 2), vec![GripAction::FlipArrow]);
    let Some(EntityKind::Dimension(one)) = grip_action(&dim, 4, GripAction::FlipArrow, None, None) else { panic!("flips") };
    assert_eq!(one.marks.flip_arrows, [true, false]);
    let Some(EntityKind::Dimension(both)) = grip_action(&EntityKind::Dimension(one.clone()), 2, GripAction::FlipArrow, None, None) else { panic!("flips") };
    assert_eq!(both.marks.flip_arrows, [true, true]);
    let Some(EntityKind::Dimension(back)) = grip_action(&EntityKind::Dimension(both), 4, GripAction::FlipArrow, None, None) else { panic!("flips back") };
    assert_eq!(back.marks.flip_arrows, [false, true]);
    // A flipped arrow is drawn differently: the dimension's lines reach past the extension line.
    let EntityKind::Dimension(plain) = &dim else { panic!() };
    let st = s.doc().unwrap().dim_style(&plain.style).cloned().unwrap_or_default();
    let reach = |dm: &cadcraft_doc::Dimension| {
        let g = cadcraft_render::dimension_geometry(dm, &st, 1.0);
        g.lines_of(cadcraft_render::LineRole::Dim).flatten().map(|p| p.x).fold(f64::INFINITY, f64::min)
    };
    assert!(reach(&one) < reach(plain) - 1e-6, "the flipped first arrow sits outside with a stub");
    // Moving the first arrow's grip moves the dimension line through the point.
    let moved = super::stretch_grip(&dim, 4, v(0.0, 25.0)).expect("moves");
    let EntityKind::Dimension(m) = &moved else { panic!() };
    assert!((m.defpt.y - 25.0).abs() < 1e-9 && (m.defpt.x - plain.defpt.x).abs() < 1e-9);
}

/// Radius, diameter and angular dimensions have arrow grips too, each flipping its own arrow;
/// a radius's arrow grip turns it round the circle, its size kept.
#[test]
fn radial_and_angular_dimension_arrow_grips() {
    use super::{GripAction, grip_action, grip_actions};
    let mut s = Session::new();
    let c = h(&s.execute("circle", &json!({ "center": [0, 0], "radius": 5 })).unwrap());
    let dia_h = h(&s.execute("dimdiameter", &json!({ "handle": c.hex(), "at": [10, 0] })).unwrap());
    let dia = kind(&s, dia_h);
    assert_eq!(dia.grips().len(), 6, "two arrow grips");
    assert_eq!(grip_actions(&dia, 5), vec![GripAction::FlipArrow]);
    let Some(EntityKind::Dimension(f)) = grip_action(&dia, 4, GripAction::FlipArrow, None, None) else { panic!() };
    assert_eq!(f.marks.flip_arrows, [true, false]);
    let rad_h = h(&s.execute("dimradius", &json!({ "handle": c.hex(), "at": [10, 0] })).unwrap());
    let rad = kind(&s, rad_h);
    assert_eq!(rad.grips().len(), 5);
    let Some(EntityKind::Dimension(f)) = grip_action(&rad, 4, GripAction::FlipArrow, None, None) else { panic!() };
    assert_eq!(f.marks.flip_arrows, [false, true], "a radius's one arrow is its second");
    let turned = super::stretch_grip(&rad, 4, v(0.0, 20.0)).expect("turns");
    let EntityKind::Dimension(t) = &turned else { panic!() };
    assert!(near(t.p15.xy(), 0.0, 5.0), "on the circle, towards the grip: {:?}", t.p15);
    let ang_h = h(&s.execute("dimangular", &json!({ "vertex": [0, 0], "p1": [10, 0], "p2": [0, 10], "at": [5, 5] })).unwrap());
    let ang = kind(&s, ang_h);
    assert_eq!(ang.grips().len(), 6);
    let Some(EntityKind::Dimension(f)) = grip_action(&ang, 5, GripAction::FlipArrow, None, None) else { panic!() };
    assert_eq!(f.marks.flip_arrows, [false, true]);
    // Flipping changes what is drawn.
    let st = cadcraft_doc::DimStyle::default();
    let EntityKind::Dimension(a0) = &ang else { panic!() };
    let lines = |dm: &cadcraft_doc::Dimension| cadcraft_render::dimension_geometry(dm, &st, 1.0).lines_of(cadcraft_render::LineRole::Dim).count();
    assert!(lines(&f) > lines(a0), "the flipped arrow brings a stub");
}
