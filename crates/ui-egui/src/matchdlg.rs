//! MATCHPROP's Property Settings dialog: shown while MATCHPROP asks which properties to copy
//! (its Settings option), with a check box per property in Basic Properties and Special
//! Properties. Each box answers the prompt with that property's keyword, OK answers Done and
//! Cancel turns back what changed first, so the command line and the automation interface see
//! the same changes.

use cadcraft_engine::cmd::MatchProps;
use egui::{RichText, vec2};

use crate::CadApp;

/// The prompt MATCHPROP shows for its settings.
const SETTINGS_PROMPT: &str = "Enter a property to turn on or off";

type Field = fn(&MatchProps) -> bool;

/// (label, the prompt's keyword, the setting), Basic Properties then Special Properties.
const BASIC: &[(&str, &str, Field)] = &[
    ("Color", "Color", |m| m.color),
    ("Layer", "LAyer", |m| m.layer),
    ("Linetype", "LType", |m| m.linetype),
    ("Linetype Scale", "LTScale", |m| m.ltscale),
    ("Lineweight", "LWeight", |m| m.lineweight),
    ("Transparency", "TRansparency", |m| m.transparency),
    ("Thickness", "THickness", |m| m.thickness),
    ("Plot Style", "PLotstyle", |m| m.plot_style),
];
const SPECIAL: &[(&str, &str, Field)] = &[
    ("Dimension", "DImension", |m| m.dimension),
    ("Text", "TExt", |m| m.text),
    ("Hatch", "Hatch", |m| m.hatch),
    ("Polyline", "POlyline", |m| m.polyline),
    ("Viewport", "Viewport", |m| m.viewport),
    ("Table", "TAble", |m| m.table),
    ("Multileader", "Multileader", |m| m.multileader),
];

/// Whether MATCHPROP is asking for its settings now.
fn asking(app: &CadApp) -> bool {
    app.session.running.as_ref().is_some_and(|r| r.id == "matchprop") && app.session.current_prompt().is_some_and(|p| p.message == SETTINGS_PROMPT)
}

/// Answer MATCHPROP's settings prompt with `kw`.
fn answer(app: &mut CadApp, kw: &str) {
    if let Err(e) = app.session.input(cadcraft_engine::Input::Keyword(kw.into())) {
        app.session.echo(e.to_string());
    }
}

/// Each frame: the dialog while MATCHPROP asks for its settings.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let id = egui::Id::unique("matchprop_settings_before");
    if !asking(app) {
        ctx.data_mut(|d| d.remove::<MatchProps>(id));
        return;
    }
    let now = app.session.last_used.matchprop;
    // The settings as the dialog opened, for Cancel.
    let before = ctx.data_mut(|d| match d.get_temp::<MatchProps>(id) {
        Some(b) => b,
        None => {
            d.insert_temp(id, now);
            now
        }
    });
    let mut toggle: Option<&'static str> = None;
    let (mut ok, mut cancel) = (false, false);
    let mut open = true;
    egui::Window::new(crate::tl!("Property Settings")).id(egui::Id::unique("matchprop_settings")).open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
        let group = |ui: &mut egui::Ui, title: &str, items: &'static [(&'static str, &'static str, Field)], toggle: &mut Option<&'static str>| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(crate::i18n::t(title)).strong());
                egui::Grid::new(title).num_columns(2).spacing(vec2(24.0, 4.0)).show(ui, |ui| {
                    for (i, (label, kw, on)) in items.iter().enumerate() {
                        let mut v = on(&now);
                        if ui.checkbox(&mut v, crate::i18n::t(label)).changed() {
                            *toggle = Some(kw);
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            });
        };
        group(ui, "Basic Properties", BASIC, &mut toggle);
        ui.add_space(4.0);
        group(ui, "Special Properties", SPECIAL, &mut toggle);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(crate::tl!("Select All")).clicked() {
                toggle = Some("ALL");
            }
            if ui.button(crate::tl!("Clear All")).clicked() {
                toggle = Some("None");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(crate::tl!("Cancel")).clicked() {
                    cancel = true;
                }
                if ui.button(crate::tl!("OK")).clicked() {
                    ok = true;
                }
            });
        });
    });
    if let Some(kw) = toggle {
        answer(app, kw);
    }
    if cancel || !open {
        // Turn back each property that changed, then leave the settings.
        let now = app.session.last_used.matchprop;
        for (_, kw, on) in BASIC.iter().chain(SPECIAL) {
            if on(&now) != on(&before) {
                answer(app, kw);
            }
        }
        answer(app, "Done");
    } else if ok {
        answer(app, "Done");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_engine::Session;
    use serde_json::json;

    /// MATCHPROP's Settings opens the dialog; a box turns its property off through the prompt,
    /// and Cancel turns it back.
    #[test]
    fn matchprop_settings_dialog_changes_and_cancels() {
        let mut s = Session::new();
        s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
        s.set_selection(Vec::new());
        let mut app = CadApp::new(s, crate::Services::default());
        let h = app.session.doc().unwrap().model.iter().next().unwrap().handle;
        app.start("matchprop");
        app.session.input(cadcraft_engine::Input::Pick(vec![h])).unwrap();
        answer(&mut app, "Settings");
        assert!(asking(&app), "{:?}", app.session.current_prompt().map(|p| p.message));
        answer(&mut app, "Color");
        assert!(!app.session.last_used.matchprop.color, "Color off");
        answer(&mut app, "Color");
        answer(&mut app, "Done");
        assert!(!asking(&app) && app.session.running.is_some(), "back to the destination prompt");
    }
}
