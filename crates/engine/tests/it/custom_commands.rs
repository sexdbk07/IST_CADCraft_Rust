//! Commands made friendlier: custom commands (a name of the user's own that types a line of
//! commands), and English names a Vietnamese input method changed still run.

use cadcraft_engine::Session;
use cadcraft_engine::doc::EntityKind;
use serde_json::json;

fn count(s: &Session, f: fn(&EntityKind) -> bool) -> usize {
    s.doc().unwrap().model.iter().filter(|e| f(&e.kind)).count()
}

#[test]
fn custom_commands_type_their_line() {
    let mut s = Session::new();
    s.execute("customcommands", &json!({ "set": { "C5": { "run": "circle 0,0 5", "description": "A circle of 5" }, "Hai": "line 0,0 10,0;" } })).unwrap();
    s.cmdline("c5").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Circle(c) if (c.radius - 5.0).abs() < 1e-9)), 1);
    // `;` is Enter: LINE ends by itself.
    s.cmdline("HAI").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Line(_))), 1);
    // Names that are commands or aliases, and lines that don't start with a command, are refused.
    assert!(s.execute("customcommands", &json!({ "set": { "line": "circle" } })).is_err());
    assert!(s.execute("customcommands", &json!({ "set": { "cc": "hello world" } })).is_err());
    let r = s.execute("customcommands", &json!({ "remove": ["c5", "hai"] })).unwrap();
    assert!(r["commands"].as_object().unwrap().is_empty());
    assert!(s.cmdline("c5").is_err(), "gone");
}

#[test]
fn vietnamese_input_method_slips_still_start_english_commands() {
    let mut s = Session::new();
    // CIRCLE typed with Telex on comes out as "cỉcle": it still draws the circle.
    s.cmdline("cỉcle 0,0 2").unwrap();
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Circle(_))), 1, "{:?}", s.log);
    // Accents alone dropped: "lĩne" is LINE.
    s.cmdline("lĩne").unwrap();
    assert!(s.prompt_text().to_lowercase().contains("first point"), "{}", s.prompt_text());
    s.cancel();
    // Commands stay English: Vietnamese words are not commands.
    assert!(s.cmdline("tròn").is_err());
    assert!(s.cmdline("tron").is_err());
}
