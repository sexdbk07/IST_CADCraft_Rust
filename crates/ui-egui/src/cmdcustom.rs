//! Customize Commands (CUI typed, or Tools ▸ Customize): one place to make commands quicker to
//! reach, in the iStCAD manner.
//!
//! - **Shortcuts**: every command with its built-in shortcuts (read-only) and the user's own,
//!   typed straight into the row, several separated by commas. Vietnamese words keep their
//!   accents ("tròn, vẽ tròn"). Save checks them all first: a shortcut that is another command's,
//!   or given to two commands, is refused with the reason, and nothing changes.
//! - **Custom commands**: a name of the user's own that runs a line of commands, as typed at the
//!   command line (`ZE` → `zoom;e`), with a description; each can be tried from the list.
//!
//! Both are user settings kept in the profile (ALIASEDIT and CUSTOMCOMMANDS do the work), never
//! drawing data.

use std::collections::BTreeMap;

use egui::{RichText, vec2};
use serde_json::{Map, Value, json};

use crate::CadApp;
use crate::theme::Tokens;

/// The dialog's id in [`crate::UiState::dialog`].
pub const DIALOG: &str = "customize";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Shortcuts,
    Custom,
}

/// The dialog while open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomizeState {
    pub tab: Tab,
    pub filter: String,
    /// Command id → the user's shortcuts as typed ("tr, tròn").
    pub edits: BTreeMap<String, String>,
    /// The user's shortcuts when the dialog opened or last saved (lower-case alias → command id).
    pub applied: BTreeMap<String, String>,
    /// Show only the commands with shortcuts of the user's own.
    pub only_mine: bool,
    pub error: Option<String>,
    pub note: Option<String>,
    /// The custom command form.
    pub name: String,
    pub run: String,
    pub description: String,
}

/// The user's shortcuts ALIASEDIT holds: lower-case alias → command id.
fn user_aliases(app: &mut CadApp) -> BTreeMap<String, String> {
    let listing = app.session.execute("aliasedit", &json!({})).unwrap_or_default();
    listing
        .get("aliases")
        .and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(a, c)| Some((a.clone(), c.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

/// Each command's own shortcuts, comma separated, from `aliases` (alias → command).
fn by_command(aliases: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (a, c) in aliases {
        out.entry(c.clone()).or_default().push(a.clone());
    }
    out.into_iter().map(|(c, v)| (c, v.join(", "))).collect()
}

/// Open the dialog (on its Shortcuts tab, or the tab it was left on when already open).
pub fn open(app: &mut CadApp) {
    if app.ui.dialog.as_deref() == Some(DIALOG) && app.customize.is_some() {
        return;
    }
    let applied = user_aliases(app);
    app.customize = Some(CustomizeState { edits: by_command(&applied), applied, ..Default::default() });
    app.ui.dialog = Some(DIALOG.into());
}

/// The built-in shortcuts: lower-case alias → command id.
fn built_in() -> BTreeMap<String, &'static str> {
    let mut m = BTreeMap::new();
    for c in cadcraft_engine::command_specs() {
        for a in c.aliases {
            let a = a.to_ascii_lowercase();
            if cadcraft_engine::find_command(&a).is_none() {
                m.entry(a).or_insert(c.id);
            }
        }
    }
    m
}

/// The commands the Shortcuts tab lists: those a person runs (not the dotted sub-commands only
/// reached from a menu or a dialog), and any the user gave a shortcut.
fn listed(edits: &BTreeMap<String, String>) -> Vec<&'static cadcraft_engine::CommandSpec> {
    let mut v: Vec<_> = cadcraft_engine::command_specs().iter().filter(|c| !c.id.contains('.') || !c.menu.is_empty() || edits.contains_key(c.id)).collect();
    v.sort_by_key(|c| c.id);
    v
}

/// The user's shortcuts the rows ask for (lower-case alias → command id), or why not.
pub fn plan(edits: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    let built = built_in();
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (id, text) in edits {
        for raw in text.split(',').map(str::trim).filter(|a| !a.is_empty()) {
            let alias = cadcraft_engine::cmd::file::alias_name(raw).map_err(|e| crate::tf!("{command}: {why}", command = id.to_ascii_uppercase(), why = e))?;
            match built.get(&alias) {
                // Already this command's own: nothing to add.
                Some(c) if *c == id => continue,
                Some(c) => {
                    return Err(crate::tf!(
                        "{alias} is already the shortcut of {other}; choose another for {command}.",
                        alias = raw.to_uppercase(),
                        other = c.to_ascii_uppercase(),
                        command = id.to_ascii_uppercase()
                    ));
                }
                None => {}
            }
            if cadcraft_engine::cmd::custom::custom(raw).is_some() {
                return Err(crate::tf!("{alias} is the name of a custom command.", alias = raw.to_uppercase()));
            }
            if let Some(other) = out.get(&alias).filter(|o| *o != id) {
                return Err(crate::tf!(
                    "{alias} is given to both {first} and {second}.",
                    alias = raw.to_uppercase(),
                    first = other.to_ascii_uppercase(),
                    second = id.to_ascii_uppercase()
                ));
            }
            out.insert(alias, id.clone());
        }
    }
    if out.len() > cadcraft_engine::cmd::file::MAX_ALIASES {
        return Err(crate::tf!("More than {n} aliases.", n = cadcraft_engine::cmd::file::MAX_ALIASES));
    }
    Ok(out)
}

/// Save the Shortcuts tab: everything checked first, then only the differences sent to ALIASEDIT.
/// True when they were saved.
pub fn save(app: &mut CadApp) -> bool {
    let Some(st) = app.customize.as_ref() else { return true };
    let wanted = match plan(&st.edits) {
        Ok(w) => w,
        Err(e) => {
            if let Some(st) = app.customize.as_mut() {
                st.error = Some(e);
                st.note = None;
            }
            return false;
        }
    };
    let set: Map<String, Value> = wanted.iter().filter(|(a, c)| st.applied.get(*a) != Some(*c)).map(|(a, c)| (a.clone(), json!(c))).collect();
    let remove: Vec<String> = st.applied.keys().filter(|a| !wanted.contains_key(*a)).cloned().collect();
    let r = if set.is_empty() && remove.is_empty() { Ok(Value::Null) } else { app.run("aliasedit", json!({ "set": set, "remove": remove })) };
    let applied = user_aliases(app);
    let Some(st) = app.customize.as_mut() else { return true };
    match r {
        Ok(_) => {
            st.edits = by_command(&applied);
            st.applied = applied;
            st.error = None;
            st.note = Some(crate::tl!("Shortcuts saved. They work at once and are kept in your profile.").to_string());
            true
        }
        Err(e) => {
            st.applied = applied;
            st.error = Some(e);
            false
        }
    }
}

/// Add (or replace) the custom command in the form; the form empties when it was taken.
pub fn add_custom(app: &mut CadApp) {
    let Some(st) = app.customize.as_ref() else { return };
    let (name, run, description) = (st.name.trim().to_string(), st.run.trim().to_string(), st.description.trim().to_string());
    if name.is_empty() || run.is_empty() {
        if let Some(st) = app.customize.as_mut() {
            st.error = Some(crate::tl!("Give the custom command a name and the commands it runs.").to_string());
        }
        return;
    }
    let mut set = Map::new();
    set.insert(name.clone(), json!({ "run": run, "description": description }));
    let r = app.run("customcommands", json!({ "set": set }));
    let Some(st) = app.customize.as_mut() else { return };
    match r {
        Ok(_) => {
            st.note = Some(crate::tf!("{name} added: type it at the command line.", name = name.to_uppercase()));
            st.error = None;
            st.name.clear();
            st.run.clear();
            st.description.clear();
        }
        Err(e) => {
            st.error = Some(e);
            st.note = None;
        }
    }
}

fn remove_custom(app: &mut CadApp, name: &str) {
    let r = app.run("customcommands", json!({ "remove": [name] }));
    if let Some(st) = app.customize.as_mut() {
        match r {
            Ok(_) => st.note = Some(crate::tf!("{name} removed.", name = name.to_uppercase())),
            Err(e) => st.error = Some(e),
        }
    }
}

/// Whether row `c` shows for `filter` (name, description or shortcuts, accents and case ignored).
fn shows(c: &cadcraft_engine::CommandSpec, mine: &str, filter: &str) -> bool {
    let f = cadcraft_engine::cmd::vietnamese::strip(&filter.trim().to_lowercase());
    if f.is_empty() {
        return true;
    }
    let hay = format!("{} {} {} {}", c.id, crate::i18n::t(c.label), c.aliases.join(" "), mine);
    cadcraft_engine::cmd::vietnamese::strip(&hay.to_lowercase()).contains(&f)
}

enum Act {
    None,
    Save,
    Restore,
    AddCustom,
    Remove(String),
    Try(String),
    Edit(cadcraft_engine::cmd::custom::Custom),
    Keys,
    Close,
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    if app.customize.is_none() {
        self::open(app);
    }
    let t = Tokens::get();
    let customs = cadcraft_engine::cmd::custom::all();
    let Some(st) = app.customize.as_mut() else { return };
    let mut act = Act::None;
    egui::Window::new(crate::tl!("Customize Commands"))
        .id(egui::Id::unique("customize_commands"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_size(vec2(760.0, 560.0))
        .min_size(vec2(560.0, 380.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.tab, Tab::Shortcuts, crate::tl!("Shortcuts"));
                ui.selectable_value(&mut st.tab, Tab::Custom, crate::tl!("Custom commands"));
            });
            ui.separator();
            match st.tab {
                Tab::Shortcuts => shortcuts_tab(ui, st, t),
                Tab::Custom => act = custom_tab(ui, st, &customs, t),
            }
            ui.separator();
            if let Some(e) = &st.error {
                ui.colored_label(t.warn, e);
            } else if let Some(n) = &st.note {
                ui.label(n);
            }
            ui.horizontal(|ui| {
                if ui.button(crate::tl!("Keyboard Shortcuts...")).on_hover_text(crate::tl!("Keys such as Ctrl+Shift+S for commands")).clicked() {
                    act = Act::Keys;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::tl!("Close")).clicked() {
                        act = Act::Close;
                    }
                    if st.tab == Tab::Shortcuts {
                        if ui.button(crate::tl!("Save shortcuts")).clicked() {
                            act = Act::Save;
                        }
                        if ui.button(crate::tl!("Restore defaults")).on_hover_text(crate::tl!("Clear your own shortcuts (Save to keep the change)")).clicked() {
                            act = Act::Restore;
                        }
                    }
                });
            });
        });
    match act {
        Act::None => {}
        Act::Save => {
            save(app);
        }
        Act::Restore => {
            if let Some(st) = app.customize.as_mut() {
                st.edits.clear();
                st.error = None;
                st.note = Some(crate::tl!("Your shortcuts are cleared here; Save shortcuts to keep the change, Close to keep them.").to_string());
            }
        }
        Act::AddCustom => add_custom(app),
        Act::Remove(n) => remove_custom(app, &n),
        Act::Try(n) => {
            app.cmdline(&n);
        }
        Act::Edit(c) => {
            if let Some(st) = app.customize.as_mut() {
                st.name = c.name;
                st.run = c.run;
                st.description = c.description;
            }
        }
        Act::Keys => app.ui.dialog = Some(crate::keys::DIALOG.into()),
        Act::Close => *open = false,
    }
    if !*open {
        app.customize = None;
    }
}

fn shortcuts_tab(ui: &mut egui::Ui, st: &mut CustomizeState, t: Tokens) {
    ui.label(crate::tl!(
        "Type your own shortcuts next to a command, several separated by commas. Vietnamese words keep their accents (tròn, vẽ tròn). Built-in shortcuts always work too."
    ));
    ui.horizontal(|ui| {
        let l = ui.label(crate::tl!("Search"));
        ui.add(egui::TextEdit::singleline(&mut st.filter).hint_text(crate::tl!("Command, description or shortcut")).desired_width(260.0)).labelled_by(l.id);
        ui.checkbox(&mut st.only_mine, crate::tl!("Only mine"));
    });
    let rows: Vec<&'static cadcraft_engine::CommandSpec> = listed(&st.edits)
        .into_iter()
        .filter(|c| {
            let mine = st.edits.get(c.id).map(String::as_str).unwrap_or("");
            (!st.only_mine || !mine.trim().is_empty()) && shows(c, mine, &st.filter)
        })
        .collect();
    let widths = [130.0, 220.0, 120.0];
    ui.horizontal(|ui| {
        for (w, h) in widths.iter().zip([crate::tl!("Command"), crate::tl!("Description"), crate::tl!("Built-in")]) {
            ui.add_sized(vec2(*w, 18.0), egui::Label::new(RichText::new(h).strong()));
        }
        ui.label(RichText::new(crate::tl!("Your shortcuts (editable)")).strong());
    });
    let row_h = 24.0;
    let height = (ui.available_height() - 64.0).max(120.0);
    egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show_rows(ui, row_h, rows.len(), |ui, range| {
        for c in rows[range].iter() {
            ui.horizontal(|ui| {
                ui.set_height(row_h - 2.0);
                ui.add_sized(vec2(widths[0], 20.0), egui::Label::new(RichText::new(c.id.to_ascii_uppercase()).monospace()).truncate());
                ui.add_sized(vec2(widths[1], 20.0), egui::Label::new(crate::i18n::t(c.label)).truncate());
                let built = c.aliases.iter().filter(|a| cadcraft_engine::find_command(&a.to_ascii_lowercase()).is_none()).map(|a| a.to_ascii_uppercase()).collect::<Vec<_>>().join(", ");
                ui.add_sized(vec2(widths[2], 20.0), egui::Label::new(RichText::new(built).color(t.text_dim)).truncate());
                let mut text = st.edits.get(c.id).cloned().unwrap_or_default();
                let field = egui::TextEdit::singleline(&mut text).desired_width(ui.available_width().max(80.0)).hint_text("—");
                let resp = ui.add(field).on_hover_text(crate::tf!("Your shortcuts for {command}", command = c.id.to_ascii_uppercase()));
                if resp.changed() {
                    if text.trim().is_empty() {
                        st.edits.remove(c.id);
                    } else {
                        st.edits.insert(c.id.to_string(), text);
                    }
                    st.note = None;
                }
            });
        }
    });
    if rows.is_empty() {
        ui.label(crate::tl!("No command matches."));
    }
}

fn custom_tab(ui: &mut egui::Ui, st: &mut CustomizeState, customs: &[cadcraft_engine::cmd::custom::Custom], t: Tokens) -> Act {
    let mut act = Act::None;
    ui.label(crate::tl!(
        "A custom command runs commands as you would type them: a space or ; ends an input, so ; at the end is Enter. Examples: ZE = zoom;e   L0 = -layer;s;0;;   R5 = rotate"
    ));
    ui.add_space(4.0);
    egui::Grid::new("custom_form").num_columns(2).spacing(vec2(8.0, 4.0)).show(ui, |ui| {
        let l = ui.label(crate::tl!("Name"));
        ui.add(egui::TextEdit::singleline(&mut st.name).hint_text("ZE").desired_width(160.0)).labelled_by(l.id);
        ui.end_row();
        let l = ui.label(crate::tl!("Runs"));
        ui.add(egui::TextEdit::singleline(&mut st.run).hint_text("zoom;e").desired_width(380.0)).labelled_by(l.id);
        ui.end_row();
        let l = ui.label(crate::tl!("Description"));
        ui.add(egui::TextEdit::singleline(&mut st.description).hint_text(crate::tl!("Zoom to everything")).desired_width(380.0)).labelled_by(l.id);
        ui.end_row();
    });
    // Live checks while typing, so a mistake shows before Add.
    let check = (!st.name.trim().is_empty())
        .then(|| cadcraft_engine::cmd::custom::check_name(&st.name).err())
        .flatten()
        .filter(|_| cadcraft_engine::cmd::custom::custom(&st.name).is_none())
        .or_else(|| (!st.run.trim().is_empty()).then(|| cadcraft_engine::cmd::custom::check_run(&st.run).err()).flatten());
    ui.horizontal(|ui| {
        let replacing = cadcraft_engine::cmd::custom::custom(&st.name).is_some();
        let label = if replacing { crate::tl!("Update") } else { crate::tl!("Add") };
        if ui.add_enabled(check.is_none(), egui::Button::new(label)).clicked() {
            act = Act::AddCustom;
        }
        if let Some(why) = &check {
            ui.colored_label(t.warn, why);
        }
    });
    ui.separator();
    if customs.is_empty() {
        ui.label(crate::tl!("No custom commands yet."));
        return act;
    }
    egui::ScrollArea::vertical().max_height((ui.available_height() - 64.0).max(100.0)).auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("custom_list").num_columns(5).striped(true).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
            ui.label(RichText::new(crate::tl!("Name")).strong());
            ui.label(RichText::new(crate::tl!("Runs")).strong());
            ui.label(RichText::new(crate::tl!("Description")).strong());
            ui.label("");
            ui.label("");
            ui.end_row();
            for c in customs {
                ui.label(RichText::new(c.name.to_uppercase()).monospace());
                ui.label(RichText::new(&c.run).monospace());
                ui.label(&c.description);
                ui.horizontal(|ui| {
                    if ui.small_button(crate::tl!("Try")).on_hover_text(crate::tl!("Run it now")).clicked() {
                        act = Act::Try(c.name.clone());
                    }
                    if ui.small_button(crate::tl!("Edit")).clicked() {
                        act = Act::Edit(c.clone());
                    }
                });
                if ui.small_button(crate::tl!("Remove")).clicked() {
                    act = Act::Remove(c.name.clone());
                }
                ui.end_row();
            }
        });
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edits(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
        rows.iter().map(|(c, t)| (c.to_string(), t.to_string())).collect()
    }

    #[test]
    fn customize_plan_takes_vietnamese_shortcuts_and_refuses_clashes() {
        let p = plan(&edits(&[("circle", "vt, Tròn"), ("line", "  ")])).unwrap();
        assert_eq!(p.get("vt").map(String::as_str), Some("circle"));
        assert!(p.values().filter(|c| *c == "circle").count() == 2, "the Vietnamese word is kept: {p:?}");
        // C is CIRCLE's own built-in shortcut: kept out, not refused.
        assert!(plan(&edits(&[("circle", "c")])).unwrap().is_empty());
        // L is LINE's: refused for another command, naming both.
        let e = plan(&edits(&[("circle", "l")])).unwrap_err();
        assert!(e.contains("LINE") && e.contains("CIRCLE"), "{e}");
        // One shortcut for two commands, and a command's own name, are refused.
        assert!(plan(&edits(&[("circle", "qq"), ("arc", "qq")])).is_err());
        assert!(plan(&edits(&[("circle", "line")])).is_err());
    }

    #[test]
    fn customize_saves_shortcuts_and_custom_commands() {
        let _alone = crate::aliasdlg::lock_alias_store();
        let mut app = CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        open(&mut app);
        assert_eq!(app.ui.dialog.as_deref(), Some(DIALOG));
        let st = app.customize.as_mut().unwrap();
        st.edits.insert("circle".into(), "vtr".into());
        assert!(save(&mut app));
        assert_eq!(cadcraft_engine::cmd::resolve_alias("vtr"), "circle", "the shortcut works at once");
        // A clash keeps everything as it was.
        app.customize.as_mut().unwrap().edits.insert("arc".into(), "vtr".into());
        assert!(!save(&mut app));
        assert!(app.customize.as_ref().unwrap().error.is_some());
        app.customize.as_mut().unwrap().edits.remove("arc");
        app.customize.as_mut().unwrap().edits.remove("circle");
        assert!(save(&mut app));
        assert_ne!(cadcraft_engine::cmd::resolve_alias("vtr"), "circle", "removed again");

        // A custom command from the form, run from the command line.
        let st = app.customize.as_mut().unwrap();
        st.name = "Vẽtròn5".into();
        st.run = "circle 0,0 5".into();
        add_custom(&mut app);
        assert!(app.customize.as_ref().unwrap().error.is_none(), "{:?}", app.customize.as_ref().unwrap().error);
        app.cmdline("VẼTRÒN5");
        let circles = app.session.doc().unwrap().model.iter().filter(|e| matches!(e.kind, cadcraft_engine::doc::EntityKind::Circle(_))).count();
        assert_eq!(circles, 1, "{:?}", app.session.log);
        remove_custom(&mut app, "vẽtròn5");
        assert!(cadcraft_engine::cmd::custom::custom("Vẽtròn5").is_none());
    }
}
