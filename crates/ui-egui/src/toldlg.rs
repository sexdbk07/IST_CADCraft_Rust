//! The Geometric Tolerance dialog (TOLERANCE from a menu, the toolbar or the command line): two
//! rows of a feature control frame — characteristic symbol, two tolerances (diameter, value,
//! material condition) and three datums (letter, material condition) — with the projected
//! tolerance zone height and the datum identifier. OK hides the dialog to pick the location and
//! runs `tolerance` with the fields, so the automation interface makes the same frame.

use egui::{RichText, vec2};
use serde_json::{Value, json};

use crate::CadApp;

/// The characteristics: (shown name, the `symbol` parameter).
const SYMBOLS: &[(&str, &str)] = &[
    ("(none)", ""),
    ("Position", "position"),
    ("Concentricity", "concentricity"),
    ("Symmetry", "symmetry"),
    ("Parallelism", "parallelism"),
    ("Perpendicularity", "perpendicularity"),
    ("Angularity", "angularity"),
    ("Cylindricity", "cylindricity"),
    ("Flatness", "flatness"),
    ("Circularity", "circularity"),
    ("Straightness", "straightness"),
    ("Profile of a surface", "surfaceprofile"),
    ("Profile of a line", "lineprofile"),
    ("Circular runout", "circularrunout"),
    ("Total runout", "totalrunout"),
];

/// Material conditions: (shown, the parameter).
const MATERIALS: &[(&str, &str)] = &[("—", ""), ("M  (maximum material)", "M"), ("L  (least material)", "L"), ("S  (regardless of size)", "S")];

/// One tolerance's fields.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tol {
    pub diameter: bool,
    pub value: String,
    pub material: usize,
}

/// One datum's fields.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Datum {
    pub letter: String,
    pub material: usize,
}

/// One row of the frame.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Row {
    pub symbol: usize,
    pub tol: [Tol; 2],
    pub datums: [Datum; 3],
}

/// The dialog's fields, kept between uses as AutoCAD keeps them.
#[derive(Clone, Default, Debug)]
pub struct State {
    pub rows: [Row; 2],
    pub height: String,
    pub projected: bool,
    pub datum_id: String,
    /// Waiting for the location (the drawing it was asked on).
    picking: Option<Option<u64>>,
    pub error: Option<String>,
}

impl Row {
    fn is_empty(&self) -> bool {
        self.symbol == 0 && self.tol.iter().all(|t| t.value.trim().is_empty()) && self.datums.iter().all(|d| d.letter.trim().is_empty())
    }

    /// The row as `tolerance` takes it (`symbol`, `tol1`, `tol2`, `datums`).
    fn params(&self) -> serde_json::Map<String, Value> {
        let mut o = serde_json::Map::new();
        if let Some((_, s)) = SYMBOLS.get(self.symbol).filter(|(_, s)| !s.is_empty()) {
            o.insert("symbol".into(), json!(s));
        }
        for (k, t) in ["tol1", "tol2"].iter().zip(&self.tol) {
            if !t.value.trim().is_empty() || t.diameter {
                let mut v = json!({ "value": t.value.trim(), "diameter": t.diameter });
                if let Some((_, m)) = MATERIALS.get(t.material).filter(|(_, m)| !m.is_empty()) {
                    v["material"] = json!(m);
                }
                o.insert((*k).into(), v);
            }
        }
        let datums: Vec<Value> = self
            .datums
            .iter()
            .filter(|d| !d.letter.trim().is_empty())
            .map(|d| {
                let mut v = json!({ "letter": d.letter.trim().to_ascii_uppercase() });
                if let Some((_, m)) = MATERIALS.get(d.material).filter(|(_, m)| !m.is_empty()) {
                    v["material"] = json!(m);
                }
                v
            })
            .collect();
        if !datums.is_empty() {
            o.insert("datums".into(), json!(datums));
        }
        o
    }
}

impl State {
    /// The `tolerance` parameters for the fields, at `at`.
    pub fn params(&self, at: [f64; 2]) -> Value {
        let mut o = self.rows[0].params();
        o.insert("at".into(), json!(at));
        if !self.rows[1].is_empty() {
            o.insert("line2".into(), Value::Object(self.rows[1].params()));
        }
        if !self.height.trim().is_empty() {
            o.insert("height".into(), json!(self.height.trim()));
        }
        if self.projected {
            o.insert("projected".into(), json!(true));
        }
        if !self.datum_id.trim().is_empty() {
            o.insert("datumId".into(), json!(self.datum_id.trim()));
        }
        Value::Object(o)
    }

    fn is_empty(&self) -> bool {
        self.rows.iter().all(Row::is_empty) && self.height.trim().is_empty() && !self.projected && self.datum_id.trim().is_empty()
    }
}

/// Open the dialog (TOLERANCE without parameters).
pub fn open(app: &mut CadApp) {
    app.toldlg.error = None;
    app.toldlg.picking = None;
    app.ui.dialog = Some("tolerance".into());
}

/// OK: hide the dialog and pick the location (WBLOCKPICK's Point).
fn start_pick(app: &mut CadApp) {
    let uid = app.session.state().ok().map(|s| s.uid);
    app.session.wblock_picks = None;
    app.ui.dialog = None;
    app.start("wblockpick");
    if app.session.running.is_none() {
        app.toldlg.error = Some(crate::tl!("A point can't be picked now.").to_string());
        app.ui.dialog = Some("tolerance".into());
        return;
    }
    if let Err(e) = app.session.input(cadcraft_engine::Input::Keyword("Point".into())) {
        app.session.echo(e.to_string());
    }
    app.toldlg.picking = Some(uid);
}

/// Each frame: once the location is picked, make the frame; Esc brings the dialog back.
pub fn resume(app: &mut CadApp) {
    if app.toldlg.picking.is_none() || app.session.running.is_some() {
        return;
    }
    let Some(uid) = app.toldlg.picking.take() else { return };
    let picks = app.session.wblock_picks.take();
    if app.session.state().ok().map(|s| s.uid) != uid {
        return;
    }
    let Some(at) = picks.and_then(|p| p.base) else {
        app.ui.dialog = Some("tolerance".into());
        return;
    };
    let p = app.toldlg.params([at.x, at.y]);
    if let Err(e) = app.run("tolerance", p) {
        app.toldlg.error = Some(e);
        app.ui.dialog = Some("tolerance".into());
    }
}

fn material_combo(ui: &mut egui::Ui, id: impl std::hash::Hash, m: &mut usize, name: &str) {
    let _ = egui::ComboBox::from_id_salt(id).width(34.0).selected_text(MATERIALS.get(*m).map_or("—", |c| if c.1.is_empty() { "—" } else { c.1 })).show_ui(ui, |ui| {
        for (i, (label, _)) in MATERIALS.iter().enumerate() {
            ui.selectable_value(m, i, crate::i18n::t(label));
        }
    })
    .response
    .on_hover_text(name);
}

/// The dialog.
pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let mut st = app.toldlg.clone();
    let (mut ok, mut cancel) = (false, false);
    egui::Window::new(crate::tl!("Geometric Tolerance")).id(egui::Id::unique("tolerance_dialog")).open(open).resizable(false).collapsible(false).show(ctx, |ui| {
        egui::Grid::new("tol_grid").num_columns(6).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
            for head in ["Sym", "Tolerance 1", "Tolerance 2", "Datum 1", "Datum 2", "Datum 3"] {
                ui.label(RichText::new(crate::i18n::t(head)).strong());
            }
            ui.end_row();
            for (r, row) in st.rows.iter_mut().enumerate() {
                egui::ComboBox::from_id_salt(("tol_sym", r)).width(130.0).selected_text(crate::i18n::t(SYMBOLS.get(row.symbol).map_or("(none)", |s| s.0))).show_ui(ui, |ui| {
                    for (i, (label, _)) in SYMBOLS.iter().enumerate() {
                        ui.selectable_value(&mut row.symbol, i, crate::i18n::t(label));
                    }
                });
                for (k, t) in row.tol.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let _ = ui.toggle_value(&mut t.diameter, "Ø").on_hover_text(crate::tl!("Diameter symbol"));
                        ui.add(egui::TextEdit::singleline(&mut t.value).desired_width(56.0));
                        material_combo(ui, ("tol_m", r, k), &mut t.material, crate::tl!("Material condition"));
                    });
                }
                for (k, d) in row.datums.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut d.letter).desired_width(32.0).char_limit(3));
                        material_combo(ui, ("datum_m", r, k), &mut d.material, crate::tl!("Material condition"));
                    });
                }
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        egui::Grid::new("tol_extra").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
            ui.label(crate::tl!("Height:"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut st.height).desired_width(70.0));
                ui.checkbox(&mut st.projected, crate::tl!("Projected Tolerance Zone"));
            });
            ui.end_row();
            ui.label(crate::tl!("Datum Identifier:"));
            ui.add(egui::TextEdit::singleline(&mut st.datum_id).desired_width(70.0).char_limit(3));
            ui.end_row();
        });
        if let Some(e) = &st.error {
            ui.colored_label(crate::theme::Tokens::get().warn, e);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add_enabled(!st.is_empty(), egui::Button::new(crate::tl!("OK"))).on_hover_text(crate::tl!("Pick where the frame goes")).clicked() {
                ok = true;
            }
            if ui.button(crate::tl!("Cancel")).clicked() {
                cancel = true;
            }
        });
    });
    st.picking = app.toldlg.picking;
    app.toldlg = st;
    if ok {
        app.toldlg.error = None;
        start_pick(app);
    } else if cancel {
        *open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_engine::Session;
    use cadcraft_engine::geom::Vec2;

    /// The fields make the frame `tolerance` would from the same parts typed at the command
    /// line, OK picks the location, and Esc while picking brings the dialog back.
    #[test]
    fn dialog_fields_make_the_frame_at_the_picked_point() {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        open(&mut app);
        let st = &mut app.toldlg;
        st.rows[0].symbol = 1;
        st.rows[0].tol[0] = Tol { diameter: true, value: "0.1".into(), material: 1 };
        st.rows[0].datums[0].letter = "a".into();
        st.rows[0].datums[1] = Datum { letter: "B".into(), material: 1 };
        start_pick(&mut app);
        assert_eq!(app.ui.dialog, None, "hidden while picking");
        app.session.cancel();
        resume(&mut app);
        assert_eq!(app.ui.dialog.as_deref(), Some("tolerance"), "Esc brings it back");
        start_pick(&mut app);
        app.session.input(cadcraft_engine::Input::Point(Vec2::new(10.0, 20.0))).unwrap();
        resume(&mut app);
        assert!(app.toldlg.error.is_none(), "{:?}", app.toldlg.error);
        let d = app.session.doc().unwrap();
        let t = d.model.iter().find_map(|e| if let cadcraft_engine::doc::EntityKind::Tolerance(t) = &e.kind { Some(t.clone()) } else { None });
        let t = t.expect("a frame was made");
        assert!((t.insert.x - 10.0).abs() < 1e-9 && (t.insert.y - 20.0).abs() < 1e-9);
        let mut typed = Session::new();
        let r = typed.execute("tolerance", &json!({ "at": [0, 0], "symbol": "position", "tol1": "%%c0.1(M)", "datums": ["A", "B(M)"] })).unwrap();
        assert_eq!(t.text, r["text"].as_str().unwrap(), "the same frame as typed");
    }
}
