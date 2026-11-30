//! QLEADER: a leader through up to the Settings' number of points, then text with a width, a
//! feature control frame at its end, a block, or nothing.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle};
use cadcraft_engine::geom::Vec2;
use serde_json::json;

fn kinds(s: &Session) -> Vec<&'static str> {
    s.doc().unwrap().model.iter().map(|e| e.kind.type_name()).collect()
}

#[test]
fn qleader_typed_stops_at_the_most_points_and_wraps_its_text() {
    let mut s = Session::new();
    s.cmdline("qleader").unwrap();
    assert!(s.prompt_text().contains("[Settings] <Settings>"), "{}", s.prompt_text());
    s.cmdline("0,0").unwrap();
    s.cmdline("5,5").unwrap();
    s.cmdline("10,5").unwrap();
    // Three points (the default most): straight on to the text width.
    assert!(s.prompt_text().contains("text width"), "{}", s.prompt_text());
    s.cmdline("4").unwrap();
    s.cmdline("FIRST").unwrap();
    s.cmdline("SECOND").unwrap();
    s.cmdline("").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(kinds(&s), ["Leader", "MText"]);
    let d = s.doc().unwrap();
    let m = d.model.iter().find_map(|e| if let EntityKind::MText(m) = &e.kind { Some(m.clone()) } else { None }).unwrap();
    assert_eq!(m.contents, "FIRST\\PSECOND");
    assert!((m.width - 4.0).abs() < 1e-9);
    assert!(m.insert.x > 10.0, "the text starts past the leader's end");
}

#[test]
fn qleader_settings_change_the_points_and_the_annotation() {
    let mut s = Session::new();
    s.cmdline("qleader").unwrap();
    s.cmdline("").unwrap(); // Settings
    s.cmdline("None").unwrap();
    s.cmdline("2").unwrap();
    // Back at the first point; two points make the leader, with nothing after it.
    s.cmdline("0,0").unwrap();
    s.cmdline("5,5").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(kinds(&s), ["Leader"]);
    assert_eq!((s.settings.qleader_annotation.as_str(), s.settings.qleader_points), ("none", 2), "the settings are kept");
}

#[test]
fn qleader_tolerance_puts_the_frame_at_the_leader_end() {
    let mut s = Session::new();
    let r = s.execute("qleader", &json!({ "points": [[0, 0], [5, 5]], "annotation": "tolerance", "tolerance": { "symbol": "flatness", "tol1": "0.05" } })).unwrap();
    assert_eq!(r["handles"].as_array().unwrap().len(), 2);
    let d = s.doc().unwrap();
    let t = d.model.iter().find_map(|e| if let EntityKind::Tolerance(t) = &e.kind { Some(t.clone()) } else { None }).expect("a frame");
    assert!(t.insert.xy().near(Vec2::new(5.0, 5.0), 1e-9), "the frame's left middle at the leader's end: {:?}", t.insert);
    // Running left, the frame ends at the leader's end instead.
    let r = s.execute("qleader", &json!({ "points": [[0, 0], [-5, 5]], "annotation": "tolerance", "tolerance": { "symbol": "flatness", "tol1": "0.05" } })).unwrap();
    let h = Handle::parse_hex(r["handles"][1].as_str().unwrap()).unwrap();
    let EntityKind::Tolerance(t) = &s.doc().unwrap().entity(h).unwrap().kind else { panic!() };
    assert!(t.insert.x < -5.0, "{:?}", t.insert);
    // An empty frame is refused and leaves no leader behind.
    let n = s.doc().unwrap().model.len();
    assert!(s.execute("qleader", &json!({ "points": [[0, 0], [5, 5]], "annotation": "tolerance", "tolerance": { "symbol": "none" } })).is_err());
    assert_eq!(s.doc().unwrap().model.len(), n);

    // Typed: the frame's prompts follow the leader.
    let mut s = Session::new();
    s.settings.qleader_annotation = "tolerance".into();
    s.cmdline("qleader").unwrap();
    s.cmdline("0,0").unwrap();
    s.cmdline("5,5").unwrap();
    s.cmdline("").unwrap();
    assert!(s.prompt_text().contains("geometric characteristic"), "{}", s.prompt_text());
    s.cmdline("Flatness").unwrap();
    s.cmdline("0.05").unwrap();
    s.cmdline("").unwrap();
    s.cmdline("").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(kinds(&s), ["Leader", "Tolerance"]);
}
