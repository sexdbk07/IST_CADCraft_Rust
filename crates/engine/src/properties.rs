//! What the Properties palette shows for a selection: groups of rows, each with the
//! `properties.set` key that changes it, the value the objects share (or *VARIES*), how the
//! value reads in the drawing's units, and whether it can be edited. `properties.describe`
//! returns the same description, so the palette, Quick Properties and agents read one list.
//!
//! Text, MText and Dimension have their own groups; lines, circles, arcs, polylines, points,
//! ellipses, block references and hatches have AutoCAD's Geometry (and Pattern or Misc) rows;
//! leaders and multileaders have their Lines & Arrows or Leaders, Text and Misc rows. Dimension rows are the dimension style variables,
//! valued as the dimension draws them (its style with its overrides); setting one stores a
//! per-dimension override, as AutoCAD's Properties palette does (DIMOVERRIDE).

use std::collections::HashSet;

use cadcraft_doc::{DimKind, DimStyle, Dimension, Drawing, Entity, EntityKind, HAlign, Handle, Lineweight, MText, Text, Transparency, VAlign};
use serde::Serialize;
use serde_json::{Value, json};

use crate::units;

/// What a row shows when the described objects don't share a value.
pub const VARIES: &str = "*VARIES*";

/// MTEXT line pitch per unit of text height at line spacing factor 1 (the layout's 5/3 in
/// `cadcraft_fonts`): Line space distance = factor × text height × `LINE_PITCH`.
pub const LINE_PITCH: f64 = 5.0 / 3.0;

/// Above this many dimensions, their measurement and text position aren't worked out (each
/// needs the dimension's geometry); the rows show *VARIES*.
const GEOMETRY_CAP: usize = 256;

/// The Properties of a selection.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Description {
    /// The object types selected and how many of each, in the order first selected.
    pub types: Vec<TypeCount>,
    /// The type the description is limited to; `None`: every selected object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<&'static str>,
    /// How many objects the rows describe.
    pub count: usize,
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TypeCount {
    #[serde(rename = "type")]
    pub name: &'static str,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub name: &'static str,
    pub rows: Vec<Row>,
}

/// One property of the described objects.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// The `properties.set` key that changes it.
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// The value every described object has; `null` when they differ.
    pub value: Value,
    pub varies: bool,
    /// The value as shown: lengths in the drawing's units (LUNITS/LUPREC), angles in its angle
    /// units (AUNITS/AUPREC), choices by their label; *VARIES* when the objects differ.
    pub display: String,
    pub editable: bool,
    /// Why the row can't be edited, or what decides its value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Dimension rows: a described dimension overrides its style here.
    #[serde(skip_serializing_if = "is_false")]
    pub overridden: bool,
    /// The values a choice or style row can take.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
    /// One of the rows Quick Properties shows.
    #[serde(skip_serializing_if = "is_false")]
    pub quick: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Row {
    fn quick(mut self) -> Self {
        self.quick = true;
        self
    }
    fn read_only(mut self) -> Self {
        self.editable = false;
        self
    }
    fn overridden_if(mut self, overridden: bool) -> Self {
        self.overridden = overridden;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

impl Choice {
    fn new(value: Value, label: impl Into<String>) -> Self {
        Choice { value, label: label.into() }
    }
}

/// How a row's value is entered and shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// One line of text.
    Text,
    /// MTEXT contents, inline formatting codes included.
    Contents,
    /// A plain number (factors, scales).
    Number,
    /// A length in drawing units.
    Distance,
    /// An angle in degrees.
    Angle,
    /// A direction (a text's rotation): `value` is in degrees counterclockwise from +X, as
    /// `properties.set` takes it; `display` shows it as the drawing measures directions, from
    /// ANGBASE in the ANGDIR sense (#1275).
    Direction,
    Bool,
    /// One of `options`.
    Choice,
    Color,
    Layer,
    Linetype,
    Lineweight,
    Transparency,
    TextStyle,
    DimStyle,
}

/// A transparency as `properties.set` takes it: "ByLayer", "ByBlock" or a percentage.
pub fn transparency_value(t: Transparency) -> Value {
    match t {
        Transparency::Percent(p) => json!(p),
        other => json!(other.name()),
    }
}

/// The Properties of the objects `handles` (model space and layouts), limited to the objects
/// of type `filter` (a name from [`Description::types`]) when it names one. Handles that don't
/// name an object are left out.
pub fn describe(d: &Drawing, handles: &[Handle], filter: Option<&str>) -> Description {
    let mut seen = HashSet::new();
    let all: Vec<&Entity> = handles.iter().filter(|h| seen.insert(**h)).filter_map(|h| d.entity(*h).map(|e| &**e)).collect();
    let mut types: Vec<TypeCount> = Vec::new();
    for e in &all {
        let name = e.kind.type_name();
        match types.iter_mut().find(|t| t.name == name) {
            Some(t) => t.count += 1,
            None => types.push(TypeCount { name, count: 1 }),
        }
    }
    let filter = filter.and_then(|f| types.iter().find(|t| t.name.eq_ignore_ascii_case(f.trim())).map(|t| t.name));
    let ents: Vec<&Entity> = all.into_iter().filter(|e| filter.is_none_or(|f| e.kind.type_name() == f)).collect();
    let c = Ctx::new(d);
    let mut groups = Vec::new();
    if !ents.is_empty() {
        groups.push(general(&c, &ents));
        let texts: Vec<&Text> = ents.iter().filter_map(|e| if let EntityKind::Text(t) = &e.kind { Some(t) } else { None }).collect();
        let mtexts: Vec<&MText> = ents.iter().filter_map(|e| if let EntityKind::MText(t) = &e.kind { Some(t) } else { None }).collect();
        let dims: Vec<&Dimension> = ents.iter().filter_map(|e| if let EntityKind::Dimension(t) = &e.kind { Some(t) } else { None }).collect();
        // Type groups only when every described object is of that type (AutoCAD shows the
        // common properties of a mixed selection).
        if texts.len() == ents.len() {
            groups.extend(text_groups(&c, &ents, &texts));
        } else if mtexts.len() == ents.len() {
            groups.extend(mtext_groups(&c, &ents, &mtexts));
        } else if dims.len() == ents.len() {
            groups.extend(dimension_groups(&c, &ents, &dims));
        } else {
            groups.extend(shape_groups(&c, &ents));
        }
    }
    Description { types, filter, count: ents.len(), groups }
}

/// Unit settings and the drawing, for formatting rows.
struct Ctx<'a> {
    d: &'a Drawing,
    lunits: i64,
    luprec: i64,
    aunits: i64,
    auprec: i64,
    angles: units::AngleSettings,
}

impl<'a> Ctx<'a> {
    fn new(d: &'a Drawing) -> Self {
        let h = &d.header;
        Ctx {
            d,
            lunits: h.i64("LUNITS", 2),
            luprec: h.i64("LUPREC", 4),
            aunits: h.i64("AUNITS", 0),
            auprec: h.i64("AUPREC", 0),
            angles: units::AngleSettings::from_header(h),
        }
    }

    fn distance(&self, v: f64) -> String {
        units::format_distance(v, self.lunits, self.luprec)
    }

    /// `deg` in the drawing's angle units.
    fn angle(&self, deg: f64) -> String {
        units::format_angle(deg.to_radians(), self.aunits, self.auprec)
    }

    fn show(&self, kind: Kind, v: &Value, options: &[Choice]) -> String {
        match kind {
            Kind::Distance => v.as_f64().map(|x| self.distance(x)).unwrap_or_default(),
            Kind::Number => v.as_f64().map(|x| format!("{x:.4}")).unwrap_or_default(),
            Kind::Angle => v.as_f64().map(|x| self.angle(x)).unwrap_or_default(),
            Kind::Direction => v.as_f64().map(|x| self.angle(self.angles.shown(x.to_radians()).to_degrees())).unwrap_or_default(),
            Kind::Bool => (if v.as_bool() == Some(true) { "Yes" } else { "No" }).to_string(),
            Kind::Choice => options.iter().find(|o| o.value == *v).map(|o| o.label.clone()).unwrap_or_else(|| plain(v)),
            _ => plain(v),
        }
    }

    /// A row valued by `values` (one per described object).
    fn row(&self, key: &'static str, label: &'static str, kind: Kind, values: impl IntoIterator<Item = Value>) -> Row {
        self.choice(key, label, kind, Vec::new(), values)
    }

    /// A row with options (a choice, or a style picked from the drawing's styles).
    fn choice(&self, key: &'static str, label: &'static str, kind: Kind, options: Vec<Choice>, values: impl IntoIterator<Item = Value>) -> Row {
        let mut it = values.into_iter();
        let first = it.next().unwrap_or(Value::Null);
        let varies = it.any(|v| !same(&v, &first));
        let (value, display) = if varies { (Value::Null, VARIES.to_string()) } else { (first.clone(), self.show(kind, &first, &options)) };
        Row { key, label, kind, value, varies, display, editable: true, note: None, overridden: false, options, quick: false }
    }

    fn text_styles(&self) -> Vec<Choice> {
        self.d.text_styles.iter().map(|t| Choice::new(json!(t.name), t.name.clone())).collect()
    }

    /// The blocks a reference can show: the drawing's named blocks, not layouts or anonymous ones.
    fn insertable_blocks(&self) -> Vec<Choice> {
        let mut names: Vec<&String> = self.d.blocks.keys().filter(|n| !n.starts_with('*')).collect();
        names.sort_by_key(|n| n.to_ascii_lowercase());
        names.into_iter().map(|n| Choice::new(json!(n), n.clone())).collect()
    }

    fn mleader_styles(&self) -> Vec<Choice> {
        self.d.mleader_styles.iter().map(|t| Choice::new(json!(t.name), t.name.clone())).collect()
    }

    fn dim_styles(&self) -> Vec<Choice> {
        self.d.dim_styles.iter().map(|t| Choice::new(json!(t.name), t.name.clone())).collect()
    }
}

/// A value as plain text: strings as they are, numbers and booleans as JSON writes them.
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn general(c: &Ctx, ents: &[&Entity]) -> Group {
    let rows = vec![
        c.row("color", "Color", Kind::Color, ents.iter().map(|e| json!(e.common.color.name()))),
        c.row("layer", "Layer", Kind::Layer, ents.iter().map(|e| json!(e.common.layer))).quick(),
        c.row("linetype", "Linetype", Kind::Linetype, ents.iter().map(|e| json!(e.common.linetype))),
        c.row("ltscale", "Linetype scale", Kind::Number, ents.iter().map(|e| json!(e.common.ltscale))),
        c.row("lineweight", "Lineweight", Kind::Lineweight, ents.iter().map(|e| json!(e.common.lineweight.name()))),
        c.row("transparency", "Transparency", Kind::Transparency, ents.iter().map(|e| transparency_value(e.common.transparency))),
    ];
    Group { name: "General", rows }
}

fn annotative(c: &Ctx, ents: &[&Entity]) -> Row {
    c.row("annotative", "Annotative", Kind::Bool, ents.iter().map(|e| json!(cadcraft_doc::is_annotative(e)))).quick()
}

/// TEXT justifications as `properties.set` takes them, with their labels.
pub const TEXT_JUSTIFY: &[(&str, &str)] = &[
    ("Left", "Left"),
    ("Center", "Center"),
    ("Right", "Right"),
    ("Align", "Align"),
    ("Middle", "Middle"),
    ("Fit", "Fit"),
    ("TL", "Top left"),
    ("TC", "Top center"),
    ("TR", "Top right"),
    ("ML", "Middle left"),
    ("MC", "Middle center"),
    ("MR", "Middle right"),
    ("BL", "Bottom left"),
    ("BC", "Bottom center"),
    ("BR", "Bottom right"),
];

/// MTEXT attachments 1–9 as `properties.set` takes them, with their labels.
pub const MTEXT_JUSTIFY: &[(&str, &str)] = &[
    ("TL", "Top left"),
    ("TC", "Top center"),
    ("TR", "Top right"),
    ("ML", "Middle left"),
    ("MC", "Middle center"),
    ("MR", "Middle right"),
    ("BL", "Bottom left"),
    ("BC", "Bottom center"),
    ("BR", "Bottom right"),
];

fn options(list: &[(&str, &str)]) -> Vec<Choice> {
    list.iter().map(|(v, l)| Choice::new(json!(v), *l)).collect()
}

/// The justification code of a TEXT (one of [`TEXT_JUSTIFY`]).
pub fn text_justify(t: &Text) -> &'static str {
    match (t.halign, t.valign) {
        (HAlign::Aligned, _) => "Align",
        (HAlign::Fit, _) => "Fit",
        (HAlign::Middle, _) => "Middle",
        (HAlign::Left, VAlign::Baseline) => "Left",
        (HAlign::Center, VAlign::Baseline) => "Center",
        (HAlign::Right, VAlign::Baseline) => "Right",
        (HAlign::Left, VAlign::Top) => "TL",
        (HAlign::Center, VAlign::Top) => "TC",
        (HAlign::Right, VAlign::Top) => "TR",
        (HAlign::Left, VAlign::Middle) => "ML",
        (HAlign::Center, VAlign::Middle) => "MC",
        (HAlign::Right, VAlign::Middle) => "MR",
        (HAlign::Left, VAlign::Bottom) => "BL",
        (HAlign::Center, VAlign::Bottom) => "BC",
        (HAlign::Right, VAlign::Bottom) => "BR",
    }
}

/// The justification code of an MTEXT attachment (1–9; anything else reads as top left).
pub fn mtext_justify(attach: u8) -> &'static str {
    MTEXT_JUSTIFY.get(usize::from(attach.max(1)) - 1).map_or("TL", |(code, _)| *code)
}

fn text_groups(c: &Ctx, ents: &[&Entity], texts: &[&Text]) -> Vec<Group> {
    let mut text = vec![
        c.row("text", "Contents", Kind::Text, texts.iter().map(|t| json!(t.value))).quick(),
        c.choice("style", "Style", Kind::TextStyle, c.text_styles(), texts.iter().map(|t| json!(t.style))).quick(),
        annotative(c, ents),
        c.choice("justify", "Justification", Kind::Choice, options(TEXT_JUSTIFY), texts.iter().map(|t| json!(text_justify(t)))).quick(),
        c.row("height", "Height", Kind::Distance, texts.iter().map(|t| json!(t.height))).quick(),
        c.row("rotation", "Rotation", Kind::Direction, texts.iter().map(|t| json!(t.rotation.to_degrees()))).quick(),
        c.row("widthFactor", "Width factor", Kind::Number, texts.iter().map(|t| json!(t.width_factor))),
        c.row("oblique", "Obliquing", Kind::Angle, texts.iter().map(|t| json!(t.oblique.to_degrees()))),
    ];
    // Aligned and fit text sit between two points: the second is the text alignment point.
    let second: Option<Vec<cadcraft_geom::Vec3>> =
        texts.iter().map(|t| if matches!(t.halign, HAlign::Aligned | HAlign::Fit) { t.align_pt } else { None }).collect();
    if let Some(pts) = second {
        text.push(c.row("alignmentX", "Text alignment X", Kind::Distance, pts.iter().map(|p| json!(p.x))));
        text.push(c.row("alignmentY", "Text alignment Y", Kind::Distance, pts.iter().map(|p| json!(p.y))));
    }
    // The position is the point the text is placed by (see `Text::justify_point`).
    let geometry = vec![
        c.row("positionX", "Position X", Kind::Distance, texts.iter().map(|t| json!(t.justify_point().x))),
        c.row("positionY", "Position Y", Kind::Distance, texts.iter().map(|t| json!(t.justify_point().y))),
        c.row("positionZ", "Position Z", Kind::Distance, texts.iter().map(|t| json!(t.insert.z))),
    ];
    vec![Group { name: "Text", rows: text }, Group { name: "Geometry", rows: geometry }]
}

fn mtext_groups(c: &Ctx, ents: &[&Entity], mts: &[&MText]) -> Vec<Group> {
    let spacing = vec![Choice::new(json!("atLeast"), "At least"), Choice::new(json!("exactly"), "Exactly")];
    let columns = |t: &MText| match &t.columns {
        None => "None".to_string(),
        Some(col) => match col.kind {
            cadcraft_doc::MTextColumnType::Static => format!("Static ({})", col.count.max(1)),
            cadcraft_doc::MTextColumnType::Dynamic => "Dynamic".to_string(),
        },
    };
    let text = vec![
        c.row("text", "Contents", Kind::Contents, mts.iter().map(|t| json!(t.contents))).quick(),
        c.choice("style", "Style", Kind::TextStyle, c.text_styles(), mts.iter().map(|t| json!(t.style))).quick(),
        annotative(c, ents),
        c.choice("justify", "Justification", Kind::Choice, options(MTEXT_JUSTIFY), mts.iter().map(|t| json!(mtext_justify(t.attach)))).quick(),
        c.row("height", "Text height", Kind::Distance, mts.iter().map(|t| json!(t.height))).quick(),
        c.row("rotation", "Rotation", Kind::Direction, mts.iter().map(|t| json!(t.rotation.to_degrees()))).quick(),
        c.row("lineSpacing", "Line space factor", Kind::Number, mts.iter().map(|t| json!(t.line_spacing))),
        c.row("lineSpacingDistance", "Line space distance", Kind::Distance, mts.iter().map(|t| json!(t.line_spacing * t.height * LINE_PITCH))),
        c.choice(
            "lineSpacingStyle",
            "Line space style",
            Kind::Choice,
            spacing,
            mts.iter().map(|t| json!(if t.line_spacing_exact { "exactly" } else { "atLeast" })),
        ),
        c.row("width", "Defined width", Kind::Distance, mts.iter().map(|t| json!(t.width))),
        c.row("columns", "Columns", Kind::Text, mts.iter().map(|t| json!(columns(t)))).read_only(),
    ];
    let geometry = vec![
        c.row("positionX", "Position X", Kind::Distance, mts.iter().map(|t| json!(t.insert.x))),
        c.row("positionY", "Position Y", Kind::Distance, mts.iter().map(|t| json!(t.insert.y))),
        c.row("positionZ", "Position Z", Kind::Distance, mts.iter().map(|t| json!(t.insert.z))),
    ];
    vec![Group { name: "Text", rows: text }, Group { name: "Geometry", rows: geometry }]
}

/// How a dimension style variable is entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimPropKind {
    Distance,
    Number,
    /// Degrees.
    Angle,
    Bool,
    /// Numbers with labels.
    Choice(&'static [(i64, &'static str)]),
    /// Decimal places 0–8.
    Precision,
    Color,
    TextStyle,
    /// A linetype name; "" (and "ByBlock") is ByBlock.
    Linetype,
    /// Hundredths of a millimetre, or -1 ByLayer, -2 ByBlock, -3 Default.
    Lineweight,
    /// An arrowhead name ("" is closed filled).
    Arrow,
    /// The decimal separator.
    Separator,
}

/// A dimension style variable as a Properties row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DimProp {
    /// The [`DimStyle`] field (camelCase), which is also the `properties.set` key.
    pub field: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub kind: DimPropKind,
    /// Shown in the Properties palette (the rest belong to the style dialog only).
    pub palette: bool,
}

const fn prop(field: &'static str, group: &'static str, label: &'static str, kind: DimPropKind) -> DimProp {
    DimProp { field, group, label, kind, palette: true }
}

const fn style_only(field: &'static str, group: &'static str, label: &'static str, kind: DimPropKind) -> DimProp {
    DimProp { field, group, label, kind, palette: false }
}

/// The groups dimension rows come in, in order (after Misc).
pub const DIM_GROUPS: &[&str] = &["Lines & Arrows", "Text", "Fit", "Primary Units", "Alternate Units", "Tolerances"];

const TEXT_POS_HOR: &[(i64, &str)] = &[(0, "Centered"), (1, "At Ext Line 1"), (2, "At Ext Line 2"), (3, "Over Ext Line 1"), (4, "Over Ext Line 2")];
const TEXT_POS_VERT: &[(i64, &str)] = &[(0, "Centered"), (1, "Above"), (2, "Outside"), (3, "JIS"), (4, "Below")];
const FIT: &[(i64, &str)] = &[(0, "Text and arrows"), (1, "Arrows"), (2, "Text"), (3, "Best fit")];
const TEXT_MOVE: &[(i64, &str)] = &[(0, "Keep dim line with text"), (1, "Move text, add leader"), (2, "Move text, no leader")];
const LINEAR_UNITS: &[(i64, &str)] =
    &[(1, "Scientific"), (2, "Decimal"), (3, "Engineering"), (4, "Architectural"), (5, "Fractional"), (6, "Windows desktop")];
const ALT_UNITS: &[(i64, &str)] = &[
    (1, "Scientific"),
    (2, "Decimal"),
    (3, "Engineering"),
    (4, "Architectural stacked"),
    (5, "Fractional stacked"),
    (6, "Architectural"),
    (7, "Fractional"),
    (8, "Windows desktop"),
];
const ANGLE_FORMAT: &[(i64, &str)] = &[(0, "Decimal degrees"), (1, "Degrees Minutes Seconds"), (2, "Gradians"), (3, "Radians")];
const FRACTION_FORMAT: &[(i64, &str)] = &[(0, "Horizontal stacking"), (1, "Diagonal stacking"), (2, "Not stacked")];
const TOL_POS: &[(i64, &str)] = &[(0, "Bottom"), (1, "Middle"), (2, "Top")];
const ARC_SYMBOL: &[(i64, &str)] = &[(0, "Before text"), (1, "Above text"), (2, "None")];

/// Every modeled dimension style variable as a row, grouped as AutoCAD's Properties palette
/// groups dimension properties. The rows not shown in the palette are style settings only.
pub const DIM_PROPS: &[DimProp] = &[
    // Lines & Arrows
    prop("arrowBlock1", "Lines & Arrows", "Arrow 1", DimPropKind::Arrow),
    prop("arrowBlock2", "Lines & Arrows", "Arrow 2", DimPropKind::Arrow),
    style_only("arrowBlock", "Lines & Arrows", "Arrowheads", DimPropKind::Arrow),
    prop("arrowSize", "Lines & Arrows", "Arrow size", DimPropKind::Distance),
    prop("tickSize", "Lines & Arrows", "Tick size", DimPropKind::Distance),
    prop("dimLineColor", "Lines & Arrows", "Dim line color", DimPropKind::Color),
    prop("dimLinetype", "Lines & Arrows", "Dim line linetype", DimPropKind::Linetype),
    prop("dimLineweight", "Lines & Arrows", "Dim line lineweight", DimPropKind::Lineweight),
    prop("dimLineExtend", "Lines & Arrows", "Dim line ext", DimPropKind::Distance),
    prop("suppressDim1", "Lines & Arrows", "Hide dim line 1", DimPropKind::Bool),
    prop("suppressDim2", "Lines & Arrows", "Hide dim line 2", DimPropKind::Bool),
    prop("extLineColor", "Lines & Arrows", "Ext line color", DimPropKind::Color),
    prop("extLinetype1", "Lines & Arrows", "Ext line 1 linetype", DimPropKind::Linetype),
    prop("extLinetype2", "Lines & Arrows", "Ext line 2 linetype", DimPropKind::Linetype),
    prop("extLineweight", "Lines & Arrows", "Ext line lineweight", DimPropKind::Lineweight),
    prop("extExtend", "Lines & Arrows", "Ext line ext", DimPropKind::Distance),
    prop("extOffset", "Lines & Arrows", "Ext line offset", DimPropKind::Distance),
    prop("fixedExt", "Lines & Arrows", "Ext line fixed", DimPropKind::Bool),
    prop("fixedExtLength", "Lines & Arrows", "Ext line length", DimPropKind::Distance),
    prop("suppressExt1", "Lines & Arrows", "Hide ext line 1", DimPropKind::Bool),
    prop("suppressExt2", "Lines & Arrows", "Hide ext line 2", DimPropKind::Bool),
    prop("centerMark", "Lines & Arrows", "Center mark size", DimPropKind::Distance),
    prop("jogAngle", "Lines & Arrows", "Jog angle", DimPropKind::Angle),
    prop("arcSymbol", "Lines & Arrows", "Arc length symbol", DimPropKind::Choice(ARC_SYMBOL)),
    style_only("leaderArrowBlock", "Lines & Arrows", "Leader arrow", DimPropKind::Arrow),
    style_only("baselineSpacing", "Lines & Arrows", "Baseline spacing", DimPropKind::Distance),
    // Text
    prop("textColor", "Text", "Text color", DimPropKind::Color),
    prop("textHeight", "Text", "Text height", DimPropKind::Distance),
    prop("textGap", "Text", "Text offset", DimPropKind::Distance),
    prop("textOutsideHorizontal", "Text", "Text outside align", DimPropKind::Bool),
    prop("textJust", "Text", "Text pos hor", DimPropKind::Choice(TEXT_POS_HOR)),
    prop("textAbove", "Text", "Text pos vert", DimPropKind::Choice(TEXT_POS_VERT)),
    prop("textStyle", "Text", "Text style", DimPropKind::TextStyle),
    prop("textInsideHorizontal", "Text", "Text inside align", DimPropKind::Bool),
    style_only("textVerticalPos", "Text", "Text vertical position", DimPropKind::Number),
    // Fit
    prop("forceLineInside", "Fit", "Dim line forced", DimPropKind::Bool),
    prop("suppressOutsideArrows", "Fit", "Suppress arrows", DimPropKind::Bool),
    prop("scale", "Fit", "Dim scale overall", DimPropKind::Number),
    prop("fit", "Fit", "Fit", DimPropKind::Choice(FIT)),
    prop("textInside", "Fit", "Text inside", DimPropKind::Bool),
    prop("textMove", "Fit", "Text movement", DimPropKind::Choice(TEXT_MOVE)),
    // Primary Units
    prop("decimalSeparator", "Primary Units", "Decimal separator", DimPropKind::Separator),
    prop("round", "Primary Units", "Dim roundoff", DimPropKind::Distance),
    prop("linearFactor", "Primary Units", "Dim scale linear", DimPropKind::Number),
    prop("linearUnit", "Primary Units", "Dim units", DimPropKind::Choice(LINEAR_UNITS)),
    prop("decimals", "Primary Units", "Precision", DimPropKind::Precision),
    prop("fractionFormat", "Primary Units", "Fraction format", DimPropKind::Choice(FRACTION_FORMAT)),
    prop("angularUnit", "Primary Units", "Angle format", DimPropKind::Choice(ANGLE_FORMAT)),
    prop("angularDecimals", "Primary Units", "Angle precision", DimPropKind::Precision),
    style_only("post", "Primary Units", "Prefix and suffix", DimPropKind::Number),
    style_only("zeroSuppression", "Primary Units", "Zero suppression", DimPropKind::Number),
    style_only("angularZeroSuppression", "Primary Units", "Angular zero suppression", DimPropKind::Number),
    // Alternate Units
    prop("alt", "Alternate Units", "Alt enabled", DimPropKind::Bool),
    prop("altUnit", "Alternate Units", "Alt format", DimPropKind::Choice(ALT_UNITS)),
    prop("altDecimals", "Alternate Units", "Alt precision", DimPropKind::Precision),
    prop("altFactor", "Alternate Units", "Alt scale factor", DimPropKind::Number),
    prop("altRound", "Alternate Units", "Alt round", DimPropKind::Number),
    style_only("altPost", "Alternate Units", "Alt prefix and suffix", DimPropKind::Number),
    style_only("altZeroSuppression", "Alternate Units", "Alt zero suppression", DimPropKind::Number),
    // Tolerances
    prop("tolerance", "Tolerances", "Tolerances", DimPropKind::Bool),
    prop("limits", "Tolerances", "Limits", DimPropKind::Bool),
    prop("tolPlus", "Tolerances", "Upper tolerance", DimPropKind::Number),
    prop("tolMinus", "Tolerances", "Lower tolerance", DimPropKind::Number),
    prop("tolDecimals", "Tolerances", "Tolerance precision", DimPropKind::Precision),
    prop("tolScale", "Tolerances", "Tolerance height", DimPropKind::Number),
    prop("tolJust", "Tolerances", "Tolerance pos vert", DimPropKind::Choice(TOL_POS)),
    style_only("tolZeroSuppression", "Tolerances", "Tolerance zero suppression", DimPropKind::Number),
];

/// The arrowheads drawn in code, by the DIMBLK name stored for them and their label.
pub const ARROWHEADS: &[(&str, &str)] = &[
    ("", "Closed filled"),
    ("_CLOSEDBLANK", "Closed blank"),
    ("_CLOSED", "Closed"),
    ("_DOT", "Dot"),
    ("_ARCHTICK", "Architectural tick"),
    ("_OBLIQUE", "Oblique"),
    ("_OPEN", "Open arrow"),
    ("_ORIGIN", "Origin indicator"),
    ("_ORIGIN2", "Origin indicator 2"),
    ("_OPEN90", "Right angle"),
    ("_OPEN30", "Open 30"),
    ("_DOTSMALL", "Dot small"),
    ("_DOTBLANK", "Dot blank"),
    ("_SMALL", "Small"),
    ("_BOXBLANK", "Box blank"),
    ("_BOXFILLED", "Box filled"),
    ("_DATUMBLANK", "Datum triangle"),
    ("_DATUMFILLED", "Datum triangle filled"),
    ("_INTEGRAL", "Integral"),
    ("_NONE", "None"),
];

/// The row for dimension style field `field`, if it has one.
pub fn dim_prop(field: &str) -> Option<&'static DimProp> {
    DIM_PROPS.iter().find(|p| p.field.eq_ignore_ascii_case(field))
}

/// The dimension style fields whose value is a linetype name ("" is ByBlock).
pub fn is_dim_linetype(field: &str) -> bool {
    matches!(field, "dimLinetype" | "extLinetype1" | "extLinetype2")
}

impl DimPropKind {
    /// The values a choice kind can take, with their labels (none for the other kinds; text
    /// styles are the drawing's).
    pub fn options(self) -> Vec<Choice> {
        match self {
            DimPropKind::Choice(list) => list.iter().map(|(v, l)| Choice::new(json!(v), *l)).collect(),
            DimPropKind::Precision => {
                (0..=8u8).map(|n| Choice::new(json!(n), if n == 0 { "0".into() } else { format!("0.{}", "0".repeat(usize::from(n))) })).collect()
            }
            DimPropKind::Lineweight => {
                let mut o = vec![Choice::new(json!(-2), "ByBlock"), Choice::new(json!(-1), "ByLayer"), Choice::new(json!(-3), "Default")];
                o.extend(Lineweight::STANDARD.iter().map(|w| Choice::new(json!(w), Lineweight::Mm100(*w).name())));
                o
            }
            DimPropKind::Arrow => ARROWHEADS.iter().map(|(v, l)| Choice::new(json!(v), *l)).collect(),
            DimPropKind::Separator => [(".", "Period"), (",", "Comma"), (" ", "Space")].iter().map(|(v, l)| Choice::new(json!(v), *l)).collect(),
            _ => Vec::new(),
        }
    }

    fn row_kind(self, c: &Ctx) -> (Kind, Vec<Choice>) {
        match self {
            DimPropKind::Distance => (Kind::Distance, Vec::new()),
            DimPropKind::Number => (Kind::Number, Vec::new()),
            DimPropKind::Angle => (Kind::Angle, Vec::new()),
            DimPropKind::Bool => (Kind::Bool, Vec::new()),
            DimPropKind::Color => (Kind::Color, Vec::new()),
            DimPropKind::TextStyle => (Kind::TextStyle, c.text_styles()),
            DimPropKind::Linetype => (Kind::Linetype, Vec::new()),
            DimPropKind::Choice(_) | DimPropKind::Precision | DimPropKind::Lineweight | DimPropKind::Arrow | DimPropKind::Separator => {
                (Kind::Choice, self.options())
            }
        }
    }
}

/// `name` normalized as the renderer reads arrowhead names ("_DOT", "dot" and "Dot" alike).
fn arrow_key(name: &str) -> String {
    name.trim().trim_start_matches('_').chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()
}

/// A dimension style field's value as the row shows and `properties.set` takes it: a color's
/// name, ByBlock for an empty linetype, and the arrowhead an empty per-end arrowhead draws.
pub fn dim_value(p: &DimProp, st: &Value) -> Value {
    let v = st.get(p.field).cloned().unwrap_or(Value::Null);
    match p.kind {
        DimPropKind::Color => serde_json::from_value::<cadcraft_color::Color>(v).map(|c| json!(c.name())).unwrap_or(Value::Null),
        DimPropKind::Linetype => match v.as_str() {
            Some("") | None => json!("ByBlock"),
            Some(_) => v,
        },
        DimPropKind::Arrow => {
            // Per-end arrowheads left empty use DIMBLK (an empty leader arrowhead is closed filled).
            let name = v.as_str().filter(|s| !s.is_empty() || !matches!(p.field, "arrowBlock1" | "arrowBlock2")).map(str::to_string);
            let name = name.unwrap_or_else(|| st.get("arrowBlock").and_then(Value::as_str).unwrap_or_default().to_string());
            // A drawn arrowhead reads as its standard name; a block of the user's stays as it is.
            match ARROWHEADS.iter().find(|(n, _)| arrow_key(n) == arrow_key(&name) || (n.is_empty() && arrow_key(&name) == "closedfilled")) {
                Some((n, _)) => json!(n),
                None => json!(name),
            }
        }
        _ => v,
    }
}

/// Whether dimension `dm` overrides style field `field`.
fn overrides(dm: &Dimension, field: &str) -> bool {
    dm.overrides.keys().any(|k| DimStyle::field_name(k) == Some(field))
}

/// The prefix and suffix of a DIMPOST/DIMAPOST template: around `<>`, or the whole template
/// as a suffix when it has no `<>` (as the renderer reads it).
pub fn split_post(template: &str) -> (String, String) {
    match template.split_once("<>") {
        Some((pre, post)) => (pre.to_string(), post.to_string()),
        None => (String::new(), template.to_string()),
    }
}

/// A DIMPOST/DIMAPOST template from a prefix and a suffix.
pub fn join_post(prefix: &str, suffix: &str) -> String {
    if prefix.is_empty() { suffix.to_string() } else { format!("{prefix}<>{suffix}") }
}

/// The measurement as the dimension writes it (its own units and precision).
fn measurement_text(dm: &Dimension, st: &DimStyle, meas: f64) -> String {
    match dm.kind {
        // As the renderer writes angles: DIMAUNIT, DIMADEC, and DIMAZIN's leading and trailing zeros.
        DimKind::Angular | DimKind::Angular3P => {
            cadcraft_render::units::format_angle(meas, st.angular_unit, st.angular_decimals, (st.angular_zero_suppression & 3) * 4)
        }
        _ => cadcraft_render::format_linear_value(meas, st),
    }
}

fn dimension_groups(c: &Ctx, ents: &[&Entity], dims: &[&Dimension]) -> Vec<Group> {
    let styles: Vec<DimStyle> = dims.iter().map(|dm| c.d.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides)).collect();
    let values: Vec<Value> = styles.iter().map(|st| serde_json::to_value(st).unwrap_or(Value::Null)).collect();
    // Measurement and text position need each dimension's geometry.
    let geometry: Option<Vec<cadcraft_render::DimGeometry>> =
        (dims.len() <= GEOMETRY_CAP).then(|| dims.iter().map(|dm| cadcraft_render::dimension_in(c.d, dm)).collect());
    let mut groups = vec![Group {
        name: "Misc",
        rows: vec![
            c.choice("dimStyle", "Dim style", Kind::DimStyle, c.dim_styles(), dims.iter().map(|dm| json!(dm.style))).quick(),
            annotative(c, ents),
        ],
    }];
    for &name in DIM_GROUPS {
        let mut rows: Vec<Row> = Vec::new();
        for p in DIM_PROPS.iter().filter(|p| p.group == name && p.palette) {
            let (kind, options) = p.kind.row_kind(c);
            let mut r = c.choice(p.field, p.label, kind, options, values.iter().map(|v| dim_value(p, v)));
            r.overridden = dims.iter().any(|dm| overrides(dm, p.field));
            if p.field == "textHeight" {
                fixed_height(c, &mut r, &styles);
            }
            rows.push(r);
        }
        match name {
            "Text" => {
                let (xs, ys): (Vec<Value>, Vec<Value>) = match &geometry {
                    Some(g) => g.iter().map(|g| (json!(g.text_pos.x), json!(g.text_pos.y))).unzip(),
                    None => (vec![Value::Null, json!(VARIES)], vec![Value::Null, json!(VARIES)]),
                };
                rows.push(c.row("textPositionX", "Text position X", Kind::Distance, xs));
                rows.push(c.row("textPositionY", "Text position Y", Kind::Distance, ys));
                rows.push(c.row("textRotation", "Text rotation", Kind::Angle, dims.iter().map(|dm| json!(dm.text_rotation.to_degrees()))));
                let measured: Vec<(Value, String)> = match &geometry {
                    Some(g) => g
                        .iter()
                        .zip(dims)
                        .zip(&styles)
                        .map(|((g, dm), st)| {
                            let angular = matches!(dm.kind, DimKind::Angular | DimKind::Angular3P);
                            (json!(if angular { g.measurement.to_degrees() } else { g.measurement }), measurement_text(dm, st, g.measurement))
                        })
                        .collect(),
                    None => vec![(Value::Null, String::new()), (json!(VARIES), String::new())],
                };
                // A length, or an angle in degrees, shown as the dimension writes it.
                let mut m = c.row("measurement", "Measurement", Kind::Number, measured.iter().map(|(v, _)| v.clone())).read_only().quick();
                let shown = measured.first().map(|(_, s)| s.clone()).unwrap_or_default();
                // Equal measurements written differently (units, precision) vary too.
                if measured.iter().any(|(_, s)| *s != shown) {
                    (m.value, m.varies, m.display) = (Value::Null, true, VARIES.to_string());
                } else if !m.varies {
                    m.display = shown;
                }
                rows.push(m);
                rows.push(c.row("textOverride", "Text override", Kind::Text, dims.iter().map(|dm| json!(dm.text))).quick());
            }
            "Primary Units" => {
                let (pre, suf): (Vec<Value>, Vec<Value>) = styles.iter().map(|st| split_post(&st.post)).map(|(p, s)| (json!(p), json!(s))).unzip();
                let at = rows.iter().position(|r| r.key == "round").unwrap_or(rows.len());
                // Prefix and suffix are DIMPOST's two halves: overridden with it, and reset with it.
                let posted = dims.iter().any(|dm| overrides(dm, "post"));
                rows.insert(at, c.row("prefix", "Dim prefix", Kind::Text, pre).overridden_if(posted));
                let at = rows.iter().position(|r| r.key == "linearUnit").unwrap_or(rows.len());
                rows.insert(at, c.row("suffix", "Dim suffix", Kind::Text, suf).overridden_if(posted));
            }
            "Alternate Units" => {
                let (pre, suf): (Vec<Value>, Vec<Value>) =
                    styles.iter().map(|st| split_post(&st.alt_post)).map(|(p, s)| (json!(p), json!(s))).unzip();
                let posted = dims.iter().any(|dm| overrides(dm, "altPost"));
                rows.push(c.row("altPrefix", "Alt prefix", Kind::Text, pre).overridden_if(posted));
                rows.push(c.row("altSuffix", "Alt suffix", Kind::Text, suf).overridden_if(posted));
            }
            _ => {}
        }
        groups.push(Group { name, rows });
    }
    groups
}

/// Equal values, numbers to 12 significant digits, as the palette compares them: float noise
/// (7 and 7.0000000000001, or 1.2e-16 next to zero) is no difference, while values the display
/// rounds alike (7 and 7.000001) still differ.
fn same(a: &Value, b: &Value) -> bool {
    fn tag(v: f64) -> String {
        let v = if v.abs() < 1e-12 { 0.0 } else { v };
        format!("{:.11e}", v + 0.0)
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => tag(x) == tag(y),
            _ => x == y,
        },
        _ => a == b,
    }
}

/// A fixed-height text style decides the dimension text height whatever DIMTXT says (as in
/// AutoCAD); the row says so instead of taking edits that change nothing.
fn fixed_height(c: &Ctx, r: &mut Row, styles: &[DimStyle]) {
    let fixed: Vec<Option<(&str, f64)>> = styles
        .iter()
        .map(|st| c.d.text_style(&st.text_style).filter(|ts| ts.height > 0.0 && ts.height.is_finite()).map(|ts| (ts.name.as_str(), ts.height)))
        .collect();
    let Some(&Some((name, h))) = fixed.iter().find(|f| f.is_some()) else { return };
    if fixed.iter().all(|f| *f == Some((name, h))) {
        r.value = json!(h);
        r.varies = false;
        r.display = c.distance(h);
        r.editable = false;
        r.note =
            Some(format!("Set by text style \"{name}\", which has a fixed height. Give the style a height of 0 to use the dimension text height."));
    } else {
        // Each dimension's text is its style's fixed height or its own DIMTXT.
        let heights: Vec<f64> = fixed.iter().zip(styles).map(|(f, st)| f.map_or(st.text_height, |(_, h)| h)).collect();
        let first = heights.first().copied().unwrap_or_default();
        if heights.iter().all(|h| *h == first) {
            (r.value, r.varies, r.display) = (json!(first), false, c.distance(first));
        } else {
            (r.value, r.varies, r.display) = (Value::Null, true, VARIES.to_string());
        }
        r.editable = fixed.iter().any(Option::is_none);
        r.note = Some("Some of these dimensions take their text height from a fixed-height text style.".into());
    }
}

/// Every described object's `T`, when they are all of that type.
fn all_of<'a, T>(ents: &[&'a Entity], f: impl Fn(&'a EntityKind) -> Option<&'a T>) -> Option<Vec<&'a T>> {
    ents.iter().map(|e| f(&e.kind)).collect()
}

/// The Geometry (and Pattern or Misc) rows of objects of one drawn type, as AutoCAD's palette
/// shows them; values the objects don't share read *VARIES*, and an edit sets every object.
fn shape_groups(c: &Ctx, ents: &[&Entity]) -> Vec<Group> {
    let n = |v: f64| json!(v);
    let geometry = |rows: Vec<Row>| Group { name: "Geometry", rows };
    if let Some(ls) = all_of(ents, |k| if let EntityKind::Line(l) = k { Some(l) } else { None }) {
        let delta = |l: &cadcraft_doc::Line| l.b.xy() - l.a.xy();
        return vec![geometry(vec![
            c.row("startX", "Start X", Kind::Distance, ls.iter().map(|l| n(l.a.x))),
            c.row("startY", "Start Y", Kind::Distance, ls.iter().map(|l| n(l.a.y))),
            c.row("startZ", "Start Z", Kind::Distance, ls.iter().map(|l| n(l.a.z))),
            c.row("endX", "End X", Kind::Distance, ls.iter().map(|l| n(l.b.x))),
            c.row("endY", "End Y", Kind::Distance, ls.iter().map(|l| n(l.b.y))),
            c.row("endZ", "End Z", Kind::Distance, ls.iter().map(|l| n(l.b.z))),
            c.row("deltaX", "Delta X", Kind::Distance, ls.iter().map(|l| n(delta(l).x))).read_only(),
            c.row("deltaY", "Delta Y", Kind::Distance, ls.iter().map(|l| n(delta(l).y))).read_only(),
            c.row("length", "Length", Kind::Distance, ls.iter().map(|l| n(delta(l).len()))).quick(),
            c.row("angle", "Angle", Kind::Angle, ls.iter().map(|l| n(cadcraft_geom::norm_angle(delta(l).y.atan2(delta(l).x)).to_degrees()))),
        ])];
    }
    if let Some(cs) = all_of(ents, |k| if let EntityKind::Circle(x) = k { Some(x) } else { None }) {
        return vec![geometry(vec![
            c.row("centerX", "Center X", Kind::Distance, cs.iter().map(|x| n(x.center.x))),
            c.row("centerY", "Center Y", Kind::Distance, cs.iter().map(|x| n(x.center.y))),
            c.row("centerZ", "Center Z", Kind::Distance, cs.iter().map(|x| n(x.center.z))),
            c.row("radius", "Radius", Kind::Distance, cs.iter().map(|x| n(x.radius))).quick(),
            c.row("diameter", "Diameter", Kind::Distance, cs.iter().map(|x| n(x.radius * 2.0))),
            c.row("circumference", "Circumference", Kind::Distance, cs.iter().map(|x| n(x.radius * cadcraft_geom::TAU))),
            c.row("area", "Area", Kind::Number, cs.iter().map(|x| n(x.radius * x.radius * cadcraft_geom::PI))),
        ])];
    }
    if let Some(arcs) = all_of(ents, |k| if let EntityKind::Arc(x) = k { Some(x) } else { None }) {
        let sweep = |a: &cadcraft_doc::Arc| cadcraft_geom::ccw_sweep(a.start, a.end);
        return vec![geometry(vec![
            c.row("centerX", "Center X", Kind::Distance, arcs.iter().map(|a| n(a.center.x))),
            c.row("centerY", "Center Y", Kind::Distance, arcs.iter().map(|a| n(a.center.y))),
            c.row("centerZ", "Center Z", Kind::Distance, arcs.iter().map(|a| n(a.center.z))),
            c.row("radius", "Radius", Kind::Distance, arcs.iter().map(|a| n(a.radius))).quick(),
            c.row("startAngle", "Start angle", Kind::Angle, arcs.iter().map(|a| n(a.start.to_degrees()))),
            c.row("endAngle", "End angle", Kind::Angle, arcs.iter().map(|a| n(a.end.to_degrees()))),
            c.row("totalAngle", "Total angle", Kind::Angle, arcs.iter().map(|a| n(sweep(a).to_degrees()))).read_only(),
            c.row("arcLength", "Arc length", Kind::Distance, arcs.iter().map(|a| n(a.radius * sweep(a)))).read_only(),
        ])];
    }
    if let Some(pls) = all_of(ents, |k| if let EntityKind::LwPolyline(x) = k { Some(x) } else { None }) {
        let geom = |pl: &cadcraft_doc::LwPolyline, closed: bool| cadcraft_geom::Polyline { vertices: pl.vertices.clone(), closed };
        let geometry_rows = vec![
            c.row("vertices", "Vertices", Kind::Number, pls.iter().map(|pl| json!(pl.vertices.len()))).read_only(),
            c.row("width", "Global width", Kind::Distance, pls.iter().map(|pl| n(pl.const_width))),
            c.row("elevation", "Elevation", Kind::Distance, pls.iter().map(|pl| n(pl.elevation))),
            // AutoCAD measures an open polyline's area as if it were closed.
            c.row("area", "Area", Kind::Number, pls.iter().map(|pl| n(geom(pl, true).area().abs()))).read_only(),
            c.row("length", "Length", Kind::Distance, pls.iter().map(|pl| n(geom(pl, pl.closed).len()))).read_only(),
        ];
        let misc = vec![
            c.row("closed", "Closed", Kind::Bool, pls.iter().map(|pl| json!(pl.closed))),
            c.row("plinegen", "Linetype generation", Kind::Bool, pls.iter().map(|pl| json!(pl.plinegen))),
        ];
        return vec![geometry(geometry_rows), Group { name: "Misc", rows: misc }];
    }
    if let Some(pts) = all_of(ents, |k| if let EntityKind::Point(x) = k { Some(x) } else { None }) {
        return vec![geometry(vec![
            c.row("positionX", "Position X", Kind::Distance, pts.iter().map(|p| n(p.p.x))),
            c.row("positionY", "Position Y", Kind::Distance, pts.iter().map(|p| n(p.p.y))),
            c.row("positionZ", "Position Z", Kind::Distance, pts.iter().map(|p| n(p.p.z))),
        ])];
    }
    if let Some(els) = all_of(ents, |k| if let EntityKind::Ellipse(x) = k { Some(x) } else { None }) {
        return vec![geometry(vec![
            c.row("centerX", "Center X", Kind::Distance, els.iter().map(|e| n(e.center.x))),
            c.row("centerY", "Center Y", Kind::Distance, els.iter().map(|e| n(e.center.y))),
            c.row("centerZ", "Center Z", Kind::Distance, els.iter().map(|e| n(e.center.z))),
            c.row("majorRadius", "Major radius", Kind::Distance, els.iter().map(|e| n(e.major.xy().len()))),
            c.row("minorRadius", "Minor radius", Kind::Distance, els.iter().map(|e| n(e.major.xy().len() * e.ratio))),
            c.row("ratio", "Radius ratio", Kind::Number, els.iter().map(|e| n(e.ratio))),
        ])];
    }
    if let Some(ins) = all_of(ents, |k| if let EntityKind::Insert(x) = k { Some(x) } else { None }) {
        return vec![
            geometry(vec![
                c.row("positionX", "Position X", Kind::Distance, ins.iter().map(|i| n(i.insert.x))),
                c.row("positionY", "Position Y", Kind::Distance, ins.iter().map(|i| n(i.insert.y))),
                c.row("positionZ", "Position Z", Kind::Distance, ins.iter().map(|i| n(i.insert.z))),
                c.row("scaleX", "Scale X", Kind::Number, ins.iter().map(|i| n(i.scale.x))),
                c.row("scaleY", "Scale Y", Kind::Number, ins.iter().map(|i| n(i.scale.y))),
                c.row("scaleZ", "Scale Z", Kind::Number, ins.iter().map(|i| n(i.scale.z))),
            ]),
            Group {
                name: "Misc",
                rows: vec![
                c.choice("name", "Name", Kind::Choice, c.insertable_blocks(), ins.iter().map(|i| json!(i.block))).quick(),
                    c.row("rotation", "Rotation", Kind::Direction, ins.iter().map(|i| n(i.rotation.to_degrees()))).quick(),
                ],
            },
        ];
    }
    if let Some(sps) = all_of(ents, |k| if let EntityKind::Spline(x) = k { Some(x) } else { None }) {
        let closed = c.row("closed", "Closed", Kind::Bool, sps.iter().map(|sp| json!(sp.closed)));
        // Closed is changed by fitting again, so only splines with fit points take it.
        let closed = if sps.iter().all(|sp| !sp.fit.is_empty()) {
            closed
        } else {
            Row { note: Some("Only a spline with fit points can be opened or closed here.".into()), ..closed.read_only() }
        };
        let length = |sp: &cadcraft_geom::Spline| if sp.is_valid() { sp.checked_length().map_or(Value::Null, n) } else { Value::Null };
        let area = |sp: &cadcraft_geom::Spline| {
            if !sp.is_valid() {
                return Value::Null;
            }
            let b = sp.bounds();
            n(cadcraft_geom::shoelace(&sp.tessellate_spans((b.min.dist(b.max) * 1e-7).max(1e-12))).abs())
        };
        return vec![geometry(vec![
            c.row("degree", "Degree", Kind::Number, sps.iter().map(|sp| json!(sp.degree))).read_only(),
            closed,
            c.row("controlVertices", "Control vertices", Kind::Number, sps.iter().map(|sp| json!(sp.control.len()))).read_only(),
            c.row("fitPoints", "Fit points", Kind::Number, sps.iter().map(|sp| json!(sp.fit.len()))).read_only(),
            c.row("length", "Length", Kind::Distance, sps.iter().copied().map(length)).read_only(),
            c.row("area", "Area", Kind::Number, sps.iter().copied().map(area)).read_only(),
        ])];
    }
    if let Some(rs) = all_of(ents, |k| match k {
        EntityKind::Ray(x) | EntityKind::XLine(x) => Some(x),
        _ => None,
    }) {
        return vec![geometry(vec![
            c.row("basePointX", "Basepoint X", Kind::Distance, rs.iter().map(|r| n(r.base.x))),
            c.row("basePointY", "Basepoint Y", Kind::Distance, rs.iter().map(|r| n(r.base.y))),
            c.row("basePointZ", "Basepoint Z", Kind::Distance, rs.iter().map(|r| n(r.base.z))),
            c.row("secondPointX", "Second point X", Kind::Distance, rs.iter().map(|r| n(r.base.x + r.dir.x))),
            c.row("secondPointY", "Second point Y", Kind::Distance, rs.iter().map(|r| n(r.base.y + r.dir.y))),
            c.row("directionX", "Direction vector X", Kind::Number, rs.iter().map(|r| n(r.dir.x))).read_only(),
            c.row("directionY", "Direction vector Y", Kind::Number, rs.iter().map(|r| n(r.dir.y))).read_only(),
        ])];
    }
    if let Some(ts) = all_of(ents, |k| if let EntityKind::Table(x) = k { Some(x) } else { None }) {
        let styles = c.d.table_styles.iter().map(|t| Choice::new(json!(t.name), t.name.clone())).collect();
        return vec![
            Group {
                name: "Table",
                rows: vec![
                    c.choice("tableStyle", "Table style", Kind::Choice, styles, ts.iter().map(|t| json!(t.style))).quick(),
                    c.row("rows", "Rows", Kind::Number, ts.iter().map(|t| json!(t.row_heights.len()))),
                    c.row("columns", "Columns", Kind::Number, ts.iter().map(|t| json!(t.col_widths.len()))),
                    c.row("tableWidth", "Table width", Kind::Distance, ts.iter().map(|t| n(t.col_widths.iter().sum()))),
                    c.row("tableHeight", "Table height", Kind::Distance, ts.iter().map(|t| n(t.row_heights.iter().sum()))),
                ],
            },
            geometry(vec![
                c.row("positionX", "Position X", Kind::Distance, ts.iter().map(|t| n(t.insert.x))),
                c.row("positionY", "Position Y", Kind::Distance, ts.iter().map(|t| n(t.insert.y))),
                c.row("positionZ", "Position Z", Kind::Distance, ts.iter().map(|t| n(t.insert.z))),
            ]),
        ];
    }
    if let Some(vs) = all_of(ents, |k| if let EntityKind::Viewport(x) = k { Some(x) } else { None }) {
        let scale = |v: &cadcraft_doc::Viewport| if v.view_height > 0.0 { n(v.height / v.view_height) } else { Value::Null };
        let standard: Vec<Choice> = [
            (1.0, "1:1"), (0.5, "1:2"), (0.25, "1:4"), (0.2, "1:5"), (0.125, "1:8"), (0.1, "1:10"), (1.0 / 16.0, "1:16"), (0.05, "1:20"),
            (1.0 / 30.0, "1:30"), (0.025, "1:40"), (0.02, "1:50"), (0.01, "1:100"), (0.005, "1:200"), (0.002, "1:500"), (0.001, "1:1000"),
            (2.0, "2:1"), (4.0, "4:1"), (8.0, "8:1"), (10.0, "10:1"), (100.0, "100:1"),
        ]
        .iter()
        .map(|(v, l)| Choice::new(json!(v), *l))
        .collect();
        let named = |v: &cadcraft_doc::Viewport| {
            let sc = if v.view_height > 0.0 { v.height / v.view_height } else { 0.0 };
            standard.iter().find(|o| o.value.as_f64().is_some_and(|x| (x - sc).abs() <= 1e-9 * x.max(1.0))).map_or(json!("Custom"), |o| o.value.clone())
        };
        let mut std_row = c.choice("standardScale", "Standard scale", Kind::Choice, standard.clone(), vs.iter().copied().map(named));
        if std_row.value == json!("Custom") {
            std_row.display = "Custom".into();
        }
        return vec![
            geometry(vec![
                c.row("centerX", "Center X", Kind::Distance, vs.iter().map(|v| n(v.center.x))),
                c.row("centerY", "Center Y", Kind::Distance, vs.iter().map(|v| n(v.center.y))),
                c.row("width", "Width", Kind::Distance, vs.iter().map(|v| n(v.width))),
                c.row("height", "Height", Kind::Distance, vs.iter().map(|v| n(v.height))),
            ]),
            Group {
                name: "Misc",
                rows: vec![
                    c.row("on", "On", Kind::Bool, vs.iter().map(|v| json!(v.on))),
                    c.row("clipped", "Clipped", Kind::Bool, vs.iter().map(|v| json!(v.clip.is_some()))).read_only(),
                    c.row("locked", "Display locked", Kind::Bool, vs.iter().map(|v| json!(v.locked))).quick(),
                    std_row,
                    c.row("customScale", "Custom scale", Kind::Number, vs.iter().copied().map(scale)),
                    c.row("viewCenterX", "View center X", Kind::Distance, vs.iter().map(|v| n(v.view_center.x))),
                    c.row("viewCenterY", "View center Y", Kind::Distance, vs.iter().map(|v| n(v.view_center.y))),
                    c.row("twistAngle", "Twist angle", Kind::Angle, vs.iter().map(|v| n(v.twist.to_degrees()))),
                ],
            },
        ];
    }
    if let Some(ims) = all_of(ents, |k| if let EntityKind::Image(x) = k { Some(x) } else { None }) {
        let width = |im: &cadcraft_doc::Image| n(im.u.xy().len() * im.size.x);
        let height = |im: &cadcraft_doc::Image| n(im.v.xy().len() * im.size.y);
        return vec![
            geometry(vec![
                c.row("positionX", "Position X", Kind::Distance, ims.iter().map(|im| n(im.insert.x))),
                c.row("positionY", "Position Y", Kind::Distance, ims.iter().map(|im| n(im.insert.y))),
                c.row("positionZ", "Position Z", Kind::Distance, ims.iter().map(|im| n(im.insert.z))),
                c.row("rotation", "Rotation", Kind::Angle, ims.iter().map(|im| n(cadcraft_geom::norm_angle(im.u.y.atan2(im.u.x)).to_degrees()))),
                c.row("imageWidth", "Width", Kind::Distance, ims.iter().copied().map(width)),
                c.row("imageHeight", "Height", Kind::Distance, ims.iter().copied().map(height)),
            ]),
            Group {
                name: "Image Adjust",
                rows: vec![
                    c.row("brightness", "Brightness", Kind::Number, ims.iter().map(|im| json!(im.brightness))),
                    c.row("contrast", "Contrast", Kind::Number, ims.iter().map(|im| json!(im.contrast))),
                    c.row("fade", "Fade", Kind::Number, ims.iter().map(|im| json!(im.fade))),
                ],
            },
            Group {
                name: "Misc",
                rows: vec![
                    c.row("name", "Name", Kind::Text, ims.iter().map(|im| json!(if im.name.is_empty() { &im.path } else { &im.name }))).read_only(),
                    c.row("path", "Saved path", Kind::Text, ims.iter().map(|im| json!(im.path))).read_only(),
                    c.row("showImage", "Show image", Kind::Bool, ims.iter().map(|im| json!(im.display & 1 != 0))),
                    c.row("clipping", "Show clipped", Kind::Bool, ims.iter().map(|im| json!(im.clipping))),
                ],
            },
        ];
    }
    if let Some(ws) = all_of(ents, |k| if let EntityKind::Wipeout(x) = k { Some(x) } else { None }) {
        return vec![geometry(vec![
            c.row("vertices", "Vertices", Kind::Number, ws.iter().map(|w| json!(w.vertices().len()))).read_only(),
            c.row("area", "Area", Kind::Number, ws.iter().map(|w| n(cadcraft_geom::shoelace(w.vertices()).abs()))).read_only(),
        ])];
    }
    if let Some(rs) = all_of(ents, |k| if let EntityKind::Region(x) = k { Some(x) } else { None }) {
        return vec![geometry(vec![
            c.row("area", "Area", Kind::Number, rs.iter().map(|r| n(r.area()))).read_only(),
            c.row("perimeter", "Perimeter", Kind::Distance, rs.iter().map(|r| n(r.perimeter()))).read_only(),
        ])];
    }
    if let Some(ss) = all_of(ents, |k| match k {
        EntityKind::Solid(x) | EntityKind::Trace(x) => Some(x),
        _ => None,
    }) {
        return vec![geometry(vec![c.row("vertices", "Vertices", Kind::Number, ss.iter().map(|_| json!(4))).read_only()])];
    }
    if let Some(fs) = all_of(ents, |k| if let EntityKind::Face3d(x) = k { Some(x) } else { None }) {
        return vec![geometry(vec![c.row("vertices", "Vertices", Kind::Number, fs.iter().map(|_| json!(4))).read_only()])];
    }
    if let Some(ps) = all_of(ents, |k| if let EntityKind::Polyline3d(x) = k { Some(x) } else { None }) {
        let length = |pl: &cadcraft_doc::Polyline3d| {
            let segs = pl.points.windows(2).map(|w| (w[1] - w[0]).len()).sum::<f64>();
            let close = if pl.closed { pl.points.last().zip(pl.points.first()).map_or(0.0, |(a, b)| (*b - *a).len()) } else { 0.0 };
            n(segs + close)
        };
        return vec![
            geometry(vec![
                c.row("vertices", "Vertices", Kind::Number, ps.iter().map(|pl| json!(pl.points.len()))).read_only(),
                c.row("length", "Length", Kind::Distance, ps.iter().copied().map(length)).read_only(),
            ]),
            Group { name: "Misc", rows: vec![c.row("closed", "Closed", Kind::Bool, ps.iter().map(|pl| json!(pl.closed)))] },
        ];
    }
    if let Some(ps) = all_of(ents, |k| if let EntityKind::PolyfaceMesh(x) = k { Some(x) } else { None }) {
        return vec![geometry(vec![
            c.row("vertices", "Vertices", Kind::Number, ps.iter().map(|m| json!(m.vertices.len()))).read_only(),
            c.row("faces", "Faces", Kind::Number, ps.iter().map(|m| json!(m.faces.len()))).read_only(),
        ])];
    }
    if let Some(ms) = all_of(ents, |k| if let EntityKind::MLine(x) = k { Some(x) } else { None }) {
        let just = |m: &cadcraft_doc::MLine| {
            json!(match m.justification {
                cadcraft_doc::MLineJust::Top => "Top",
                cadcraft_doc::MLineJust::Zero => "Zero",
                cadcraft_doc::MLineJust::Bottom => "Bottom",
            })
        };
        let note = "Change a multiline with MLEDIT or its grips.";
        let ro = |r: Row| Row { note: Some(note.into()), ..r.read_only() };
        return vec![
            geometry(vec![ro(c.row("vertices", "Vertices", Kind::Number, ms.iter().map(|m| json!(m.vertices.len()))))]),
            Group {
                name: "Misc",
                rows: vec![
                    ro(c.row("mlineStyle", "Style name", Kind::Text, ms.iter().map(|m| json!(m.style)))),
                    ro(c.row("justification", "Justification", Kind::Text, ms.iter().copied().map(just))),
                    ro(c.row("mlineScale", "Scale", Kind::Number, ms.iter().map(|m| n(m.scale)))),
                    ro(c.row("closed", "Closed", Kind::Bool, ms.iter().map(|m| json!(m.closed)))),
                ],
            },
        ];
    }
    if let Some(ts) = all_of(ents, |k| if let EntityKind::Tolerance(x) = k { Some(x) } else { None }) {
        return vec![
            geometry(vec![
                c.row("positionX", "Position X", Kind::Distance, ts.iter().map(|t| n(t.insert.x))),
                c.row("positionY", "Position Y", Kind::Distance, ts.iter().map(|t| n(t.insert.y))),
                c.row("positionZ", "Position Z", Kind::Distance, ts.iter().map(|t| n(t.insert.z))),
            ]),
            Group {
                name: "Misc",
                rows: vec![
                    c.choice("dimStyle", "Dim style", Kind::DimStyle, c.dim_styles(), ts.iter().map(|t| json!(t.style))).quick(),
                    c.row("text", "Text", Kind::Text, ts.iter().map(|t| json!(t.text))),
                ],
            },
        ];
    }
    if let Some(hs) = all_of(ents, |k| if let EntityKind::Helix(x) = k { Some(x) } else { None }) {
        let twist = vec![Choice::new(json!(true), "CCW"), Choice::new(json!(false), "CW")];
        return vec![geometry(vec![
            c.row("centerX", "Position X", Kind::Distance, hs.iter().map(|h| n(h.center.x))),
            c.row("centerY", "Position Y", Kind::Distance, hs.iter().map(|h| n(h.center.y))),
            c.row("centerZ", "Position Z", Kind::Distance, hs.iter().map(|h| n(h.center.z))),
            c.row("baseRadius", "Base radius", Kind::Distance, hs.iter().map(|h| n(h.base_radius))),
            c.row("topRadius", "Top radius", Kind::Distance, hs.iter().map(|h| n(h.top_radius))),
            c.row("helixHeight", "Height", Kind::Distance, hs.iter().map(|h| n(h.height))),
            c.row("turns", "Turns", Kind::Number, hs.iter().map(|h| n(h.turns))),
            c.row("turnHeight", "Turn height", Kind::Distance, hs.iter().map(|h| n(h.turn_height()))).read_only(),
            c.choice("ccw", "Twist", Kind::Choice, twist, hs.iter().map(|h| json!(h.ccw))),
        ])];
    }
    if let Some(ads) = all_of(ents, |k| if let EntityKind::AttDef(x) = k { Some(x) } else { None }) {
        let texts: Vec<&Text> = ads.iter().map(|a| &a.text).collect();
        let mut groups = text_groups(c, ents, &texts);
        groups.insert(
            0,
            Group {
                name: "Attribute",
                rows: vec![
                    c.row("tag", "Tag", Kind::Text, ads.iter().map(|a| json!(a.tag))).quick(),
                    c.row("prompt", "Prompt", Kind::Text, ads.iter().map(|a| json!(a.prompt))).quick(),
                    c.row("text", "Value", Kind::Text, ads.iter().map(|a| json!(a.text.value))).quick(),
                ],
            },
        );
        groups.push(Group {
            name: "Misc",
            rows: vec![
                c.row("invisible", "Invisible", Kind::Bool, ads.iter().map(|a| json!(a.invisible))),
                c.row("constant", "Constant", Kind::Bool, ads.iter().map(|a| json!(a.constant))),
                c.row("verify", "Verify", Kind::Bool, ads.iter().map(|a| json!(a.modes.verify))),
                c.row("preset", "Preset", Kind::Bool, ads.iter().map(|a| json!(a.modes.preset))),
                c.row("lockPosition", "Lock position", Kind::Bool, ads.iter().map(|a| json!(a.modes.lock_position))),
            ],
        });
        // The definition's default is the Value row; Contents would repeat it.
        if let Some(g) = groups.iter_mut().find(|g| g.name == "Text") {
            g.rows.retain(|r| r.key != "text");
        }
        return groups;
    }
    if let Some(ls) = all_of(ents, |k| if let EntityKind::Leader(x) = k { Some(x) } else { None }) {
        let arrows = vec![Choice::new(json!(true), "Arrowhead"), Choice::new(json!(false), "None")];
        return vec![
            Group {
                name: "Lines & Arrows",
                rows: vec![
                    c.choice("arrow", "Arrow", Kind::Choice, arrows, ls.iter().map(|l| json!(l.arrow))).quick(),
                    c.choice("leaderType", "Path type", Kind::Choice, leader_types(), ls.iter().map(|l| json!(if l.spline { "spline" } else { "straight" }))),
                ],
            },
            geometry(vec![c.row("vertices", "Vertices", Kind::Number, ls.iter().map(|l| json!(l.vertices.len()))).read_only()]),
            Group { name: "Misc", rows: vec![c.choice("dimStyle", "Dim style", Kind::DimStyle, c.dim_styles(), ls.iter().map(|l| json!(l.style))).quick()] },
        ];
    }
    if let Some(ms) = all_of(ents, |k| if let EntityKind::MLeader(x) = k { Some(x) } else { None }) {
        return mleader_groups(c, ents, &ms);
    }
    if let Some(hs) = all_of(ents, |k| if let EntityKind::Hatch(x) = k { Some(x) } else { None }) {
        let patterns = std::iter::once("SOLID")
            .chain(cadcraft_doc::library::standard_patterns().iter().map(|p| p.name).filter(|n| !n.eq_ignore_ascii_case("SOLID")))
            .map(|name| Choice::new(json!(name), name))
            .collect();
        let name = |h: &cadcraft_doc::Hatch| if h.solid { "SOLID".to_string() } else { h.pattern.to_ascii_uppercase() };
        let kind = |h: &cadcraft_doc::Hatch| json!(if h.gradient.is_some() { "Gradient" } else if h.solid { "Solid" } else { "Pattern" });
        let islands = vec![Choice::new(json!(0), "Normal"), Choice::new(json!(1), "Outer"), Choice::new(json!(2), "Ignore")];
        let color = |c: &cadcraft_doc::color::Color| json!(c.name());
        let mut groups = vec![Group {
            name: "Pattern",
            rows: vec![
                c.row("type", "Type", Kind::Text, hs.iter().copied().map(kind)).read_only(),
                c.choice("pattern", "Pattern name", Kind::Choice, patterns, hs.iter().map(|h| json!(name(h)))).quick(),
                c.row("angle", "Angle", Kind::Angle, hs.iter().map(|h| n(h.angle.to_degrees()))),
                c.row("scale", "Scale", Kind::Number, hs.iter().map(|h| n(h.scale))),
                c.row("originX", "Origin X", Kind::Distance, hs.iter().map(|h| n(h.origin.x))),
                c.row("originY", "Origin Y", Kind::Distance, hs.iter().map(|h| n(h.origin.y))),
                c.row("background", "Background color", Kind::Color, hs.iter().map(|h| h.background.as_ref().map_or(json!("None"), color))),
                // Associativity can be removed here, not restored.
                c.row("associative", "Associative", Kind::Bool, hs.iter().map(|h| json!(h.associative))),
                c.choice("islandStyle", "Island detection style", Kind::Choice, islands, hs.iter().map(|h| json!(h.style.min(2)))),
            ],
        }];
        if let Some(gs) = hs.iter().map(|h| h.gradient.as_ref()).collect::<Option<Vec<_>>>() {
            groups.push(Group {
                name: "Gradient",
                rows: vec![
                    c.row("gradientName", "Gradient name", Kind::Text, gs.iter().map(|g| json!(g.name))).read_only(),
                    c.row("gradientColor1", "Color 1", Kind::Color, gs.iter().map(|g| color(&g.color1))),
                    c.row("gradientColor2", "Color 2", Kind::Color, gs.iter().map(|g| color(&g.color2))),
                    c.row("gradientAngle", "Gradient angle", Kind::Angle, gs.iter().map(|g| n(g.angle.to_degrees()))),
                    c.row("centered", "Centered", Kind::Bool, gs.iter().map(|g| json!(g.centered))),
                ],
            });
        }
        groups.push(geometry(vec![
            c.row("elevation", "Elevation", Kind::Distance, hs.iter().map(|h| n(h.elevation))),
            c.row("area", "Area", Kind::Number, hs.iter().map(|h| n(hatch_area(h)))).read_only(),
        ]));
        return groups;
    }
    Vec::new()
}

/// Straight and Spline, as a leader's Path type and a multileader's Leader type take them.
fn leader_types() -> Vec<Choice> {
    vec![Choice::new(json!("straight"), "Straight"), Choice::new(json!("spline"), "Spline")]
}

/// A multileader's leader types: Straight, Spline or None (no leader lines).
fn mleader_types() -> Vec<Choice> {
    let mut out = leader_types();
    out.push(Choice::new(json!("none"), "None"));
    out
}

/// A multileader's rows, grouped as AutoCAD's palette groups them: Leaders, Text (or Block for
/// block content), Geometry (the landing) and Misc.
fn mleader_groups(c: &Ctx, ents: &[&Entity], ms: &[&cadcraft_doc::MLeader]) -> Vec<Group> {
    let n = |v: f64| json!(v);
    let kind = |m: &cadcraft_doc::MLeader| json!(if m.leaders.is_empty() { "none" } else if m.spline { "spline" } else { "straight" });
    let mut groups = vec![Group {
        name: "Leaders",
        rows: vec![
            c.choice("leaderType", "Leader type", Kind::Choice, mleader_types(), ms.iter().copied().map(kind)),
            c.row("arrowheadSize", "Arrowhead size", Kind::Distance, ms.iter().map(|m| n(m.arrow_size))),
            c.row("horizontalLanding", "Horizontal landing", Kind::Bool, ms.iter().map(|m| json!(m.dogleg > 0.0))),
            c.row("landingDistance", "Landing distance", Kind::Distance, ms.iter().map(|m| n(m.dogleg))),
        ],
    }];
    if let Some(ts) = ms.iter().map(|m| m.text.as_ref()).collect::<Option<Vec<&MText>>>() {
        groups.push(Group {
            name: "Text",
            rows: vec![
                c.row("text", "Contents", Kind::Contents, ts.iter().map(|t| json!(t.contents))).quick(),
                c.choice("style", "Text style", Kind::TextStyle, c.text_styles(), ts.iter().map(|t| json!(t.style))),
                c.choice("justify", "Justification", Kind::Choice, options(MTEXT_JUSTIFY), ts.iter().map(|t| json!(mtext_justify(t.attach)))),
                c.row("height", "Text height", Kind::Distance, ts.iter().map(|t| n(t.height))).quick(),
                c.row("rotation", "Text rotation", Kind::Direction, ts.iter().map(|t| n(t.rotation.to_degrees()))),
                c.row("lineSpacing", "Line space factor", Kind::Number, ts.iter().map(|t| n(t.line_spacing))),
                c.row("width", "Text width", Kind::Distance, ts.iter().map(|t| n(t.width))),
            ],
        });
    } else if let Some(bs) = ms.iter().map(|m| m.block.as_ref()).collect::<Option<Vec<&cadcraft_doc::Insert>>>() {
        groups.push(Group {
            name: "Block",
            rows: vec![
                c.choice("sourceBlock", "Source block", Kind::Choice, c.insertable_blocks(), bs.iter().map(|b| json!(b.block))),
                c.row("blockScale", "Block scale", Kind::Number, bs.iter().map(|b| n(b.scale.x))),
                c.row("blockRotation", "Block rotation", Kind::Direction, bs.iter().map(|b| n(b.rotation.to_degrees()))),
            ],
        });
    }
    groups.push(Group {
        name: "Geometry",
        rows: vec![
            c.row("landingX", "Landing X", Kind::Distance, ms.iter().map(|m| n(m.landing.x))),
            c.row("landingY", "Landing Y", Kind::Distance, ms.iter().map(|m| n(m.landing.y))),
        ],
    });
    groups.push(Group {
        name: "Misc",
        rows: vec![
            c.choice("mleaderStyle", "Multileader style", Kind::Choice, c.mleader_styles(), ms.iter().map(|m| json!(m.style))).quick(),
            annotative(c, ents),
        ],
    });
    groups
}

/// A hatch's area as drawn: odd parity, so a loop inside an odd number of others is an unfilled
/// island (as AREA measures it).
fn hatch_area(h: &cadcraft_doc::Hatch) -> f64 {
    let geoms: Vec<cadcraft_geom::Polyline> = h.loops.iter().map(|l| cadcraft_geom::Polyline { vertices: l.vertices.clone(), closed: true }).collect();
    let polys: Vec<Vec<cadcraft_geom::Vec2>> = geoms.iter().map(|g| g.tessellate(1e-3)).collect();
    geoms
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let probe = polys.get(i).and_then(|p| p.first().copied());
            let depth = probe.map_or(0, |pt| polys.iter().enumerate().filter(|(j, q)| *j != i && cadcraft_geom::point_in_polygon(q, pt)).count());
            if depth % 2 == 0 { g.area().abs() } else { -g.area().abs() }
        })
        .sum()
}
