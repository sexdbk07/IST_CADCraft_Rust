//! Custom commands: names of the user's own that run a line of commands, as it would be typed at
//! the command line (`ZE` → `zoom e`, `L0` → `-layer s 0;`). A space or `;` ends an input, so
//! `;` at the end is Enter. The first word must be a command (or an alias of one): a custom
//! command never runs another, so one can't call itself.
//!
//! Like aliases they are user settings, never drawing data: [`custom_profile`] gives them to the
//! host's user profile and [`restore_custom`] brings them back on the next start. Names keep the
//! letters typed (Vietnamese accents included) and are compared without regard to case.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use serde_json::{Map, Value, json};

use super::{CommandSpec, always, bad, bool_or, find_command};
use crate::{Result, Session};

/// Most custom commands held.
pub const MAX_CUSTOM: usize = 200;
/// Longest custom command name.
const MAX_NAME_CHARS: usize = 32;
/// Longest command line a custom command runs.
const MAX_MACRO_CHARS: usize = 512;
/// Longest description.
const MAX_DESCRIPTION_CHARS: usize = 200;

/// The largest section [`custom_profile`] makes: every command at its longest (four bytes per
/// character, and the JSON around it).
pub const MAX_CUSTOM_PROFILE_BYTES: usize = MAX_CUSTOM * ((MAX_NAME_CHARS + MAX_MACRO_CHARS + MAX_DESCRIPTION_CHARS) * 4 * 2 + 64) + 64;

/// One custom command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Custom {
    /// The name as the user wrote it.
    pub name: String,
    /// The command line it runs.
    pub run: String,
    pub description: String,
}

fn store() -> MutexGuard<'static, BTreeMap<String, Custom>> {
    static USER: OnceLock<Mutex<BTreeMap<String, Custom>>> = OnceLock::new();
    USER.get_or_init(|| Mutex::new(BTreeMap::new())).lock().unwrap_or_else(PoisonError::into_inner)
}

fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The custom command `name` (any case), if there is one.
pub fn custom(name: &str) -> Option<Custom> {
    store().get(&key(name)).cloned()
}

/// Every custom command, by name.
pub fn all() -> Vec<Custom> {
    store().values().cloned().collect()
}

/// The command line custom command `name` runs, with `;` made into the input breaks it means.
pub fn expansion(name: &str) -> Option<String> {
    custom(name).map(|c| c.run.replace(';', " "))
}

/// Whether `name` can be a custom command's name: one word of printable characters, not a
/// command's name or an alias (those would never reach it).
pub fn check_name(name: &str) -> std::result::Result<String, String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > MAX_NAME_CHARS || n.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\'' | '{' | '(' | '!' | ';')) {
        return Err(format!("`{n}` can't be a command name: use one word of letters and digits"));
    }
    if find_command(&n.to_ascii_lowercase()).is_some() {
        return Err(format!("{n} is already a command"));
    }
    if find_command(&super::resolve_alias(n)).is_some() {
        return Err(format!("{n} is already an alias of {}", super::resolve_alias(n).to_ascii_uppercase()));
    }
    Ok(n.to_string())
}

/// Whether `run` can be run: a line starting with a command (or an alias of one).
pub fn check_run(run: &str) -> std::result::Result<String, String> {
    let r = run.trim_start();
    if r.trim().is_empty() {
        return Err("the command to run is empty".into());
    }
    if r.chars().count() > MAX_MACRO_CHARS || r.chars().any(|c| c.is_control()) {
        return Err(format!("the command to run is longer than {MAX_MACRO_CHARS} characters or holds control characters"));
    }
    let first = r.split([' ', ';']).next().unwrap_or("");
    let bare = first.trim_start_matches(['_', '.', '\'']);
    if find_command(&super::resolve_alias(bare)).is_none() && find_command(&super::resolve_alias(bare.trim_start_matches('-'))).is_none() {
        return Err(format!("`{first}` is not a command: start with a command or an alias, such as ZOOM or Z"));
    }
    Ok(r.trim_end_matches(['\r', '\n']).to_string())
}

/// The listing every call returns: `{name: {run, description}}`.
fn listing() -> Value {
    let m: Map<String, Value> = store().values().map(|c| (c.name.clone(), json!({ "run": c.run, "description": c.description }))).collect();
    Value::Object(m)
}

/// Add or replace one custom command.
pub fn set(name: &str, run: &str, description: &str) -> std::result::Result<(), String> {
    let name = check_name(name)?;
    let run = check_run(run)?;
    let description: String = description.trim().chars().filter(|c| !c.is_control()).take(MAX_DESCRIPTION_CHARS).collect();
    let mut st = store();
    let k = key(&name);
    if !st.contains_key(&k) && st.len() >= MAX_CUSTOM {
        return Err(format!("more than {MAX_CUSTOM} custom commands"));
    }
    st.insert(k, Custom { name, run, description });
    Ok(())
}

/// Remove custom command `name`; whether there was one.
pub fn remove(name: &str) -> bool {
    store().remove(&key(name)).is_some()
}

/// The custom commands for the host's user profile: `{name: {run, description}}`.
pub fn custom_profile() -> Value {
    listing()
}

/// Restore what [`custom_profile`] saved, replacing the custom commands. The saved set is
/// untrusted: entries that don't check out are skipped, and a malformed section changes nothing.
pub fn restore_custom(saved: &Value) {
    let Some(m) = saved.as_object() else { return };
    store().clear();
    for (name, v) in m.iter().take(MAX_CUSTOM) {
        let run = v.get("run").and_then(Value::as_str).unwrap_or("");
        let description = v.get("description").and_then(Value::as_str).unwrap_or("");
        let _ = set(name, run, description);
    }
}

/// CUSTOMCOMMANDS `{set?: {name: "command line" | {run, description?}}, remove?: [name], clear?}`.
fn run_customcommands(_s: &mut Session, p: &Value) -> Result<Value> {
    if bool_or(p, "clear", false) {
        store().clear();
    }
    match p.get("set") {
        None | Some(Value::Null) => {}
        Some(Value::Object(m)) => {
            for (name, v) in m {
                let (run, description) = match v {
                    Value::String(r) => (r.as_str(), ""),
                    Value::Object(o) => (
                        o.get("run").and_then(Value::as_str).ok_or_else(|| bad("customcommands", format!("{name}: `run` is required")))?,
                        o.get("description").and_then(Value::as_str).unwrap_or(""),
                    ),
                    _ => return Err(bad("customcommands", format!("{name}: give the command line to run"))),
                };
                set(name, run, description).map_err(|e| bad("customcommands", e))?;
            }
        }
        Some(_) => return Err(bad("customcommands", "`set` is an object {name: command line}")),
    }
    match p.get("remove") {
        None | Some(Value::Null) => {}
        Some(Value::Array(a)) => {
            for n in a.iter().filter_map(Value::as_str) {
                remove(n);
            }
        }
        Some(_) => return Err(bad("customcommands", "`remove` is a list of names")),
    }
    Ok(json!({ "commands": listing() }))
}

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("customcommands", "Custom Commands", run_customcommands)
            .params("{set?: {name: \"command line\" | {run, description?}}, remove?: [name], clear?: bool} → {commands: {name: {run, description}}} (in the command line to run, a space or ; ends an input: `zoom;e`)")
            .enabled(always)
            .noundo(),
    ]
}

impl Session {
    /// Run custom command `c`: echo its name and type its command line.
    pub(crate) fn run_custom(&mut self, c: &Custom) -> Result<()> {
        self.echo(format!("Command: {} ({})", c.name.to_uppercase(), c.run));
        let line = c.run.replace(';', " ");
        self.input_script_line(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_commands_check_their_names_and_lines() {
        assert!(check_name("line").is_err(), "a command's name");
        assert!(check_name("l").is_err(), "a built-in alias");
        assert!(check_name("two words").is_err());
        assert_eq!(check_name("Vẽ").as_deref(), Ok("Vẽ"), "Vietnamese letters are kept");
        assert!(check_run("").is_err());
        assert!(check_run("nothing here").is_err(), "the line starts with a command");
        assert!(check_run("z;e").is_ok() && check_run("-layer s 0;").is_ok() && check_run("_.zoom e").is_ok());
    }
}
