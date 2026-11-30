//! Commands made friendlier: custom commands (a name of the user's own that types a line of
//! commands) and Vietnamese at the command line (command words, accents typed by an input method).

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
fn vietnamese_command_words_and_accents_start_commands() {
    let mut s = Session::new();
    // A Vietnamese command word, with or without its accents.
    s.cmdline("tròn 0,0 2").unwrap();
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Circle(_))), 1, "{:?}", s.log);
    s.cmdline("tron 10,0 2").unwrap();
    assert_eq!(count(&s, |k| matches!(k, EntityKind::Circle(_))), 2);
    // A command name typed with the Vietnamese input method still on.
    s.cmdline("lĩne").unwrap();
    assert!(s.prompt_text().to_lowercase().contains("first point"), "{}", s.prompt_text());
    s.cancel();
    // A word that means nothing stays unknown.
    assert!(s.cmdline("khongcolenhnay").is_err());
}
