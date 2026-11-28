//! The Object Grouping dialog (CLASSICGROUP): the drawing's groups in a list, and the GROUP and
//! GROUPEDIT changes as buttons: New, Add, Remove, Rename, Re-order, Description, Explode,
//! Selectable, Find Name and Highlight. Every change runs through the `group`, `groupedit` and
//! `ungroup` commands, so it is undoable and can be done from the automation interface too.
//! Buttons ending in "<" hide the dialog to pick objects (WBLOCKPICK's Objects) and come back.

use egui::{RichText, vec2};
use serde_json::{Value, json};

use crate::CadApp;

/// What a pick from the dialog is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pending {
    /// New <: make a group of the picked objects.
    New,
    /// Add <: add them to the chosen group.
    Add,
    /// Remove <: take them out of it.
    Remove,
    /// Find Name <: list the groups an object belongs to.
    Find,
}

/// The dialog's fields.
#[derive(Default)]
pub struct State {
    /// The group chosen in the list (its name).
    pub chosen: Option<String>,
    /// Group Identification: the name and description fields.
    pub name: String,
    pub description: String,
    /// Include Unnamed: list the unnamed groups (*A1…) too.
    pub unnamed: bool,
    /// Create Group: the new group is selectable / unnamed.
    pub selectable: bool,
    pub new_unnamed: bool,
    /// Re-order: the fields (positions from 0) and whether they show.
    pub reorder: Option<(String, String, String)>,
    /// A pick in progress and the drawing it started on.
    pub pending: Option<Pending>,
    pick_uid: Option<u64>,
    /// The last result or error, shown under the buttons.
    pub message: Option<(String, bool)>,
}

/// Open the dialog (CLASSICGROUP).
pub fn open(app: &mut CadApp) {
    let st = &mut app.groupdlg;
    st.pending = None;
    st.message = None;
    st.reorder = None;
    st.selectable = true;
    app.ui.dialog = Some("classicgroup".into());
}

/// The groups listed: (name, selectable, description, members).
fn groups(app: &CadApp, unnamed: bool) -> Vec<(String, bool, String, usize)> {
    let Ok(d) = app.session.doc() else { return Vec::new() };
    d.groups
        .iter()
        .filter(|g| unnamed || !g.name.starts_with('*'))
        .map(|g| (g.name.clone(), g.selectable, g.description.clone(), g.members.iter().filter(|m| d.entity(**m).is_some()).count()))
        .collect()
}

/// Run a group command; its error (or `ok`) becomes the dialog's message. True when it ran.
fn act(app: &mut CadApp, id: &str, p: Value, ok: impl FnOnce(&Value) -> String) -> bool {
    match app.run(id, p) {
        Ok(r) => {
            app.groupdlg.message = Some((ok(&r), false));
            true
        }
        Err(e) => {
            app.groupdlg.message = Some((e.to_string(), true));
            false
        }
    }
}

/// Hide the dialog and pick objects for `what`.
fn start_pick(app: &mut CadApp, what: Pending) {
    app.groupdlg.pending = Some(what);
    app.groupdlg.pick_uid = app.session.state().ok().map(|s| s.uid);
    app.session.wblock_picks = None;
    app.ui.dialog = None;
    app.start("wblockpick");
    if app.session.running.is_none() {
        app.groupdlg.pending = None;
        app.ui.dialog = Some("classicgroup".into());
        return;
    }
    if let Err(e) = app.session.input(cadcraft_engine::Input::Keyword("Objects".into())) {
        app.session.echo(e.to_string());
    }
}

/// Each frame: when a pick from the dialog has ended, act on what was picked and reopen it.
pub fn resume(app: &mut CadApp) {
    let Some(what) = app.groupdlg.pending else { return };
    if app.session.running.is_some() {
        return;
    }
    app.groupdlg.pending = None;
    let picks = app.session.wblock_picks.take();
    if app.session.state().ok().map(|s| s.uid) != app.groupdlg.pick_uid.take() {
        return;
    }
    // Escape: back to the dialog unchanged.
    let handles: Vec<String> = picks.map(|p| p.handles.iter().map(|h| h.hex()).collect()).unwrap_or_default();
    app.ui.dialog = Some("classicgroup".into());
    if handles.is_empty() {
        return;
    }
    let st = &app.groupdlg;
    let chosen = st.chosen.clone();
    match what {
        Pending::New => {
            let name = st.name.trim().to_string();
            let mut p = json!({ "handles": handles, "description": st.description, "selectable": st.selectable });
            if !st.new_unnamed {
                if name.is_empty() {
                    app.groupdlg.message = Some((crate::tl!("Type a name for the group, or tick Unnamed.").to_string(), true));
                    return;
                }
                p["name"] = json!(name);
            }
            let ran = act(app, "group", p, |r| format!("{} {} ({} {})", crate::tl!("Made group"), r["name"].as_str().unwrap_or(""), r["members"], crate::tl!("objects")));
            if ran && let Some(n) = app.session.doc().ok().and_then(|d| d.groups.last()).map(|g| g.name.clone()) {
                app.groupdlg.unnamed |= n.starts_with('*');
                app.groupdlg.chosen = Some(n);
            }
        }
        Pending::Add | Pending::Remove => {
            let Some(name) = chosen else { return };
            let key = if what == Pending::Add { "add" } else { "remove" };
            act(app, "groupedit", json!({ "name": name, key: handles }), |r| {
                if r["deleted"] == json!(true) { crate::tl!("The group had no objects left and was removed.").to_string() } else { format!("{} {}", r["members"], crate::tl!("objects in the group")) }
            });
            if app.session.doc().is_ok_and(|d| !d.groups.iter().any(|g| Some(&g.name) == app.groupdlg.chosen.as_ref())) {
                app.groupdlg.chosen = None;
            }
        }
        Pending::Find => {
            let Ok(d) = app.session.doc() else { return };
            let names: Vec<String> = handles
                .first()
                .and_then(|h| cadcraft_engine::doc::Handle::parse_hex(h))
                .map(|h| d.groups.iter().filter(|g| g.members.contains(&h)).map(|g| g.name.clone()).collect())
                .unwrap_or_default();
            app.groupdlg.message = Some(if names.is_empty() {
                (crate::tl!("The object is not a member of any group.").to_string(), false)
            } else {
                (format!("{} {}", crate::tl!("Groups:"), names.join(", ")), false)
            });
            if let Some(n) = names.first() {
                app.groupdlg.unnamed |= n.starts_with('*');
                app.groupdlg.chosen = Some(n.clone());
            }
        }
    }
}

/// The dialog.
pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let t = crate::theme::Tokens::get();
    let listed = groups(app, app.groupdlg.unnamed);
    // A chosen group that went away (undo, ungroup) is no longer chosen.
    if app.groupdlg.chosen.as_ref().is_some_and(|c| !listed.iter().any(|g| &g.0 == c)) {
        app.groupdlg.chosen = None;
    }
    let mut pick: Option<Pending> = None;
    let mut close = false;
    egui::Window::new(crate::tl!("Object Grouping")).id(egui::Id::unique("classicgroup")).open(open).resizable(false).collapsible(false).show(ctx, |ui| {
        ui.set_width(460.0);
        // The groups.
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("groupdlg_head").num_columns(3).min_col_width(60.0).show(ui, |ui| {
                ui.add_sized(vec2(200.0, 16.0), egui::Label::new(RichText::new(crate::tl!("Group Name")).strong()));
                ui.add_sized(vec2(80.0, 16.0), egui::Label::new(RichText::new(crate::tl!("Selectable")).strong()));
                ui.add_sized(vec2(60.0, 16.0), egui::Label::new(RichText::new(crate::tl!("Objects")).strong()));
                ui.end_row();
            });
            egui::ScrollArea::vertical().max_height(150.0).min_scrolled_height(150.0).show(ui, |ui| {
                if listed.is_empty() {
                    ui.label(RichText::new(crate::tl!("The drawing has no groups.")).color(t.text_dim));
                }
                for (name, selectable, description, n) in &listed {
                    let on = app.groupdlg.chosen.as_ref() == Some(name);
                    let yes_no = if *selectable { crate::tl!("Yes") } else { crate::tl!("No") };
                    let row = ui.add_sized(vec2(ui.available_width(), 18.0), egui::Button::selectable(on, format!("{name:<28}  {yes_no:<10}  {n}")));
                    if row.clicked() {
                        app.groupdlg.chosen = Some(name.clone());
                        app.groupdlg.name = if name.starts_with('*') { String::new() } else { name.clone() };
                        app.groupdlg.description = description.clone();
                        app.groupdlg.reorder = None;
                    }
                }
            });
        });
        ui.add_space(4.0);
        // Group Identification.
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(crate::tl!("Group Identification"));
            egui::Grid::new("groupdlg_id").num_columns(2).spacing(vec2(8.0, 4.0)).show(ui, |ui| {
                ui.label(crate::tl!("Group Name:"));
                ui.add(egui::TextEdit::singleline(&mut app.groupdlg.name).desired_width(300.0));
                ui.end_row();
                ui.label(crate::tl!("Description:"));
                ui.add(egui::TextEdit::singleline(&mut app.groupdlg.description).desired_width(300.0));
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.button(crate::tl!("Find Name <")).on_hover_text(crate::tl!("Pick an object to see the groups it belongs to")).clicked() {
                    pick = Some(Pending::Find);
                }
                let chosen = app.groupdlg.chosen.clone();
                if ui.add_enabled(chosen.is_some(), egui::Button::new(crate::tl!("Highlight"))).on_hover_text(crate::tl!("Select the group's objects")).clicked()
                    && let Some(n) = chosen
                    && let Ok(d) = app.session.doc()
                    && let Some(g) = d.groups.iter().find(|g| g.name == n)
                {
                    let members = g.members.clone();
                    app.session.set_selection(members);
                }
                ui.checkbox(&mut app.groupdlg.unnamed, crate::tl!("Include Unnamed"));
            });
        });
        ui.add_space(4.0);
        // Create Group.
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(crate::tl!("Create Group"));
            ui.horizontal(|ui| {
                if ui.button(crate::tl!("New <")).on_hover_text(crate::tl!("Pick the objects for a new group with the name and description above")).clicked() {
                    pick = Some(Pending::New);
                }
                ui.checkbox(&mut app.groupdlg.selectable, crate::tl!("Selectable"));
                ui.checkbox(&mut app.groupdlg.new_unnamed, crate::tl!("Unnamed"));
            });
        });
        ui.add_space(4.0);
        // Change Group.
        let chosen = app.groupdlg.chosen.clone();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(crate::tl!("Change Group"));
            ui.add_enabled_ui(chosen.is_some(), |ui| {
                let name = chosen.clone().unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::tl!("Remove <")).clicked() {
                        pick = Some(Pending::Remove);
                    }
                    if ui.button(crate::tl!("Add <")).clicked() {
                        pick = Some(Pending::Add);
                    }
                    if ui.button(crate::tl!("Rename")).on_hover_text(crate::tl!("Give the group the name typed above")).clicked() {
                        let to = app.groupdlg.name.trim().to_string();
                        if act(app, "groupedit", json!({ "name": name, "rename": to }), |r| format!("{} {}", crate::tl!("Renamed to"), r["name"].as_str().unwrap_or(""))) {
                            app.groupdlg.chosen = Some(to);
                        }
                    }
                    if ui.button(crate::tl!("Re-order…")).clicked() {
                        app.groupdlg.reorder = match app.groupdlg.reorder {
                            Some(_) => None,
                            None => Some(("0".into(), "0".into(), "1".into())),
                        };
                    }
                    if ui.button(crate::tl!("Description")).on_hover_text(crate::tl!("Give the group the description typed above")).clicked() {
                        let d = app.groupdlg.description.clone();
                        act(app, "groupedit", json!({ "name": name, "description": d }), |_| crate::tl!("Description changed.").to_string());
                    }
                    if ui.button(crate::tl!("Explode")).on_hover_text(crate::tl!("Remove the group; its objects stay")).clicked()
                        && act(app, "ungroup", json!({ "name": name }), |_| crate::tl!("Group removed; its objects stay.").to_string())
                    {
                        app.groupdlg.chosen = None;
                    }
                    let selectable = listed.iter().find(|g| g.0 == name).is_some_and(|g| g.1);
                    if ui.button(crate::tl!("Selectable")).on_hover_text(crate::tl!("Switch whether picking one object selects the whole group")).clicked() {
                        act(app, "groupedit", json!({ "name": name, "selectable": !selectable }), |_| {
                            (if selectable { crate::tl!("The group is no longer selectable.") } else { crate::tl!("The group is selectable.") }).to_string()
                        });
                    }
                });
                // Re-order: the objects at a position move to another (positions from 0).
                let mut apply = None;
                if let Some((from, to, count)) = app.groupdlg.reorder.as_mut() {
                    let n = listed.iter().find(|g| g.0 == name).map_or(0, |g| g.3);
                    ui.horizontal(|ui| {
                        ui.label(format!("{} (0–{}):", crate::tl!("Remove from position"), n.saturating_sub(1)));
                        ui.add(egui::TextEdit::singleline(from).desired_width(40.0));
                        ui.label(crate::tl!("Replace at position:"));
                        ui.add(egui::TextEdit::singleline(to).desired_width(40.0));
                        ui.label(crate::tl!("Number of objects:"));
                        ui.add(egui::TextEdit::singleline(count).desired_width(40.0));
                        if ui.button(crate::tl!("Re-order")).clicked() {
                            apply = Some((from.trim().parse::<u64>(), to.trim().parse::<u64>(), count.trim().parse::<u64>()));
                        }
                    });
                }
                match apply {
                    Some((Ok(from), Ok(to), Ok(count))) => {
                        act(app, "groupedit", json!({ "name": name, "reorder": { "from": from, "to": to, "count": count } }), |_| crate::tl!("Re-ordered.").to_string());
                    }
                    Some(_) => app.groupdlg.message = Some((crate::tl!("Positions are whole numbers from 0.").to_string(), true)),
                    None => {}
                }
            });
        });
        if let Some((m, error)) = &app.groupdlg.message {
            ui.add_space(4.0);
            ui.label(RichText::new(m).color(if *error { t.warn } else { t.text }));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(crate::tl!("Close")).clicked() {
                    close = true;
                }
            });
        });
    });
    if let Some(what) = pick {
        app.groupdlg.message = None;
        start_pick(app, what);
    } else if close {
        *open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use cadcraft_engine::{Input, Session};

    /// The app on a drawing with three lines; their handles.
    fn app_with_lines() -> (CadApp, Vec<cadcraft_engine::doc::Handle>) {
        let mut s = Session::new();
        for y in [0, 5, 10] {
            s.execute("line", &json!({ "points": [[0, y], [10, y]] })).unwrap();
        }
        let hs = s.doc().unwrap().model.iter().map(|e| e.handle).collect();
        s.set_selection(Vec::new());
        (CadApp::new(s, crate::Services::default()), hs)
    }

    /// New < hides the dialog to pick, makes the group of the picked objects with the typed
    /// name and reopens with it chosen; Escape while picking makes nothing.
    #[test]
    fn new_picks_objects_and_makes_the_group() {
        let (mut app, hs) = app_with_lines();
        open(&mut app);
        app.groupdlg.name = "Rails".into();
        start_pick(&mut app, Pending::New);
        assert_eq!(app.ui.dialog, None, "hidden while picking");
        app.session.cancel();
        resume(&mut app);
        assert_eq!(app.ui.dialog.as_deref(), Some("classicgroup"));
        assert!(app.session.doc().unwrap().groups.is_empty(), "Escape makes nothing");
        start_pick(&mut app, Pending::New);
        app.session.input(Input::Pick(hs[..2].to_vec())).unwrap();
        app.session.input(Input::Enter).unwrap();
        resume(&mut app);
        let g = &app.session.doc().unwrap().groups;
        assert_eq!(g.len(), 1, "{:?}", app.groupdlg.message);
        assert_eq!((g[0].name.as_str(), g[0].members.as_slice()), ("Rails", &hs[..2]));
        assert_eq!(app.groupdlg.chosen.as_deref(), Some("Rails"));
        // Add < puts the third line in; Find Name < names the group of a picked object.
        start_pick(&mut app, Pending::Add);
        app.session.input(Input::Pick(vec![hs[2]])).unwrap();
        app.session.input(Input::Enter).unwrap();
        resume(&mut app);
        assert_eq!(app.session.doc().unwrap().groups[0].members.len(), 3);
        start_pick(&mut app, Pending::Find);
        app.session.input(Input::Pick(vec![hs[2]])).unwrap();
        app.session.input(Input::Enter).unwrap();
        resume(&mut app);
        assert!(app.groupdlg.message.as_ref().is_some_and(|(m, _)| m.contains("Rails")), "{:?}", app.groupdlg.message);
    }
}
