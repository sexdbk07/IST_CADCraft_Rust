//! Associative array grips on the canvas: an arrow at a selected array's spacing and count
//! grips (rectangular) or its item angle and fill grips (polar), pointing the way the value
//! grows. Clicking one drags it ([`cadcraft_engine::Session::start_array_grip`]); the point
//! picked next sets the new value through ARRAYEDIT. Hovering shows what it changes.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, vec2};

use crate::CadApp;
use crate::canvas::Xf;
use crate::theme::Tokens;
use cadcraft_engine::cmd::{ArrayGrip, ArrayGripKind};
use cadcraft_engine::doc::{EntityKind, Handle};

/// Most selected arrays whose grips are shown.
const MAX_ARRAYS: usize = 20;

/// The grips of the selected associative arrays.
fn of_selection(app: &CadApp) -> Vec<(Handle, ArrayGrip)> {
    let Ok(st) = app.session.state() else { return Vec::new() };
    app.session
        .selection()
        .into_iter()
        .filter(|h| matches!(st.doc.entity(*h).map(|e| &e.kind), Some(EntityKind::Insert(_))))
        .filter(|h| st.doc.entity(*h).is_some_and(|e| st.shows(e) && !st.doc.layer(&e.common.layer).is_some_and(|l| l.locked)))
        .take(MAX_ARRAYS)
        .flat_map(|h| cadcraft_engine::cmd::array_grips(&st.doc, h).into_iter().map(move |g| (h, g)))
        .collect()
}

/// An arrow at the grip, pointing the way its value grows on screen.
fn outline(xf: &Xf, g: &ArrayGrip, gs: f32) -> Vec<Pos2> {
    let c = xf.to_screen(g.at);
    let ahead = xf.to_screen(g.at + g.dir) - c;
    let u = if ahead.length() > 1e-6 { ahead / ahead.length() } else { vec2(1.0, 0.0) };
    let n = vec2(-u.y, u.x);
    let (len, half) = (gs * 1.6, gs * 1.1);
    vec![c - u * (len * 0.5) + n * half, c + u * (len * 0.8), c - u * (len * 0.5) - n * half]
}

fn hit(xf: &Xf, g: &ArrayGrip, gs: f32, p: Pos2) -> bool {
    Rect::from_points(&outline(xf, g, gs)).expand(3.0).contains(p)
}

/// Draw the array grips of the selection, the one under the cursor warm.
pub(crate) fn draw(app: &CadApp, painter: &Painter, xf: &Xf, rect: Rect, hover: Option<Pos2>) {
    let t = Tokens::get();
    let gs = app.session.settings.gripsize as f32;
    for (_, g) in of_selection(app) {
        if !rect.contains(xf.to_screen(g.at)) {
            continue;
        }
        let warm = hover.is_some_and(|p| hit(xf, &g, gs, p));
        let fill = if warm { Color32::from_rgb(0xff, 0x7f, 0x9f) } else { t.grip_dyn };
        painter.add(Shape::convex_polygon(outline(xf, &g, gs), fill, Stroke::new(1.0, Color32::from_rgb(0x10, 0x30, 0x80))));
        if warm {
            let at = xf.to_screen(g.at) + vec2(gs * 2.0, gs * 2.0);
            let label = crate::i18n::t(g.kind.label());
            let font = egui::FontId::proportional(11.0);
            let galley = painter.layout_no_wrap(label.to_string(), font, t.text);
            let r = Rect::from_min_size(at, galley.size() + vec2(8.0, 4.0));
            painter.rect_filled(r, 3.0, t.panel);
            painter.galley(at + vec2(4.0, 2.0), galley, t.text);
        }
    }
}

/// The array grip under `hover`, if any.
pub(crate) fn at(app: &CadApp, xf: &Xf, hover: Option<Pos2>) -> Option<(Handle, ArrayGripKind)> {
    let p = hover?;
    let gs = app.session.settings.gripsize as f32;
    of_selection(app).into_iter().find(|(_, g)| hit(xf, g, gs, p)).map(|(h, g)| (h, g.kind))
}

/// A click on an array grip: drag it.
pub(crate) fn click(app: &mut CadApp, (h, kind): (Handle, ArrayGripKind)) {
    app.canvas.hot_grips.clear();
    if let Err(e) = app.session.start_array_grip(h, kind) {
        app.session.echo(e.to_string());
    }
}
