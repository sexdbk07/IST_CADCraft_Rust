//! LEADER at the command line, as AutoCAD 2024 runs it (accoreconsole, synthetic drawings): the
//! points, Format and Undo, then annotation text, no annotation, or a block.
//!
//! The leader takes a hook line, a horizontal last segment DIMASZ long, when its last segment is
//! straight and more than 15° off horizontal and text follows it; the text sits DIMGAP past the
//! leader's end, above it (DIMTAD on) or centred on it (DIMTAD 0), on the side the leader runs to.
//! All sizes are scaled by DIMSCALE. The text and the leader are separate objects here: the
//! drawing model has no link from a leader to its annotation.

use super::common::style;
use super::{Accept, EntityKind, Handle, Input, Interactive, MText, Prompt, Result, Session, Step, Vec2, v3};
use crate::cmd::curves::KW;

/// Where LEADER is in its prompts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Ask {
    #[default]
    Points,
    Format,
    FirstLine,
    NextLine,
    Option,
    /// Copy: the text or multiline text to copy.
    Copy,
    BlockName,
    BlockPoint,
    BlockX,
    BlockY,
    BlockRotation,
}

#[derive(Default)]
pub(super) struct LeaderM {
    ask: Ask,
    pts: Vec<Vec2>,
    spline: bool,
    no_arrow: bool,
    lines: Vec<String>,
    block: String,
    block_at: Vec2,
    block_scale: Vec2,
}

/// What follows the leader.
enum Annotation {
    /// Lines of text, wrapped at the width when it isn't 0.
    Text(Vec<String>, f64),
    /// A copy of a text or multiline text: its contents, height, width and style.
    Copy(MText),
    None,
    Block {
        name: String,
        at: Vec2,
        scale: Vec2,
        rotation: f64,
    },
}

impl Interactive for LeaderM {
    fn snap_objects(&self, _s: &Session) -> Vec<cadcraft_doc::EntityKind> {
        crate::cmd::helpers::picked_path(&self.pts, false)
    }
    fn name(&self) -> &'static str {
        "LEADER"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        let last = self.pts.last().copied();
        match self.ask {
            Ask::Points => match self.pts.len() {
                0 => Prompt::new("Specify leader start point", Accept::POINT),
                1 => Prompt::new("Specify next point", Accept::POINT).base_opt(last),
                _ => Prompt::new("Specify next point", Accept::POINT).kw(&["Annotation", "Format", "Undo"]).default("Annotation").base_opt(last),
            },
            Ask::Format => Prompt::new("Enter leader format option", KW).kw(&["Spline", "STraight", "Arrow", "None"]).default("Exit"),
            // "or <options>": the default is the options, not a keyword list.
            Ask::FirstLine => Prompt::new("Enter first line of annotation text or", Accept::TEXT).default("options"),
            Ask::NextLine => Prompt::new("Enter next line of annotation text", Accept::TEXT),
            Ask::Copy => Prompt::new("Select an object to copy", Accept::SELECT),
            Ask::Option => Prompt::new("Enter an annotation option", KW).kw(&["Tolerance", "Copy", "Block", "None", "Mtext"]).default("Mtext"),
            Ask::BlockName => Prompt::new("Enter block name", Accept::TEXT).kw(&["?"]),
            Ask::BlockPoint => Prompt::new("Specify insertion point", Accept::POINT).kw(&["Basepoint", "Scale", "X", "Y", "Z", "Rotate"]),
            Ask::BlockX => Prompt::new("Enter X scale factor, specify opposite corner", Accept::NUMBER).kw(&["Corner", "XYZ"]).default("1"),
            Ask::BlockY => Prompt::new("Enter Y scale factor", Accept::NUMBER).default("use X scale factor"),
            Ask::BlockRotation => Prompt::new("Specify rotation angle", Accept::NUMBER).default("0"),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        match self.ask {
            Ask::Points => match i {
                Input::Point(p) => self.pts.push(p),
                // Enter after one point: no leader.
                Input::Enter if self.pts.len() < 2 => return Ok(Step::Done),
                Input::Enter => self.ask = Ask::FirstLine,
                Input::Keyword(k) => match k.as_str() {
                    "Annotation" => self.ask = Ask::FirstLine,
                    "Format" => self.ask = Ask::Format,
                    _ => {
                        self.pts.pop();
                    }
                },
                _ => {}
            },
            Ask::Format => {
                // Enter, or Exit typed, changes nothing; either way back to the points.
                if let Input::Keyword(k) = &i {
                    match k.as_str() {
                        "Spline" => self.spline = true,
                        "STraight" => self.spline = false,
                        "Arrow" => self.no_arrow = false,
                        _ => self.no_arrow = true,
                    }
                }
                self.ask = Ask::Points;
            }
            Ask::FirstLine | Ask::NextLine => match i {
                Input::Text(t) if !t.is_empty() => {
                    self.lines.push(t);
                    self.ask = Ask::NextLine;
                }
                _ if self.ask == Ask::NextLine => {
                    let lines = std::mem::take(&mut self.lines);
                    return self.finish(s, Annotation::Text(lines, 0.0));
                }
                _ => self.ask = Ask::Option,
            },
            Ask::Option => match &i {
                Input::Keyword(k) if k == "None" => return self.finish(s, Annotation::None),
                Input::Keyword(k) if k == "Block" => self.ask = Ask::BlockName,
                Input::Keyword(k) if k == "Copy" => self.ask = Ask::Copy,
                Input::Text(_) => s.echo("Invalid option keyword."),
                // Mtext (the default) and Tolerance open an editor or a dialog in AutoCAD; at the
                // command line, as in accoreconsole, they come back to the first line.
                _ => self.ask = Ask::FirstLine,
            },
            Ask::Copy => {
                let picked = match &i {
                    Input::Pick(hs) => hs.first().copied(),
                    Input::Point(p) => crate::select::pick(s.doc()?, &s.state()?.edit_space(), *p, s.settings.pickbox.max(1.0) * s.pixel_size()),
                    _ => None,
                };
                let text = picked.and_then(|h| s.doc().ok()?.entity(h).cloned()).and_then(|e| match &e.kind {
                    EntityKind::Text(t) => Some(MText {
                        insert: t.insert,
                        height: t.height,
                        width: 0.0,
                        attach: 4,
                        rotation: 0.0,
                        style: t.style.clone(),
                        contents: t.value.clone(),
                        line_spacing: 1.0,
                        line_spacing_exact: false,
                        columns: None,
                    }),
                    EntityKind::MText(m) => Some(m.clone()),
                    _ => None,
                });
                match text {
                    Some(m) => return self.finish(s, Annotation::Copy(m)),
                    None if picked.is_some() => s.echo("The object is not text."),
                    None => {}
                }
            }
            Ask::BlockName => {
                let name = match i {
                    Input::Text(t) => t.trim().to_string(),
                    Input::Keyword(k) => k,
                    _ => return Ok(Step::Continue),
                };
                if name == "?" {
                    let names: Vec<String> = s.doc()?.blocks.values().filter(|b| !b.anonymous).map(|b| b.name.clone()).collect();
                    s.echo(format!("Defined blocks: {}", if names.is_empty() { "(none)".into() } else { names.join(", ") }));
                } else if s.doc()?.block(&name).is_none() {
                    s.echo(format!("Block \"{name}\" not found."));
                } else {
                    self.block = name;
                    self.ask = Ask::BlockPoint;
                }
            }
            Ask::BlockPoint => match i {
                Input::Point(p) => {
                    self.block_at = p;
                    self.ask = Ask::BlockX;
                }
                Input::Keyword(_) => s.echo("This option is not available here yet."),
                _ => {}
            },
            Ask::BlockX => match scale(&i) {
                Some(x) => {
                    self.block_scale = Vec2::new(x, x);
                    self.ask = Ask::BlockY;
                }
                None => s.echo("Requires a nonzero number."),
            },
            Ask::BlockY => {
                match scale(&i) {
                    Some(y) if !matches!(i, Input::Enter) => self.block_scale.y = y,
                    Some(_) => {}
                    None => {
                        s.echo("Requires a nonzero number.");
                        return Ok(Step::Continue);
                    }
                }
                self.ask = Ask::BlockRotation;
            }
            Ask::BlockRotation => {
                let rotation = match &i {
                    Input::Enter => 0.0,
                    Input::Text(t) => match s.angle_settings().direction(t) {
                        Some(a) => a,
                        None => {
                            s.echo("Requires a valid angle.");
                            return Ok(Step::Continue);
                        }
                    },
                    _ => return Ok(Step::Continue),
                };
                let a = Annotation::Block { name: self.block.clone(), at: self.block_at, scale: self.block_scale, rotation };
                return self.finish(s, a);
            }
        }
        Ok(Step::Continue)
    }
}

/// A scale factor typed, or 1 for Enter; `None` for zero or anything that isn't a number.
fn scale(i: &Input) -> Option<f64> {
    match i {
        Input::Enter => Some(1.0),
        Input::Text(t) => t.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v != 0.0),
        _ => None,
    }
}

impl LeaderM {
    fn finish(&mut self, s: &mut Session, ann: Annotation) -> Result<Step> {
        let pts = std::mem::take(&mut self.pts);
        add_leader(s, &pts, self.spline, !self.no_arrow, ann)?;
        Ok(Step::Done)
    }
}

/// The dimension settings LEADER draws with, from the current dimension style and DIMSCALE.
struct Sizes {
    arrow: f64,
    gap: f64,
    text: f64,
    above: bool,
    text_style: String,
}

fn sizes(s: &Session) -> Sizes {
    // The current style with the drawing's DIM* overrides (what SETVAR DIMTXT… sets).
    let st = s.doc().ok().and_then(|d| d.dim_style(&style(s)).map(|st| st.with_overrides(&d.dim_overrides()))).unwrap_or_default();
    let k = if st.scale > 0.0 { st.scale } else { 1.0 };
    let text_style = if st.text_style.is_empty() { "Standard".to_string() } else { st.text_style.clone() };
    Sizes { arrow: st.arrow_size * k, gap: st.text_gap.abs() * k, text: st.text_height * k, above: st.text_above != 0, text_style }
}

/// LEADER's JSON form: a straight leader with an arrow through `pts`, and `text` (lines split at
/// `\n`) placed as the command line places it. The handles of the leader and its text.
pub(super) fn json_leader(s: &mut Session, pts: &[Vec2], text: Option<&str>) -> Result<Vec<Handle>> {
    let ann = match text {
        Some(t) if !t.is_empty() => Annotation::Text(t.split('\n').map(str::to_string).collect(), 0.0),
        _ => Annotation::None,
    };
    add_leader(s, pts, false, true, ann)
}

/// Draw the leader through `pts` and its annotation, as AutoCAD 2024 places them; their handles.
fn add_leader(s: &mut Session, pts: &[Vec2], spline: bool, arrow: bool, ann: Annotation) -> Result<Vec<Handle>> {
    let (Some(&end), Some(&before)) = (pts.last(), pts.len().checked_sub(2).and_then(|i| pts.get(i))) else { return Ok(Vec::new()) };
    let z = sizes(s);
    // The side the leader runs to: right unless its last segment runs left.
    let dir = if end.x < before.x { -1.0 } else { 1.0 };
    let mut vertices = pts.to_vec();
    if let Annotation::Text(..) | Annotation::Copy(_) = ann {
        let d = end - before;
        // A copied text is centred on its line, and with DIMTAD on that line is above the leader:
        // the leader ends half the text height lower.
        if let (Annotation::Copy(_), true, Some(last)) = (&ann, z.above, vertices.last_mut()) {
            last.y -= z.text / 2.0;
        }
        let end = vertices.last().copied().unwrap_or(end);
        // More than 15° off horizontal: a hook line DIMASZ long into the end.
        if !spline && d.y.abs() > d.x.abs() * 15f64.to_radians().tan() {
            let at = vertices.len() - 1;
            vertices.insert(at, Vec2::new(end.x - dir * z.arrow, end.y));
        }
    }
    let leader = s.add_entity(EntityKind::Leader(cadcraft_doc::Leader {
        vertices: vertices.iter().map(|p| v3(*p)).collect(),
        arrow,
        spline,
        style: style(s),
    }))?;
    let annotation = match ann {
        Annotation::Text(lines, width) => {
            let (attach, lift) = match (z.above, dir > 0.0) {
                (true, true) => (7, z.gap),
                (true, false) => (9, z.gap),
                (false, true) => (4, 0.0),
                (false, false) => (6, 0.0),
            };
            Some(s.add_entity(EntityKind::MText(MText {
                insert: v3(end + Vec2::new(dir * z.gap, lift)),
                height: z.text,
                width: if width.is_finite() && width > 0.0 { width } else { 0.0 },
                attach,
                rotation: 0.0,
                style: z.text_style,
                contents: lines.join("\\P"),
                line_spacing: 1.0,
                line_spacing_exact: false,
                columns: None,
            }))?)
        }
        Annotation::Copy(m) => {
            let lift = if z.above { z.gap } else { 0.0 };
            let attach = if dir > 0.0 { 4 } else { 6 };
            Some(s.add_entity(EntityKind::MText(MText { insert: v3(end + Vec2::new(dir * z.gap, lift)), attach, rotation: 0.0, ..m }))?)
        }
        Annotation::Block { name, at, scale, rotation } => {
            match crate::cmd::blocks::insert_with(s, &name, at, scale, rotation, None, &serde_json::Map::new()) {
                Ok(h) => Some(h),
                Err(e) => {
                    s.doc_mut()?.remove_entity(leader);
                    return Err(e);
                }
            }
        }
        Annotation::None => None,
    };
    Ok(std::iter::once(leader).chain(annotation).collect())
}

// ---------------- QLEADER ----------------

/// Where QLEADER is in its prompts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum QAsk {
    #[default]
    First,
    Next,
    SetType,
    SetPoints,
    Width,
    FirstLine,
    NextLine,
    Copy,
    BlockName,
    Tolerance,
}

/// QLEADER: a leader through up to the Settings' number of points, then what Settings names: text
/// (with a width), a copy of a text, a feature control frame, a block, or nothing. The Settings
/// dialog is asked for here on the command line: the annotation type, then the most points.
#[derive(Default)]
pub(super) struct QLeaderM {
    ask: QAsk,
    pts: Vec<Vec2>,
    width: f64,
    lines: Vec<String>,
    /// The frame's prompts once the leader is drawn (Tolerance).
    tolerance: Option<crate::cmd::tolerance::ToleranceM>,
}

const QTYPES: &[&str] = &["Mtext", "Copy", "Tolerance", "Block", "None"];

fn qleader_points(s: &Session) -> usize {
    usize::from(s.settings.qleader_points.max(2))
}

impl QLeaderM {
    /// The leader is complete: on to what follows it.
    fn after_points(&mut self, s: &mut Session) -> Result<Step> {
        let kind = s.settings.qleader_annotation.clone();
        match kind.as_str() {
            "none" => self.finish(s, Annotation::None),
            "copy" => {
                self.ask = QAsk::Copy;
                Ok(Step::Continue)
            }
            "block" => {
                self.ask = QAsk::BlockName;
                Ok(Step::Continue)
            }
            "tolerance" => {
                let pts = std::mem::take(&mut self.pts);
                let (Some(&end), Some(&before)) = (pts.last(), pts.len().checked_sub(2).and_then(|i| pts.get(i))) else { return Ok(Step::Cancel) };
                add_leader(s, &pts, false, true, Annotation::None)?;
                self.tolerance = Some(crate::cmd::tolerance::ToleranceM::for_leader(s, end, end.x < before.x));
                self.ask = QAsk::Tolerance;
                Ok(Step::Continue)
            }
            _ => {
                self.ask = QAsk::Width;
                Ok(Step::Continue)
            }
        }
    }
    fn finish(&mut self, s: &mut Session, ann: Annotation) -> Result<Step> {
        let pts = std::mem::take(&mut self.pts);
        add_leader(s, &pts, false, true, ann)?;
        Ok(Step::Done)
    }
}

impl Interactive for QLeaderM {
    fn snap_objects(&self, _s: &Session) -> Vec<cadcraft_doc::EntityKind> {
        crate::cmd::helpers::picked_path(&self.pts, false)
    }
    fn name(&self) -> &'static str {
        "QLEADER"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        let last = self.pts.last().copied();
        match self.ask {
            QAsk::First => Prompt::new("Specify first leader point, or", Accept::POINT).kw(&["Settings"]).default("Settings"),
            QAsk::Next => Prompt::new("Specify next point", Accept::POINT).base_opt(last),
            QAsk::SetType => {
                let cur = s.settings.qleader_annotation.as_str();
                let def = QTYPES.iter().find(|k| k.eq_ignore_ascii_case(cur)).copied().unwrap_or("Mtext");
                Prompt::new("Enter annotation type", KW).kw(QTYPES).default(def)
            }
            QAsk::SetPoints => Prompt::new("Enter maximum number of leader points", Accept::NUMBER).default(qleader_points(s).to_string()),
            QAsk::Width => Prompt::new("Specify text width", Accept::NUMBER).default("0"),
            QAsk::FirstLine => Prompt::new("Enter first line of annotation text", Accept::TEXT).default("Mtext"),
            QAsk::NextLine => Prompt::new("Enter next line of annotation text", Accept::TEXT),
            QAsk::Copy => Prompt::new("Select an object to copy", Accept::SELECT),
            QAsk::BlockName => Prompt::new("Enter block name", Accept::TEXT),
            QAsk::Tolerance => self.tolerance.as_ref().map_or_else(|| Prompt::new("", Accept::TEXT), |t| t.prompt(s)),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        match self.ask {
            QAsk::First => match i {
                Input::Point(p) => {
                    self.pts.push(p);
                    self.ask = QAsk::Next;
                }
                Input::Enter | Input::Keyword(_) => self.ask = QAsk::SetType,
                _ => {}
            },
            QAsk::Next => match i {
                Input::Point(p) => {
                    self.pts.push(p);
                    if self.pts.len() >= qleader_points(s) {
                        return self.after_points(s);
                    }
                }
                Input::Enter if self.pts.len() >= 2 => return self.after_points(s),
                Input::Enter => return Ok(Step::Cancel),
                _ => {}
            },
            QAsk::SetType => {
                match &i {
                    Input::Keyword(k) | Input::Text(k) => match QTYPES.iter().find(|q| q.eq_ignore_ascii_case(k.trim())) {
                        Some(q) => s.settings.qleader_annotation = q.to_ascii_lowercase(),
                        None => {
                            s.echo("Invalid option keyword.");
                            return Ok(Step::Continue);
                        }
                    },
                    Input::Enter => {}
                    _ => return Ok(Step::Continue),
                }
                self.ask = QAsk::SetPoints;
            }
            QAsk::SetPoints => {
                match &i {
                    Input::Enter => {}
                    Input::Text(t) => match t.trim().parse::<u32>() {
                        Ok(n) if (2..=64).contains(&n) => s.settings.qleader_points = u8::try_from(n).unwrap_or(64),
                        _ => {
                            s.echo("Requires an integer between 2 and 64.");
                            return Ok(Step::Continue);
                        }
                    },
                    _ => return Ok(Step::Continue),
                }
                self.ask = QAsk::First;
            }
            QAsk::Width => {
                match &i {
                    Input::Enter => self.width = 0.0,
                    Input::Text(t) => match t.trim().parse::<f64>() {
                        Ok(w) if w.is_finite() && w >= 0.0 => self.width = w,
                        _ => {
                            s.echo("Requires a distance of 0 or more.");
                            return Ok(Step::Continue);
                        }
                    },
                    Input::Point(p) => self.width = self.pts.last().map_or(0.0, |l| l.dist(*p)),
                    _ => return Ok(Step::Continue),
                }
                self.ask = QAsk::FirstLine;
            }
            QAsk::FirstLine | QAsk::NextLine => match i {
                Input::Text(t) if !t.is_empty() => {
                    self.lines.push(t);
                    self.ask = QAsk::NextLine;
                }
                _ if self.ask == QAsk::NextLine => {
                    let lines = std::mem::take(&mut self.lines);
                    let w = self.width;
                    return self.finish(s, Annotation::Text(lines, w));
                }
                // Enter at the first line opens the text editor in AutoCAD; here there is no text.
                _ => return self.finish(s, Annotation::None),
            },
            QAsk::Copy => {
                let picked = match &i {
                    Input::Pick(hs) => hs.first().copied(),
                    Input::Point(p) => crate::select::pick(s.doc()?, &s.state()?.edit_space(), *p, s.settings.pickbox.max(1.0) * s.pixel_size()),
                    _ => None,
                };
                let text = picked.and_then(|h| s.doc().ok()?.entity(h).cloned()).and_then(|e| match &e.kind {
                    EntityKind::Text(t) => Some(MText {
                        insert: t.insert,
                        height: t.height,
                        width: 0.0,
                        attach: 4,
                        rotation: 0.0,
                        style: t.style.clone(),
                        contents: t.value.clone(),
                        line_spacing: 1.0,
                        line_spacing_exact: false,
                        columns: None,
                    }),
                    EntityKind::MText(m) => Some(m.clone()),
                    _ => None,
                });
                match text {
                    Some(m) => return self.finish(s, Annotation::Copy(m)),
                    None if picked.is_some() => s.echo("The object is not text."),
                    None => {}
                }
            }
            QAsk::BlockName => {
                let name = match i {
                    Input::Text(t) => t.trim().to_string(),
                    Input::Enter => return Ok(Step::Cancel),
                    _ => return Ok(Step::Continue),
                };
                if s.doc()?.block(&name).is_none() {
                    s.echo(format!("Block \"{name}\" not found."));
                    return Ok(Step::Continue);
                }
                let at = self.pts.last().copied().unwrap_or_default();
                return self.finish(s, Annotation::Block { name, at, scale: Vec2::new(1.0, 1.0), rotation: 0.0 });
            }
            QAsk::Tolerance => {
                let Some(t) = &mut self.tolerance else { return Ok(Step::Cancel) };
                return t.input(s, i);
            }
        }
        Ok(Step::Continue)
    }
}

/// QLEADER's JSON form: the leader through `pts`, then `annotation` (`mtext` with `text` and
/// `width`, `tolerance` with TOLERANCE's fields under `tolerance`, `block` with `block`, or
/// `none`). The handles made.
pub(super) fn json_qleader(s: &mut Session, pts: &[Vec2], p: &serde_json::Value) -> Result<Vec<Handle>> {
    use crate::cmd::{bad, str_param};
    let kind = str_param(p, "annotation").unwrap_or("mtext").trim().to_ascii_lowercase();
    let (Some(&end), Some(&before)) = (pts.last(), pts.len().checked_sub(2).and_then(|i| pts.get(i))) else {
        return Err(bad("qleader", "need 2+ points"));
    };
    match kind.as_str() {
        "mtext" => {
            let lines: Vec<String> = str_param(p, "text").unwrap_or("").split('\n').filter(|l| !l.is_empty()).map(str::to_string).collect();
            let width = p.get("width").and_then(serde_json::Value::as_f64).unwrap_or(0.0);
            if !(width.is_finite() && width >= 0.0) {
                return Err(bad("qleader", "`width` is a distance of 0 or more"));
            }
            let ann = if lines.is_empty() { Annotation::None } else { Annotation::Text(lines, width) };
            add_leader(s, pts, false, true, ann)
        }
        "none" => add_leader(s, pts, false, true, Annotation::None),
        "block" => {
            let name = str_param(p, "block").ok_or_else(|| bad("qleader", "`block` (a block name) is required"))?.to_string();
            add_leader(s, pts, false, true, Annotation::Block { name, at: end, scale: Vec2::new(1.0, 1.0), rotation: 0.0 })
        }
        "tolerance" => {
            let fields = p.get("tolerance").cloned().unwrap_or_else(|| serde_json::json!({}));
            // A refused frame takes its leader away again: nothing is left behind.
            let mut out = add_leader(s, pts, false, true, Annotation::None)?;
            match crate::cmd::tolerance::add_at_leader(s, &fields, end, end.x < before.x) {
                Ok(h) => out.push(h),
                Err(e) => {
                    for h in out {
                        s.doc_mut()?.remove_entity(h);
                    }
                    return Err(e);
                }
            }
            Ok(out)
        }
        other => Err(bad("qleader", format!("`annotation` is mtext, tolerance, block or none, got {other}"))),
    }
}
