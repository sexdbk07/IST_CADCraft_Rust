//! `properties.set`: change properties of the selected objects, the way the Properties palette
//! edits them. Keys that no selected object takes come back in `ignored`.

use std::collections::{BTreeSet, HashMap};

use cadcraft_color::Color;
use cadcraft_doc::{
    AnnoScale, Arc, Circle, DimStyle, Dimension, Drawing, Entity, EntityKind, HAlign, Handle, Hatch, Insert, Line, Lineweight, MText, Text,
    Transparency, VAlign,
};
use cadcraft_geom::{Vec2, Vec3};
use serde_json::{Value, json};

use super::{parse_color, parse_transparency};
use crate::cmd::{bad, point_value, str_param, targets};
use crate::properties::{LINE_PITCH, is_dim_linetype, join_post, split_post};
use crate::{Result, Session};

/// One coordinate of `p` at a time, the others kept: `keys` name x, y and z (the palette's
/// Start X … Center Z rows).
fn set_coords(p: &mut Vec3, c: &Call<'_>, keys: [&'static str; 3], used: &mut Used<'_>) {
    for (i, key) in keys.into_iter().enumerate() {
        let Some(v) = c.num(key) else { continue };
        match i {
            0 => p.x = v,
            1 => p.y = v,
            _ => p.z = v,
        }
        used.insert(key);
    }
}

/// The Position X / Position Y of a block reference, point, table, image or tolerance: the
/// object moves there, attributes and all, as MOVE moves it.
fn move_to(k: &mut EntityKind, c: &Call<'_>, used: &mut Used<'_>) {
    let at = match k {
        EntityKind::Insert(i) => i.insert.xy(),
        EntityKind::Point(pt) => pt.p.xy(),
        EntityKind::Table(t) => t.insert.xy(),
        EntityKind::Image(im) => im.insert.xy(),
        EntityKind::Tolerance(t) => t.insert.xy(),
        _ => return,
    };
    let (x, y) = (c.num("positionX"), c.num("positionY"));
    if x.is_none() && y.is_none() {
        return move_z(k, c, used);
    }
    let to = Vec2::new(x.unwrap_or(at.x), y.unwrap_or(at.y));
    k.transform(&cadcraft_geom::Mat3::translate(to - at));
    used.extend(x.map(|_| "positionX"));
    used.extend(y.map(|_| "positionY"));
    move_z(k, c, used);
}

/// Position Z of a block reference or point (attributes keep their own elevation).
fn move_z(k: &mut EntityKind, c: &Call<'_>, used: &mut Used<'_>) {
    let Some(z) = c.num("positionZ") else { return };
    match k {
        EntityKind::Insert(i) => i.insert.z = z,
        EntityKind::Point(pt) => pt.p.z = z,
        EntityKind::Table(t) => t.insert.z = z,
        EntityKind::Image(im) => im.insert.z = z,
        EntityKind::Tolerance(t) => t.insert.z = z,
        _ => return,
    }
    used.insert("positionZ");
}

fn set_xy(p: &mut Vec3, v: &Value) {
    if let Some(q) = point_value(v) {
        p.x = q.x;
        p.y = q.y;
    }
}

/// Keys `properties.set` handles itself; the rest that name a dimension style variable (a field
/// such as `textHeight` or a DIM* name such as `DIMTXT`) set per-dimension overrides.
const SET_KEYS: &[&str] = &[
    "handles",
    "handle",
    "layer",
    "color",
    "linetype",
    "lineweight",
    "ltscale",
    "thickness",
    "transparency",
    "visible",
    "annotative",
    "dimStyle",
    "textOverride",
    "textRotation",
    "textPositionX",
    "textPositionY",
    "clearOverrides",
    "clear",
    "prefix",
    "suffix",
    "altPrefix",
    "altSuffix",
    // An insert's or hatch's scale; a dimension's overall scale is `dimScale` (or DIMSCALE).
    "scale",
];

/// The dimension style variables of a call, checked once: canonical field names with their
/// values, and the keys they were given as. Unusable values are left out (and so `ignored`).
struct DimVars {
    fields: Vec<(&'static str, Value)>,
    keys: Vec<String>,
}

impl DimVars {
    fn new(d: &Drawing, p: &Value) -> Result<Self> {
        // Text height, arrow size, overall scale (`dimScale`) and precision are refused, not
        // ignored, when unusable, and the last two have names of their own (#1473).
        let checked = super::dim_overrides(p)?;
        let mut given = serde_json::Map::new();
        for (k, v) in p.as_object().into_iter().flatten() {
            if SET_KEYS.contains(&k.as_str()) {
                continue;
            }
            let Some(field) = DimStyle::field_name(k).filter(|f| !matches!(*f, "name" | "annotative")) else { continue };
            let v = match (field, v.as_str()) {
                // A text style or linetype that doesn't exist would fall back without a word.
                ("textStyle", Some(n)) => {
                    json!(d.text_style(n).map(|st| st.name.clone()).ok_or_else(|| bad("properties.set", format!("text style `{n}` not found")))?)
                }
                (f, Some(n)) if is_dim_linetype(f) => {
                    if n.is_empty() || n.eq_ignore_ascii_case("ByBlock") {
                        json!("")
                    } else {
                        json!(d.linetype(n).map(|t| t.name.clone()).ok_or_else(|| bad("properties.set", format!("linetype `{n}` is not loaded")))?)
                    }
                }
                // Closed filled is `""` among the arrowheads, but an empty per-end arrowhead draws
                // DIMBLK's: chosen for one end, it's named.
                ("arrowBlock1" | "arrowBlock2", Some("")) => json!("_CLOSEDFILLED"),
                _ => v.clone(),
            };
            given.insert(k.clone(), v);
        }
        let rejected = DimStyle::default().apply_fields(&given);
        let mut out = DimVars { fields: Vec::new(), keys: Vec::new() };
        for (k, v) in given {
            if rejected.contains(&k) {
                continue;
            }
            if let Some(f) = DimStyle::field_name(&k) {
                out.fields.push((f, v));
                out.keys.push(k);
            }
        }
        for (key, field) in [("dimScale", "scale"), ("precision", "decimals")] {
            if let Some(v) = checked.get(field) {
                out.fields.push((field, v.clone()));
                out.keys.push(key.to_string());
            }
        }
        Ok(out)
    }
}

/// What some edits need to know about objects before they change.
#[derive(Default)]
struct Prepared {
    /// TEXT made aligned or fit: where its baseline ends (its width along its rotation).
    ends: HashMap<Handle, Vec2>,
    /// Dimensions: where their text is drawn now.
    text_pos: HashMap<Handle, Vec2>,
    /// The DIMPOST and DIMAPOST templates of each dimension style (by lowercase name), when a
    /// prefix or suffix is edited: a dimension's are worked out after its other edits.
    posts: Option<HashMap<String, (String, String)>>,
}

impl Prepared {
    fn new(d: &Drawing, p: &Value, hs: &[Handle]) -> Self {
        let mut out = Prepared::default();
        let two_points = str_param(p, "justify").and_then(crate::cmd::draw::justify).is_some_and(|(h, _)| matches!(h, HAlign::Aligned | HAlign::Fit));
        let moves_text = p.get("textPositionX").is_some() || p.get("textPositionY").is_some();
        let posts = ["prefix", "suffix", "altPrefix", "altSuffix"].iter().any(|k| p.get(*k).is_some());
        if !(two_points || moves_text || posts) {
            return out;
        }
        for h in hs {
            let Some(e) = d.entity(*h) else { continue };
            match &e.kind {
                EntityKind::Text(t) if two_points => {
                    // The text as this call leaves it: its contents, style, height, width factor
                    // and rotation, where the call sets them too.
                    let num = |k: &str| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite());
                    let style = str_param(p, "style").and_then(|n| d.text_style(n)).map_or(t.style.as_str(), |s| s.name.as_str());
                    let value = str_param(p, "text").unwrap_or(&t.value);
                    let height = num("height").filter(|x| *x > 0.0).unwrap_or(t.height);
                    let width_factor = num("widthFactor").filter(|x| *x > 0.0).unwrap_or(t.width_factor);
                    let rotation = num("rotation").map_or(t.rotation, f64::to_radians);
                    let font = cadcraft_fonts::TextFont::resolve(&d.text_style(style).cloned().unwrap_or_default().font);
                    let w = cadcraft_fonts::text_width(&font, value, height, width_factor);
                    let w = if w.is_finite() && w > 1e-9 { w } else { height.max(1e-9) };
                    out.ends.insert(*h, Vec2::polar(t.justify_point(), w, rotation));
                }
                EntityKind::Dimension(dm) if moves_text => {
                    out.text_pos.insert(*h, cadcraft_render::dimension_in(d, dm).text_pos);
                }
                _ => {}
            }
        }
        if posts {
            out.posts = Some(d.dim_styles.iter().map(|st| (st.name.to_ascii_lowercase(), (st.post.clone(), st.alt_post.clone()))).collect());
        }
        out
    }
}

/// Give TEXT a justification. It keeps the point it is placed by, so the text moves (as
/// AutoCAD's Properties Justify does); aligned and fit text then ends at `end`.
fn set_justify(t: &mut Text, h: HAlign, v: VAlign, end: Option<Vec2>) {
    let at = t.justify_point();
    let z = t.insert.z;
    let was_two_points = matches!(t.halign, HAlign::Aligned | HAlign::Fit) && t.align_pt.is_some();
    let two_points = matches!(h, HAlign::Aligned | HAlign::Fit);
    t.halign = h;
    t.valign = if two_points { VAlign::Baseline } else { v };
    if two_points {
        // Between aligned and fit the two points stay.
        if !was_two_points {
            t.insert = at.to3(z);
            t.align_pt = Some(end.unwrap_or_else(|| Vec2::polar(at, t.height.max(1e-9), t.rotation)).to3(z));
        }
    } else if (h, v) == (HAlign::Left, VAlign::Baseline) {
        t.insert = at.to3(z);
        t.align_pt = None;
    } else {
        t.insert = at.to3(z);
        t.align_pt = Some(at.to3(z));
    }
}

/// Move TEXT by `d` (both of its points).
fn shift(t: &mut Text, d: Vec2) {
    for q in std::iter::once(&mut t.insert).chain(t.align_pt.as_mut()) {
        q.x += d.x;
        q.y += d.y;
    }
}

/// Set a per-dimension override, replacing the same variable under another spelling (a DIM*
/// name read from a file).
fn set_override(dm: &mut cadcraft_doc::Dimension, field: &'static str, v: Value) {
    dm.overrides.retain(|k, _| DimStyle::field_name(k) != Some(field));
    dm.overrides.insert(field.to_string(), v);
}

/// A `properties.set` call, checked before any object changes: the values every object takes,
/// and what the edits need to know beforehand.
struct Call<'a> {
    p: &'a Value,
    color: Option<Color>,
    transparency: Option<Transparency>,
    thickness: Option<f64>,
    lineweight: Option<Lineweight>,
    linetype: Option<String>,
    dim_style: Option<String>,
    text_style: Option<String>,
    /// A multileader style, checked to exist.
    mleader_style: Option<String>,
    /// The block a block reference is switched to (its Name row), checked to exist and not to
    /// contain the block being edited.
    block: Option<String>,
    /// A table style, checked to exist.
    table_style: Option<String>,
    /// The block a multileader's block content is switched to, checked as `block` is.
    source_block: Option<String>,
    /// Each multileader style's landing distance, for Horizontal landing turned back on.
    mleader_doglegs: Vec<(String, f64)>,
    dim_vars: DimVars,
    prep: Prepared,
    anno_scale: AnnoScale,
}

/// The keys some object took.
type Used<'c> = BTreeSet<&'c str>;

impl Call<'_> {
    /// A finite number under `k`.
    fn num(&self, k: &str) -> Option<f64> {
        self.p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite())
    }
}

/// The objects `properties.set` leaves alone, as CHPROP, MATCHPROP and MOVE do: those on locked
/// layers and, while a reference is edited in place, those outside the working set.
#[derive(Default)]
struct LeftOut {
    locked: usize,
    outside: usize,
}

impl LeftOut {
    /// `hs` without the objects that can't be edited, each object once, and how many those were. A
    /// handle that names no object is an error, before anything changes.
    fn split(s: &Session, hs: Vec<Handle>) -> Result<(Vec<Handle>, LeftOut)> {
        let d = s.doc()?;
        // The working set, once: `RefEdit::is_working` searches a list.
        let working: Option<std::collections::HashSet<Handle>> = d.refedit.as_ref().map(|r| r.items.iter().map(|i| i.copy).collect());
        let mut seen = std::collections::HashSet::new();
        let mut out = LeftOut::default();
        let mut free = Vec::new();
        for h in hs {
            let Some(e) = d.entity(h) else {
                return Err(cadcraft_doc::DocError::NoEntity(h).into());
            };
            if !seen.insert(h) {
                continue;
            }
            if working.as_ref().is_some_and(|w| !w.contains(&h)) {
                out.outside += 1;
            } else if d.layer(&e.common.layer).is_some_and(|l| l.locked) {
                out.locked += 1;
            } else {
                free.push(h);
            }
        }
        Ok((free, out))
    }

    /// `{changed, locked, ignored}`, and a message saying how many were left out when any were.
    fn result(&self, changed: usize, ignored: &[&str]) -> Value {
        let mut notes = Vec::new();
        match self.locked {
            0 => {}
            1 => notes.push("1 object was on a locked layer.".to_string()),
            n => notes.push(format!("{n} objects were on a locked layer.")),
        }
        match self.outside {
            0 => {}
            1 => notes.push("1 object was not in the working set.".to_string()),
            n => notes.push(format!("{n} objects were not in the working set.")),
        }
        if changed == 0 && !notes.is_empty() {
            notes.push("Nothing was changed.".to_string());
        }
        let mut r = json!({ "changed": changed, "locked": self.locked + self.outside, "ignored": ignored });
        if !notes.is_empty()
            && let Some(o) = r.as_object_mut()
        {
            o.insert("message".into(), json!(notes.join(" ")));
        }
        r
    }
}

pub(super) fn run_set(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    if hs.is_empty() {
        return Err(bad("properties.set", "nothing selected"));
    }
    let (hs, left_out) = LeftOut::split(s, hs)?;
    let color = p.get("color").map(|c| parse_color(c).ok_or_else(|| bad("properties.set", "bad colour"))).transpose()?;
    let transparency = p
        .get("transparency")
        .map(|v| parse_transparency(v).ok_or_else(|| bad("properties.set", "transparency must be ByLayer, ByBlock or a percentage from 0 to 90")))
        .transpose()?;
    let thickness = p
        .get("thickness")
        .map(|v| v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad("properties.set", "thickness must be a finite number")))
        .transpose()?;
    let lineweight =
        p.get("lineweight").map(|v| crate::cmd::layer::parse_lw(v).ok_or_else(|| bad("properties.set", "bad lineweight"))).transpose()?;
    // Every check reads the drawing first: a refused call leaves no empty undo step.
    let d = s.doc()?;
    // An explicit object linetype must be ByLayer, ByBlock or a loaded definition (as `linetype current` requires).
    let linetype = str_param(p, "linetype")
        .map(|n| {
            if n.eq_ignore_ascii_case("ByLayer") || n.eq_ignore_ascii_case("ByBlock") {
                Ok(n.to_string())
            } else {
                d.linetype(n).map(|t| t.name.clone()).ok_or_else(|| bad("properties.set", format!("linetype `{n}` is not loaded")))
            }
        })
        .transpose()?;
    let dim_style = str_param(p, "dimStyle")
        .map(|n| d.dim_style(n).map(|st| st.name.clone()).ok_or_else(|| bad("properties.set", format!("dimension style `{n}` not found"))))
        .transpose()?;
    let text_style = str_param(p, "style")
        .map(|n| d.text_style(n).map(|st| st.name.clone()).ok_or_else(|| bad("properties.set", format!("text style `{n}` not found"))))
        .transpose()?;
    let mleader_style = str_param(p, "mleaderStyle")
        .map(|n| {
            d.mleader_styles
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(n.trim()))
                .map(|m| m.name.clone())
                .ok_or_else(|| bad("properties.set", format!("multileader style `{n}` not found")))
        })
        .transpose()?;
    let block = match str_param(p, "name") {
        Some(n) => Some(block_to_use(s, n)?),
        None => None,
    };
    let table_style = str_param(p, "tableStyle")
        .map(|n| {
            d.table_styles
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(n.trim()))
                .map(|t| t.name.clone())
                .ok_or_else(|| bad("properties.set", format!("table style `{n}` not found")))
        })
        .transpose()?;
    let source_block = match str_param(p, "sourceBlock") {
        Some(n) => Some(block_to_use(s, n)?),
        None => None,
    };
    let d = s.doc()?;
    let dim_vars = DimVars::new(d, p)?;
    // A pattern must be one each hatch can take, as HATCHEDIT refuses others.
    if let Some(v) = str_param(p, "pattern").filter(|v| !v.trim().is_empty())
        && hs.iter().any(|h| matches!(d.entity(*h).map(|e| &e.kind), Some(EntityKind::Hatch(x)) if !crate::cmd::hatch::takes_pattern(x, v)))
    {
        return Err(bad("properties.set", format!("unknown pattern {}", v.trim().to_ascii_uppercase())));
    }
    if hs.is_empty() {
        // Every object was left out: the drawing stays as it was, with no undo step.
        return Ok(left_out.result(0, &[]));
    }
    let prep = Prepared::new(d, p, &hs);
    let anno_scale = d.current_anno_scale();
    let mleader_doglegs: Vec<(String, f64)> = d.mleader_styles.iter().map(|m| (m.name.clone(), m.dogleg)).collect();
    let c = Call { p, color, transparency, thickness, lineweight, linetype, dim_style, text_style, mleader_style, block, source_block, table_style, mleader_doglegs, dim_vars, prep, anno_scale };
    // A failed call changes nothing (a command's error doesn't undo what it did), so the drawing
    // is taken for writing, and the layer made, only after every check.
    let d = s.doc_mut()?;
    if let Some(l) = str_param(p, "layer") {
        d.ensure_layer(l);
    }
    let mut used = Used::new();
    for h in &hs {
        let h = *h;
        d.modify_entity(h, |e| {
            common(e, &c, &mut used);
            move_to(&mut e.kind, &c, &mut used);
            match &mut e.kind {
                EntityKind::Line(l) => line(l, &c, &mut used),
                EntityKind::Circle(ci) => circle(ci, &c, &mut used),
                EntityKind::Arc(a) => arc(a, &c, &mut used),
                EntityKind::Text(t) => {
                    text(t, &c, h, &mut used);
                    text_position(t, &c, &mut used);
                }
                EntityKind::MText(t) => mtext(t, &c, &mut used),
                EntityKind::MLeader(m) => mleader(m, &c, &mut used),
                EntityKind::Leader(l) => leader(l, &c, &mut used),
                EntityKind::LwPolyline(pl) => {
                    if let Some(x) = c.num("width").filter(|x| *x >= 0.0) {
                        pl.const_width = x;
                        used.insert("width");
                    }
                    if let Some(closed) = p.get("closed").and_then(Value::as_bool) {
                        pl.closed = closed;
                        used.insert("closed");
                    }
                    if let Some(on) = p.get("plinegen").and_then(Value::as_bool) {
                        pl.plinegen = on;
                        used.insert("plinegen");
                    }
                    if let Some(z) = c.num("elevation") {
                        pl.elevation = z;
                        used.insert("elevation");
                    }
                    polyline_vertex(pl, &c, &mut used);
                }
                EntityKind::Ellipse(el) => ellipse(el, &c, &mut used),
                EntityKind::Insert(i) => insert(i, &c, &mut used),
                EntityKind::Dimension(dm) => dimension(dm, &c, h, &mut used),
                EntityKind::Hatch(ha) => hatch(ha, &c, &mut used),
                EntityKind::Spline(sp) => spline(sp, &c, &mut used),
                EntityKind::Ray(r) | EntityKind::XLine(r) => ray(r, &c, &mut used),
                EntityKind::Table(t) => table(t, &c, &mut used),
                EntityKind::Viewport(v) => viewport(v, &c, &mut used),
                EntityKind::Image(im) => image(im, &c, &mut used),
                EntityKind::Wipeout(w) => {
                    // The closing point repeats the first: they move together.
                    let closed = w.boundary.len() > 1 && w.boundary.first() == w.boundary.last();
                    let last = w.boundary.len().saturating_sub(1);
                    if let Some(i) = move_vertex(w.boundary.as_mut_slice(), &c, &mut used)
                        && i == 0
                        && closed
                    {
                        w.boundary[last] = w.boundary[0];
                    }
                }
                EntityKind::Solid(so) | EntityKind::Trace(so) => {
                    let mut pts: Vec<Vec2> = so.corners.iter().map(|q| q.xy()).collect();
                    if let Some(i) = move_vertex(&mut pts, &c, &mut used) {
                        so.corners[i].x = pts[i].x;
                        so.corners[i].y = pts[i].y;
                    }
                }
                EntityKind::Face3d(f) => {
                    let mut pts: Vec<Vec2> = f.corners.iter().map(|q| q.xy()).collect();
                    if let Some(i) = move_vertex(&mut pts, &c, &mut used) {
                        f.corners[i].x = pts[i].x;
                        f.corners[i].y = pts[i].y;
                    }
                    if let Some(i) = vertex_index(&c)
                        && let (Some(z), Some(q)) = (c.num("vertexZ"), f.corners.get_mut(i))
                    {
                        q.z = z;
                        used.insert("vertexZ");
                    }
                }
                EntityKind::Polyline3d(pl) => {
                    let mut pts: Vec<Vec2> = pl.points.iter().map(|q| q.xy()).collect();
                    if let Some(i) = move_vertex(&mut pts, &c, &mut used) {
                        pl.points[i].x = pts[i].x;
                        pl.points[i].y = pts[i].y;
                    }
                    if let Some(i) = vertex_index(&c)
                        && let (Some(z), Some(q)) = (c.num("vertexZ"), pl.points.get_mut(i))
                    {
                        q.z = z;
                        used.insert("vertexZ");
                    }
                    if let Some(closed) = p.get("closed").and_then(Value::as_bool) {
                        pl.closed = closed;
                        used.insert("closed");
                    }
                }
                EntityKind::Helix(hx) => helix(hx, &c, &mut used),
                EntityKind::Tolerance(t) => {
                    if let Some(st) = &c.dim_style {
                        t.style.clone_from(st);
                        used.insert("dimStyle");
                    }
                    if let Some(v) = str_param(p, "text") {
                        t.text = v.to_string();
                        used.insert("text");
                    }
                }
                EntityKind::AttDef(a) => {
                    attdef(a, &c, &mut used);
                    text(&mut a.text, &c, h, &mut used);
                    text_position(&mut a.text, &c, &mut used);
                }
                _ => {}
            }
        })?;
    }
    // A table's Rows and Columns: rows and columns added or taken away at the end, as the
    // table's own row and column commands do it.
    let size = |k: &str| {
        let v = p.get(k)?;
        // A whole number, typed as 4 or 4.0.
        let n = v.as_u64().or_else(|| v.as_f64().filter(|x| x.fract() == 0.0 && (1.0..1e6).contains(x)).map(|x| x as u64))?;
        usize::try_from(n).ok().filter(|n| *n >= 1)
    };
    let (rows, cols) = (size("rows"), size("columns"));
    if rows.is_some() || cols.is_some() {
        let tables: Vec<Handle> = {
            let d = s.doc()?;
            hs.iter().copied().filter(|h| matches!(d.entity(*h).map(|e| &e.kind), Some(EntityKind::Table(_)))).collect()
        };
        for h in &tables {
            super::super::table::resize(s, *h, rows, cols)?;
        }
        if !tables.is_empty() {
            used.extend(rows.map(|_| "rows"));
            used.extend(cols.map(|_| "columns"));
        }
    }
    let ignored: Vec<&str> = p
        .as_object()
        .map(|o| o.keys().map(String::as_str).filter(|k| !matches!(*k, "handles" | "handle") && !used.contains(k)).collect())
        .unwrap_or_default();
    Ok(left_out.result(hs.len(), &ignored))
}

/// A multileader's text: its contents (#1081) and height.
fn mleader<'c>(m: &mut cadcraft_doc::MLeader, c: &'c Call<'_>, used: &mut Used<'c>) {
    if let Some(st) = &c.mleader_style {
        m.style.clone_from(st);
        used.insert("mleaderStyle");
    }
    // None takes the leader lines away; Straight or Spline on a multileader without any gives it
    // one, down and to the left of the landing (it can then be moved with its grips).
    if str_param(c.p, "leaderType").is_some_and(|v| v.trim().eq_ignore_ascii_case("none")) {
        m.leaders.clear();
        m.roots.clear();
        used.insert("leaderType");
    } else if let Some(kind) = leader_type(c) {
        if m.leaders.is_empty() {
            let reach = [m.dogleg * 2.0, m.arrow_size * 4.0, m.text.as_ref().map_or(0.0, |t| t.height * 3.0)].into_iter().fold(1e-3, f64::max);
            m.leaders.push(vec![Vec3::new(m.landing.x - reach, m.landing.y - reach, m.landing.z)]);
        }
        m.spline = kind;
        used.insert("leaderType");
    }
    if let Some(x) = c.num("arrowheadSize").filter(|x| *x >= 0.0 && *x < 1e12) {
        m.arrow_size = x;
        used.insert("arrowheadSize");
    }
    if let Some(x) = c.num("landingDistance").filter(|x| *x >= 0.0 && *x < 1e12) {
        m.dogleg = x;
        used.insert("landingDistance");
    }
    // Horizontal landing off: no dogleg. On: the style's landing distance when there was none.
    if let Some(on) = c.p.get("horizontalLanding").and_then(Value::as_bool) {
        if !on {
            m.dogleg = 0.0;
        } else if m.dogleg <= 0.0 {
            m.dogleg = c.mleader_doglegs.iter().find(|(n, _)| n.eq_ignore_ascii_case(&m.style)).map_or(0.36, |(_, d)| *d);
        }
        used.insert("horizontalLanding");
    }
    // Landing X / Y: the landing moves with its text and block content; the leader points stay.
    let (x, y) = (c.num("landingX"), c.num("landingY"));
    if x.is_some() || y.is_some() {
        let at = m.landing.xy();
        let d = Vec2::new(x.unwrap_or(at.x), y.unwrap_or(at.y)) - at;
        m.landing.x += d.x;
        m.landing.y += d.y;
        if let Some(t) = &mut m.text {
            t.insert.x += d.x;
            t.insert.y += d.y;
        }
        if let Some(b) = &mut m.block {
            let mut k = EntityKind::Insert(b.clone());
            k.transform(&cadcraft_geom::Mat3::translate(d));
            if let EntityKind::Insert(moved) = k {
                *b = moved;
            }
        }
        used.extend(x.map(|_| "landingX"));
        used.extend(y.map(|_| "landingY"));
    }
    // The text: as an MTEXT's (contents, style, justification, height, rotation, spacing, width).
    if let Some(t) = &mut m.text {
        mtext(t, c, used);
    }
    // Block content: another block, its scale and rotation (about the point it is placed by).
    if let Some(b) = &mut m.block {
        if let Some(name) = &c.source_block {
            b.block.clone_from(name);
            used.insert("sourceBlock");
        }
        if let Some(x) = c.num("blockScale").filter(|x| *x > 0.0 && *x < 1e12) {
            scale_insert(b, x);
            used.insert("blockScale");
        }
        if let Some(x) = c.num("blockRotation") {
            rotate_insert(b, x);
            used.insert("blockRotation");
        }
    }
}

/// A Leader type of Straight (`false`) or Spline (`true`).
fn leader_type(c: &Call<'_>) -> Option<bool> {
    match str_param(c.p, "leaderType")?.trim().to_ascii_lowercase().as_str() {
        "straight" | "line" => Some(false),
        "spline" | "curve" => Some(true),
        _ => None,
    }
}

/// A LEADER's dimension style, arrowhead, path type and vertices.
fn leader<'c>(l: &mut cadcraft_doc::Leader, c: &'c Call<'_>, used: &mut Used<'c>) {
    if let Some(st) = &c.dim_style {
        l.style.clone_from(st);
        used.insert("dimStyle");
    }
    if let Some(on) = c.p.get("arrow").and_then(Value::as_bool) {
        l.arrow = on;
        used.insert("arrow");
    }
    if let Some(kind) = leader_type(c) {
        l.spline = kind;
        used.insert("leaderType");
    }
    let (x, y) = (c.num("vertexX"), c.num("vertexY"));
    if (x.is_some() || y.is_some())
        && let Some(v) = vertex_index(c).and_then(|i| l.vertices.get_mut(i))
    {
        if let Some(x) = x {
            v.x = x;
            used.insert("vertexX");
        }
        if let Some(y) = y {
            v.y = y;
            used.insert("vertexY");
        }
        used.insert("vertex");
    }
}

/// A spline's Closed and its vertices: fit points when it has them (the spline is fitted again
/// through them, as SPLINEDIT does), else control vertices.
fn spline(sp: &mut cadcraft_geom::Spline, c: &Call<'_>, used: &mut Used<'_>) {
    let fitted = !sp.fit.is_empty();
    if let Some(closed) = c.p.get("closed").and_then(Value::as_bool)
        && fitted
    {
        *sp = sp.refit(&sp.fit.clone(), closed);
        used.insert("closed");
    }
    let (x, y) = (c.num("vertexX"), c.num("vertexY"));
    if x.is_none() && y.is_none() {
        return;
    }
    let Some(i) = vertex_index(c) else { return };
    let points = if fitted { &mut sp.fit } else { &mut sp.control };
    let Some(v) = points.get_mut(i) else { return };
    if let Some(x) = x {
        v.x = x;
        used.insert("vertexX");
    }
    if let Some(y) = y {
        v.y = y;
        used.insert("vertexY");
    }
    used.insert("vertex");
    if fitted {
        *sp = sp.refit(&sp.fit.clone(), sp.closed);
    }
}

/// A ray's or construction line's Basepoint and Second point (the direction is kept unit length).
fn ray(r: &mut cadcraft_doc::RayLine, c: &Call<'_>, used: &mut Used<'_>) {
    let second = r.base.xy() + r.dir.xy();
    set_coords(&mut r.base, c, ["basePointX", "basePointY", "basePointZ"], used);
    let to = Vec2::new(c.num("secondPointX").unwrap_or(second.x), c.num("secondPointY").unwrap_or(second.y));
    let moved_second = c.num("secondPointX").is_some() || c.num("secondPointY").is_some();
    // A moved basepoint keeps the direction; a moved second point turns it.
    if moved_second {
        let d = to - r.base.xy();
        if d.len() > 1e-12 {
            let u = d.normalized();
            r.dir = Vec3::new(u.x, u.y, 0.0);
            used.extend(["secondPointX", "secondPointY"].into_iter().filter(|k| c.num(k).is_some()));
        }
    }
}

/// Vertex X / Vertex Y of point `vertex` (1 for the first) among `pts`: the index moved.
fn move_vertex(pts: &mut [Vec2], c: &Call<'_>, used: &mut Used<'_>) -> Option<usize> {
    let (x, y) = (c.num("vertexX"), c.num("vertexY"));
    if x.is_none() && y.is_none() {
        return None;
    }
    let i = vertex_index(c)?;
    let v = pts.get_mut(i)?;
    if let Some(x) = x {
        v.x = x;
        used.insert("vertexX");
    }
    if let Some(y) = y {
        v.y = y;
        used.insert("vertexY");
    }
    used.insert("vertex");
    Some(i)
}

/// A table's style and its overall width and height (the columns and rows keep their
/// proportions).
fn table(t: &mut cadcraft_doc::Table, c: &Call<'_>, used: &mut Used<'_>) {
    if let Some(st) = &c.table_style {
        t.style.clone_from(st);
        used.insert("tableStyle");
    }
    for (key, sizes) in [("tableWidth", &mut t.col_widths), ("tableHeight", &mut t.row_heights)] {
        let total: f64 = sizes.iter().sum();
        if let Some(x) = c.num(key).filter(|x| *x > 0.0 && *x < 1e12)
            && total > 0.0
        {
            sizes.iter_mut().for_each(|w| *w *= x / total);
            used.insert(key);
        }
    }
}

/// A layout viewport's centre and size on the sheet, its scale (Custom scale: sheet units per
/// drawing unit, as the view's height is worked out), twist, On and Display locked.
fn viewport(v: &mut cadcraft_doc::Viewport, c: &Call<'_>, used: &mut Used<'_>) {
    set_coords(&mut v.center, c, ["centerX", "centerY", "centerZ"], used);
    let scale = if v.view_height > 0.0 { v.height / v.view_height } else { 1.0 };
    for (key, slot) in [("width", &mut v.width), ("height", &mut v.height)] {
        if let Some(x) = c.num(key).filter(|x| *x > 0.0 && *x < 1e12) {
            *slot = x;
            used.insert(key);
        }
    }
    // A new height keeps the scale: the view shows more, as AutoCAD's does.
    let mut scale_to = if c.p.get("height").is_some() { Some(scale) } else { None };
    for key in ["customScale", "standardScale"] {
        if let Some(x) = c.num(key).filter(|x| *x > 0.0 && *x < 1e12) {
            scale_to = Some(x);
            used.insert(key);
        }
    }
    if let Some(sc) = scale_to {
        v.view_height = v.height / sc;
    }
    // The model point at the viewport's centre.
    for (key, slot) in [("viewCenterX", &mut v.view_center.x), ("viewCenterY", &mut v.view_center.y)] {
        if let Some(x) = c.num(key).filter(|x| x.abs() < 1e15) {
            *slot = x;
            used.insert(key);
        }
    }
    if let Some(x) = c.num("twistAngle") {
        v.twist = x.to_radians();
        used.insert("twistAngle");
    }
    for (key, slot) in [("on", &mut v.on), ("locked", &mut v.locked)] {
        if let Some(b) = c.p.get(key).and_then(Value::as_bool) {
            *slot = b;
            used.insert(key);
        }
    }
}

/// A raster image's size, rotation, display and adjustments.
fn image(im: &mut cadcraft_doc::Image, c: &Call<'_>, used: &mut Used<'_>) {
    if let Some(w) = c.num("imageWidth").filter(|x| *x > 0.0 && *x < 1e12)
        && im.size.x > 0.0
        && im.u.xy().len() > 0.0
    {
        let k = w / (im.u.xy().len() * im.size.x);
        im.u = Vec3::new(im.u.x * k, im.u.y * k, im.u.z * k);
        used.insert("imageWidth");
    }
    if let Some(h) = c.num("imageHeight").filter(|x| *x > 0.0 && *x < 1e12)
        && im.size.y > 0.0
        && im.v.xy().len() > 0.0
    {
        let k = h / (im.v.xy().len() * im.size.y);
        im.v = Vec3::new(im.v.x * k, im.v.y * k, im.v.z * k);
        used.insert("imageHeight");
    }
    if let Some(deg) = c.num("rotation") {
        let turn = deg.to_radians() - im.u.y.atan2(im.u.x);
        for q in [&mut im.u, &mut im.v] {
            let r = q.xy().rotate_about(Vec2::new(0.0, 0.0), turn);
            q.x = r.x;
            q.y = r.y;
        }
        used.insert("rotation");
    }
    if let Some(on) = c.p.get("showImage").and_then(Value::as_bool) {
        im.display = if on { im.display | 1 } else { im.display & !1 };
        used.insert("showImage");
    }
    if let Some(on) = c.p.get("clipping").and_then(Value::as_bool)
        && !im.clip.is_empty()
    {
        im.clipping = on;
        used.insert("clipping");
    }
    for (key, slot) in [("brightness", &mut im.brightness), ("contrast", &mut im.contrast), ("fade", &mut im.fade)] {
        if let Some(x) = c.num(key).filter(|x| (0.0..=100.0).contains(x)) {
            *slot = x.round() as u8;
            used.insert(key);
        }
    }
}

/// A helix's centre, radii, height, turns and twist.
fn helix(hx: &mut cadcraft_doc::Helix, c: &Call<'_>, used: &mut Used<'_>) {
    set_coords(&mut hx.center, c, ["centerX", "centerY", "centerZ"], used);
    for (key, slot) in [("baseRadius", &mut hx.base_radius), ("topRadius", &mut hx.top_radius)] {
        if let Some(x) = c.num(key).filter(|x| *x >= 0.0 && *x < 1e12) {
            *slot = x;
            used.insert(key);
        }
    }
    if let Some(x) = c.num("helixHeight").filter(|x| x.abs() < 1e12) {
        hx.height = x;
        used.insert("helixHeight");
    }
    if let Some(x) = c.num("turns").filter(|x| *x > 0.0 && *x <= cadcraft_doc::MAX_HELIX_TURNS) {
        hx.turns = x;
        used.insert("turns");
    }
    if let Some(ccw) = c.p.get("ccw").and_then(Value::as_bool) {
        hx.ccw = ccw;
        used.insert("ccw");
    }
}

/// An attribute definition's tag, prompt and modes.
fn attdef(a: &mut cadcraft_doc::Attrib, c: &Call<'_>, used: &mut Used<'_>) {
    if let Some(tag) = str_param(c.p, "tag").map(str::trim).filter(|t| !t.is_empty() && !t.contains(' ')) {
        a.tag = tag.to_ascii_uppercase();
        used.insert("tag");
    }
    if let Some(v) = str_param(c.p, "prompt") {
        a.prompt = v.to_string();
        used.insert("prompt");
    }
    for key in ["invisible", "constant", "verify", "preset", "lockPosition"] {
        let Some(b) = c.p.get(key).and_then(Value::as_bool) else { continue };
        match key {
            "invisible" => a.invisible = b,
            "constant" => a.constant = b,
            "verify" => a.modes.verify = b,
            "preset" => a.modes.preset = b,
            _ => a.modes.lock_position = b,
        }
        used.insert(key);
    }
}

/// The palette's `vertex` (1 for the first) as an index.
fn vertex_index(c: &Call<'_>) -> Option<usize> {
    c.p.get("vertex").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).and_then(|n| n.checked_sub(1))
}

/// The block named `n` for a block reference's Name row: one the drawing defines, and not one
/// that contains the block being edited in the block editor (it would contain itself).
fn block_to_use(s: &Session, n: &str) -> Result<String> {
    let d = s.doc()?;
    let name = d.block(n.trim()).map(|b| b.name.clone()).ok_or_else(|| bad("properties.set", format!("block `{}` not found", n.trim())))?;
    if name.starts_with('*') {
        return Err(bad("properties.set", format!("`{name}` is not a block that can be inserted")));
    }
    if let Some(edited) = s.state()?.block_edit.as_ref().map(|b| b.name.clone()) {
        let inner: Vec<Entity> = d.block(&name).map(|b| b.entities.iter().map(|e| (**e).clone()).collect()).unwrap_or_default();
        if name.eq_ignore_ascii_case(&edited) || crate::cmd::blocks::references_block(d, &inner, &edited) {
            return Err(bad("properties.set", format!("block `{name}` contains `{edited}`, which is being edited")));
        }
    }
    Ok(name)
}

/// The properties every object has: annotative, layer, color, linetype, lineweight, linetype
/// scale, transparency, thickness and visibility.
fn common<'c>(e: &mut Entity, c: &'c Call<'_>, used: &mut Used<'c>) {
    let p = c.p;
    // Annotative: Yes supports the current annotation scale; No drops every scale.
    if let Some(a) = p.get("annotative").and_then(Value::as_bool)
        && cadcraft_doc::can_be_annotative(&e.kind)
    {
        cadcraft_doc::set_annotative(e, a, &c.anno_scale);
        if let EntityKind::Dimension(dm) = &mut e.kind {
            dm.block = None;
        }
        used.insert("annotative");
    }
    if let Some(l) = str_param(p, "layer") {
        e.common.layer = l.to_string();
        used.insert("layer");
    }
    if let Some(color) = c.color {
        e.common.color = color;
        used.insert("color");
    }
    if let Some(lt) = &c.linetype {
        e.common.linetype.clone_from(lt);
        used.insert("linetype");
    }
    if let Some(w) = c.lineweight {
        e.common.lineweight = w;
        used.insert("lineweight");
    }
    if let Some(x) = p.get("ltscale").and_then(Value::as_f64).filter(|x| *x > 0.0 && x.is_finite()) {
        e.common.ltscale = x;
        used.insert("ltscale");
    }
    if let Some(t) = c.transparency {
        e.common.transparency = t;
        used.insert("transparency");
    }
    if let Some(th) = c.thickness {
        e.common.thickness = th;
        used.insert("thickness");
    }
    if let Some(v) = p.get("visible").and_then(Value::as_bool) {
        e.common.visible = v;
        used.insert("visible");
    }
}

fn line(l: &mut Line, c: &Call<'_>, used: &mut Used<'_>) {
    if let Some(v) = c.p.get("start") {
        set_xy(&mut l.a, v);
        used.insert("start");
    }
    if let Some(v) = c.p.get("end") {
        set_xy(&mut l.b, v);
        used.insert("end");
    }
    // One coordinate at a time, the other kept (the palette's Start X … End Y rows).
    set_coords(&mut l.a, c, ["startX", "startY", "startZ"], used);
    set_coords(&mut l.b, c, ["endX", "endY", "endZ"], used);
    // Length / angle keep the start point and move the end point.
    let (a, b) = (l.a.xy(), l.b.xy());
    let length = c.num("length").filter(|x| *x > 0.0 && *x < 1e15);
    let len = length.unwrap_or_else(|| a.dist(b));
    let ang = c.num("angle").map(f64::to_radians).unwrap_or_else(|| a.angle_to(b));
    if length.is_some() || c.num("angle").is_some() {
        let e = Vec2::polar(a, len, ang);
        if e.is_finite() {
            l.b.x = e.x;
            l.b.y = e.y;
            if length.is_some() {
                used.insert("length");
            }
            if c.num("angle").is_some() {
                used.insert("angle");
            }
        }
    }
}

fn circle(ci: &mut Circle, c: &Call<'_>, used: &mut Used<'_>) {
    if let Some(v) = c.p.get("center") {
        set_xy(&mut ci.center, v);
        used.insert("center");
    }
    set_coords(&mut ci.center, c, ["centerX", "centerY", "centerZ"], used);
    if let Some(r) = c.num("radius").filter(|r| *r > 0.0) {
        ci.radius = r;
        used.insert("radius");
    }
    if let Some(dm) = c.num("diameter").filter(|r| *r > 0.0) {
        ci.radius = dm / 2.0;
        used.insert("diameter");
    }
    if let Some(cf) = c.num("circumference").filter(|x| *x > 0.0) {
        ci.radius = cf / cadcraft_geom::TAU;
        used.insert("circumference");
    }
    if let Some(a) = c.num("area").filter(|x| *x > 0.0) {
        ci.radius = (a / cadcraft_geom::PI).sqrt();
        used.insert("area");
    }
}

fn arc(a: &mut Arc, c: &Call<'_>, used: &mut Used<'_>) {
    if let Some(v) = c.p.get("center") {
        set_xy(&mut a.center, v);
        used.insert("center");
    }
    set_coords(&mut a.center, c, ["centerX", "centerY", "centerZ"], used);
    if let Some(r) = c.num("radius").filter(|r| *r > 0.0) {
        a.radius = r;
        used.insert("radius");
    }
    if let Some(x) = c.num("startAngle") {
        a.start = cadcraft_geom::norm_angle(x.to_radians());
        used.insert("startAngle");
    }
    if let Some(x) = c.num("endAngle") {
        a.end = cadcraft_geom::norm_angle(x.to_radians());
        used.insert("endAngle");
    }
}

/// TEXT's contents, style, size, angles and justification.
fn text(t: &mut Text, c: &Call<'_>, h: Handle, used: &mut Used<'_>) {
    let p = c.p;
    if let Some(v) = str_param(p, "text") {
        t.value = v.to_string();
        used.insert("text");
    }
    if let Some(st) = &c.text_style {
        t.style.clone_from(st);
        used.insert("style");
    }
    if let Some(x) = c.num("height").filter(|x| *x > 0.0) {
        t.height = x;
        used.insert("height");
    }
    if let Some(x) = c.num("rotation") {
        t.rotation = x.to_radians();
        // Aligned and fit text run along their baseline's two ends: it turns too.
        if matches!(t.halign, HAlign::Aligned | HAlign::Fit)
            && let Some(end) = t.align_pt
        {
            let e = Vec2::polar(t.insert.xy(), t.insert.xy().dist(end.xy()), t.rotation);
            t.align_pt = Some(Vec3::new(e.x, e.y, end.z));
        }
        used.insert("rotation");
    }
    if let Some(x) = c.num("widthFactor").filter(|x| *x > 0.0) {
        t.width_factor = x;
        used.insert("widthFactor");
    }
    if let Some(x) = c.num("oblique").filter(|x| x.abs() <= 85.0) {
        t.oblique = x.to_radians();
        used.insert("oblique");
    }
    if let Some((ha, va)) = str_param(p, "justify").and_then(crate::cmd::draw::justify) {
        set_justify(t, ha, va, c.prep.ends.get(&h).copied());
        used.insert("justify");
    }
}

/// Where TEXT is: its position (the point it's placed by), and an aligned or fit text's second
/// point.
fn text_position(t: &mut Text, c: &Call<'_>, used: &mut Used<'_>) {
    // The position is the point the text is placed by: moving it moves the text.
    if let Some(to) = c.p.get("position").and_then(point_value) {
        shift(t, to - t.justify_point());
        used.insert("position");
    }
    let (x, y) = (c.num("positionX"), c.num("positionY"));
    if x.is_some() || y.is_some() {
        let at = t.justify_point();
        shift(t, Vec2::new(x.unwrap_or(at.x), y.unwrap_or(at.y)) - at);
        used.extend(["positionX", "positionY"].into_iter().filter(|k| c.num(k).is_some()));
    }
    if let Some(z) = c.num("positionZ") {
        t.insert.z = z;
        if let Some(a) = &mut t.align_pt {
            a.z = z;
        }
        used.insert("positionZ");
    }
    // Aligned and fit text: the second point alone (the text refits between them).
    if matches!(t.halign, HAlign::Aligned | HAlign::Fit)
        && let Some(a) = &mut t.align_pt
    {
        if let Some(x) = c.num("alignmentX") {
            a.x = x;
            used.insert("alignmentX");
        }
        if let Some(y) = c.num("alignmentY") {
            a.y = y;
            used.insert("alignmentY");
        }
    }
}

fn mtext(t: &mut MText, c: &Call<'_>, used: &mut Used<'_>) {
    let p = c.p;
    if let Some(v) = str_param(p, "text") {
        t.contents = v.replace('\n', "\\P");
        used.insert("text");
    }
    if let Some(st) = &c.text_style {
        t.style.clone_from(st);
        used.insert("style");
    }
    if let Some(x) = c.num("height").filter(|x| *x > 0.0) {
        t.height = x;
        used.insert("height");
    }
    if let Some(x) = c.num("width").filter(|x| *x >= 0.0) {
        t.width = x;
        used.insert("width");
    }
    if let Some(x) = c.num("rotation") {
        t.rotation = x.to_radians();
        used.insert("rotation");
    }
    // The attachment point stays where it is; the text moves around it.
    if let Some(n) = str_param(p, "justify").and_then(crate::cmd::mtext_opts::attach_code) {
        t.attach = n;
        used.insert("justify");
    }
    mtext_spacing(t, c, used);
    if let Some(to) = p.get("position").and_then(point_value) {
        t.insert.x = to.x;
        t.insert.y = to.y;
        used.insert("position");
    }
    for (k, slot) in [("positionX", &mut t.insert.x), ("positionY", &mut t.insert.y), ("positionZ", &mut t.insert.z)] {
        if let Some(v) = c.num(k) {
            *slot = v;
            used.insert(k);
        }
    }
}

/// MTEXT's line spacing: a factor, a distance, or its style.
fn mtext_spacing(t: &mut MText, c: &Call<'_>, used: &mut Used<'_>) {
    // MTEXT's Line spacing option takes factors from 0.25 to 4.
    let factor = |f: f64| f.is_finite() && (0.25 - 1e-9..=4.0 + 1e-9).contains(&f);
    if let Some(x) = c.num("lineSpacing").filter(|x| factor(*x)) {
        t.line_spacing = x;
        used.insert("lineSpacing");
    }
    if let Some(f) = c.num("lineSpacingDistance").map(|x| x / (t.height * LINE_PITCH)).filter(|f| factor(*f)) {
        t.line_spacing = f;
        used.insert("lineSpacingDistance");
    }
    // "atLeast", "At least", "exactly"…
    let spacing = str_param(c.p, "lineSpacingStyle").map(|v| v.chars().filter(char::is_ascii_alphabetic).collect::<String>().to_ascii_lowercase());
    if let Some(exact) = match spacing.as_deref() {
        Some("atleast") => Some(false),
        Some("exactly") => Some(true),
        _ => None,
    } {
        t.line_spacing_exact = exact;
        used.insert("lineSpacingStyle");
    }
}

/// The palette's Vertex X / Vertex Y: `vertex` (1 for the first) names the vertex moved.
fn polyline_vertex(pl: &mut cadcraft_doc::LwPolyline, c: &Call<'_>, used: &mut Used<'_>) {
    let (x, y) = (c.num("vertexX"), c.num("vertexY"));
    if x.is_none() && y.is_none() {
        return;
    }
    let Some(v) = vertex_index(c).and_then(|i| pl.vertices.get_mut(i)) else { return };
    if let Some(x) = x {
        v.p.x = x;
        used.insert("vertexX");
    }
    if let Some(y) = y {
        v.p.y = y;
        used.insert("vertexY");
    }
    used.insert("vertex");
}

/// An ellipse's centre, radii and radius ratio, as AutoCAD's palette edits them: the major
/// axis keeps its direction.
fn ellipse(el: &mut cadcraft_doc::Ellipse, c: &Call<'_>, used: &mut Used<'_>) {
    set_coords(&mut el.center, c, ["centerX", "centerY", "centerZ"], used);
    let major = el.major.xy().len();
    if let Some(r) = c.num("majorRadius").filter(|r| *r > 0.0 && *r < 1e15)
        && major > 0.0
    {
        let minor = major * el.ratio;
        el.major = Vec3::new(el.major.x * r / major, el.major.y * r / major, el.major.z);
        // The minor radius stays, capped so the major axis stays the longer one.
        el.ratio = (minor / r).clamp(1e-6, 1.0);
        used.insert("majorRadius");
    }
    let major = el.major.xy().len();
    if let Some(r) = c.num("minorRadius").filter(|r| *r > 0.0)
        && major > 0.0
        && r <= major
    {
        el.ratio = r / major;
        used.insert("minorRadius");
    }
    if let Some(k) = c.num("ratio").filter(|k| *k > 0.0 && *k <= 1.0) {
        el.ratio = k;
        used.insert("ratio");
    }
}

/// Turn a block reference to `deg` degrees: the attached text turns with it, around its
/// insertion point (as ROTATE does).
fn rotate_insert(i: &mut Insert, deg: f64) {
    let turn = deg.to_radians() - i.rotation;
    i.rotation = deg.to_radians();
    let base = i.insert.xy();
    for a in &mut i.attribs {
        let t = &mut a.text;
        for q in std::iter::once(&mut t.insert).chain(t.align_pt.as_mut()) {
            let r = q.xy().rotate_about(base, turn);
            q.x = r.x;
            q.y = r.y;
        }
        t.rotation = cadcraft_geom::norm_angle(t.rotation + turn);
        if let Some(ml) = &mut a.multiline {
            let r = ml.mtext.insert.xy().rotate_about(base, turn);
            ml.mtext.insert.x = r.x;
            ml.mtext.insert.y = r.y;
            ml.mtext.rotation = cadcraft_geom::norm_angle(ml.mtext.rotation + turn);
        }
    }
}

/// Scale a block reference to `x` on every axis (not 0). A new positive scale carries the
/// attached attribute text with it, like SCALE about the insertion point.
fn scale_insert(i: &mut Insert, x: f64) {
    if x > 0.0 && i.scale.x > 0.0 {
        let m = cadcraft_geom::Mat3::scale_about(i.insert.xy(), x / i.scale.x);
        for a in &mut i.attribs {
            let mut k = EntityKind::Text(a.text.clone());
            k.transform(&m);
            if let EntityKind::Text(t) = k {
                a.text = t;
            }
            a.transform_multiline(&m);
        }
    }
    i.scale = Vec3::new(x, x, x);
}

fn insert(i: &mut Insert, c: &Call<'_>, used: &mut Used<'_>) {
    // Name: the reference shows another block; its attributes stay as they are.
    if let Some(b) = &c.block {
        i.block.clone_from(b);
        used.insert("name");
    }
    if let Some(x) = c.num("rotation") {
        rotate_insert(i, x);
        used.insert("rotation");
    }
    if let Some(x) = c.num("scale").filter(|x| *x != 0.0) {
        scale_insert(i, x);
        used.insert("scale");
    }
    // Scale X / Y / Z one at a time: the attached text stretches with the reference along the
    // block's own axes, about its insertion point.
    let factors = [("scaleX", i.scale.x), ("scaleY", i.scale.y), ("scaleZ", i.scale.z)].map(|(k, old)| (k, old, c.num(k).filter(|v| *v != 0.0 && v.is_finite())));
    if factors.iter().any(|(_, _, v)| v.is_some()) {
        let f = |n: usize| factors[n].2.map_or(1.0, |v| if factors[n].1 != 0.0 { v / factors[n].1 } else { 1.0 });
        let base = i.insert.xy();
        let m = cadcraft_geom::Mat3::rotate_about(base, i.rotation)
            .then_before(cadcraft_geom::Mat3::translate(base))
            .then_before(cadcraft_geom::Mat3::scale(f(0), f(1)))
            .then_before(cadcraft_geom::Mat3::translate(-base))
            .then_before(cadcraft_geom::Mat3::rotate_about(base, -i.rotation));
        for a in &mut i.attribs {
            let mut k = EntityKind::Text(a.text.clone());
            k.transform(&m);
            if let EntityKind::Text(t) = k {
                a.text = t;
            }
            a.transform_multiline(&m);
        }
        for (n, (k, _, v)) in factors.iter().enumerate() {
            if let Some(v) = v {
                match n {
                    0 => i.scale.x = *v,
                    1 => i.scale.y = *v,
                    _ => i.scale.z = *v,
                }
                used.insert(*k);
            }
        }
    }
}

fn dimension<'c>(dm: &mut Dimension, c: &'c Call<'_>, h: Handle, used: &mut Used<'c>) {
    let p = c.p;
    let before = dm.clone();
    if let Some(v) = str_param(p, "textOverride") {
        dm.text = v.to_string();
        used.insert("textOverride");
    }
    if let Some(st) = &c.dim_style {
        dm.style.clone_from(st);
        used.insert("dimStyle");
    }
    // Overrides: clear first, then set (as DIMOVERRIDE does).
    if p.get("clearOverrides").and_then(Value::as_bool) == Some(true) {
        dm.overrides.clear();
        used.insert("clearOverrides");
    }
    if let Some(names) = p.get("clear").and_then(Value::as_array) {
        // Prefix and suffix rows reset DIMPOST (DIMAPOST), the variable they're halves of.
        let field = |n: &str| match n {
            "prefix" | "suffix" => Some("post"),
            "altPrefix" | "altSuffix" => Some("altPost"),
            n => DimStyle::field_name(n),
        };
        for f in names.iter().filter_map(Value::as_str).filter_map(field) {
            dm.overrides.retain(|k, _| DimStyle::field_name(k) != Some(f));
        }
        used.insert("clear");
    }
    for (f, v) in &c.dim_vars.fields {
        set_override(dm, f, v.clone());
    }
    used.extend(c.dim_vars.keys.iter().map(String::as_str));
    if let Some(x) = c.num("textRotation") {
        dm.text_rotation = x.to_radians();
        used.insert("textRotation");
    }
    let (x, y) = (c.num("textPositionX"), c.num("textPositionY"));
    if x.is_some() || y.is_some() {
        let at = c.prep.text_pos.get(&h).copied().unwrap_or_else(|| dm.text_mid.xy());
        dm.text_mid.x = x.unwrap_or(at.x);
        dm.text_mid.y = y.unwrap_or(at.y);
        dm.user_text_pos = true;
        used.extend(["textPositionX", "textPositionY"].into_iter().filter(|k| c.num(k).is_some()));
    }
    dimension_posts(dm, c, used);
    // The geometry block read from a file no longer matches: draw and save it anew.
    if *dm != before {
        dm.block = None;
    }
}

/// A dimension's prefix and suffix edits, which go into the DIMPOST and DIMAPOST templates it
/// draws with after the call's other edits (its style, cleared and new overrides).
fn dimension_posts(dm: &mut Dimension, c: &Call<'_>, used: &mut Used<'_>) {
    let Some(styles) = &c.prep.posts else { return };
    let (post, alt) = styles.get(&dm.style.to_ascii_lowercase()).cloned().unwrap_or_default();
    let st = DimStyle { post, alt_post: alt, ..DimStyle::default() }.with_overrides(&dm.overrides);
    for (field, template, keys) in [("post", &st.post, ["prefix", "suffix"]), ("altPost", &st.alt_post, ["altPrefix", "altSuffix"])] {
        let (pre, suf) = (str_param(c.p, keys[0]), str_param(c.p, keys[1]));
        if pre.is_some() || suf.is_some() {
            let (pre0, suf0) = split_post(template);
            set_override(dm, field, json!(join_post(pre.unwrap_or(&pre0), suf.unwrap_or(&suf0))));
            used.extend(keys.into_iter().filter(|k| str_param(c.p, k).is_some()));
        }
    }
}

fn hatch(ha: &mut Hatch, c: &Call<'_>, used: &mut Used<'_>) {
    // HATCHEDIT's pattern edit (a blank name changes nothing, so it's ignored).
    if let Some(v) = str_param(c.p, "pattern")
        && crate::cmd::hatch::set_pattern(ha, v)
    {
        used.insert("pattern");
    }
    if let Some(x) = c.num("scale").filter(|x| *x > 0.0) {
        ha.scale = x;
        used.insert("scale");
    }
    if let Some(x) = c.num("angle") {
        ha.angle = x.to_radians();
        used.insert("angle");
    }
    for (k, x) in [("originX", true), ("originY", false)] {
        if let Some(v) = c.num(k) {
            if x {
                ha.origin.x = v;
            } else {
                ha.origin.y = v;
            }
            used.insert(k);
        }
    }
    if let Some(z) = c.num("elevation") {
        ha.elevation = z;
        used.insert("elevation");
    }
    // Island detection: Normal (0), Outer (1) or Ignore (2).
    if let Some(n) = c.p.get("islandStyle").and_then(Value::as_u64).filter(|n| *n <= 2) {
        ha.style = n as u8;
        used.insert("islandStyle");
    }
    // A hatch can lose its association with its boundary here, not gain one.
    if c.p.get("associative").and_then(Value::as_bool) == Some(false) {
        ha.associative = false;
        used.insert("associative");
    }
    // The background colour behind a pattern: a colour, or "None".
    if let Some(v) = c.p.get("background") {
        if v.as_str().is_some_and(|t| t.trim().eq_ignore_ascii_case("none")) {
            ha.background = None;
            used.insert("background");
        } else if let Some(col) = super::parse_color(v) {
            ha.background = Some(col);
            used.insert("background");
        }
    }
    if let Some(g) = &mut ha.gradient {
        for (k, first) in [("gradientColor1", true), ("gradientColor2", false)] {
            if let Some(col) = c.p.get(k).and_then(super::parse_color) {
                if first {
                    g.color1 = col;
                } else {
                    g.color2 = col;
                }
                used.insert(k);
            }
        }
        if let Some(x) = c.num("gradientAngle") {
            g.angle = x.to_radians();
            used.insert("gradientAngle");
        }
        if let Some(on) = c.p.get("centered").and_then(Value::as_bool) {
            g.centered = on;
            used.insert("centered");
        }
    }
}
