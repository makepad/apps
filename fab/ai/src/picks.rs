//! `fab.select`: what the person pointed at in the 3D view, each pick also a chip on their chat
//! line, read and set by the AI so it can show what it means. A pick says what to write (an
//! edit's binding, the statement that joins two edits at a crease, the value sites that size or
//! round them), what it is (builder, size, the side pointed at, a crease's angle and radius, the
//! wall there) and where (point and normal in the model frame). Picks are view state, not
//! document: after each build they are described again by their names, and a pick whose solid is
//! gone drops with a note.
//!
//! On a part drawn from its field a pick is an edit (the binding whose surface wins there), a
//! crease (where two edits meet: the pair, standing for the op that joins them), an edit's own
//! edges (its rounding) or a spot. On an exact part (`m.brep`) it is a face, an edge (where two
//! faces meet) or its tangent chain, each by the names a script writes for it (`b.top`,
//! `m.edge(b.top, b.front)`), found again by them after a build; or the feature a face comes
//! from. On any other part it is a feature (the smallest solid of the part round the point) or a
//! spot. The whole printed object is a body.
use crate::out::{arr, int, mm, mm3, n, obj, s, S};
use crate::surface::{add_scaled, dot, gradient, number, onto, slab, trace_field, unit, v};
use crate::{frame_scale, inspect, point_arg, str_arg, Reply, Session};
use fab_model::params::{xf_dir, xf_point, PValue};
use makepad_csg_sdf::{SdfNode, SdfOp};
use makepad_model::json::Value;
use std::sync::Arc;

type P3 = [f64; 3];

/// The tool's name, for the AI and for the view's own picks.
pub const TOOL: &str = "select";

/// How many pixels from the pointer a crease or an edge still counts as pointed at.
const NEAR_PX: f64 = 6.0;
/// Screen-space perpendicular reach (pixels) for picking a sharp edge on an exact body in Any mode.
const EDGE_ANY_PX: f64 = 9.5;
/// Screen-space perpendicular reach (pixels) for picking a sharp edge in explicit Edge / Chain mode.
const EDGE_MODE_PX: f64 = 18.0;
/// Screen-space perpendicular reach (pixels) for picking a corner vertex in Any mode (tighter than
/// `EDGE_ANY_PX` so corners snap cleanly without stealing nearby edges).
const VERTEX_ANY_PX: f64 = 7.0;
/// Screen-space perpendicular reach (pixels) for picking a corner vertex in explicit Vertex mode.
const VERTEX_MODE_PX: f64 = 20.0;
/// How far the surface's normal turns within that distance at an edit's own edge (degrees).
const EDGE_TURN: f64 = 30.0;
/// The most values a description lists per solid.
const VALUES: usize = 6;
/// The longest source line a description quotes.
const LINE_CHARS: usize = 100;
/// How far in the wall is looked for (mm).
const WALL_MAX: f64 = 400.0;

/// What a pick stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The binding whose surface wins there.
    Edit,
    /// Where two edits meet: the op that joins them.
    Crease,
    /// An edit's own edges: its rounding.
    Edges,
    /// A point on a surface.
    Spot,
    /// The smallest solid round the point, on a part not drawn from its field.
    Feature,
    /// The whole printed object.
    Body,
    /// An exact part's face.
    Face,
    /// An exact part's edge: where two faces meet.
    Edge,
    /// An exact part's edge and the edges continuing it tangent.
    Chain,
    /// An exact part's corner vertex: where three or more sharp edges meet.
    Vertex,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Edit => "edit",
            Kind::Crease => "crease",
            Kind::Edges => "edges",
            Kind::Spot => "spot",
            Kind::Feature => "feature",
            Kind::Body => "body",
            Kind::Face => "face",
            Kind::Edge => "edge",
            Kind::Chain => "chain",
            Kind::Vertex => "vertex",
        }
    }
    fn parse(t: &str) -> Option<Kind> {
        [Kind::Edit, Kind::Crease, Kind::Edges, Kind::Spot, Kind::Feature, Kind::Body, Kind::Face, Kind::Edge, Kind::Chain, Kind::Vertex].into_iter().find(|k| k.name() == t)
    }
}

/// Ray-pick filter accepted from the viewport or AI tool: either a single [`Kind`] (or `None`
/// for `"any"`), or a `+`-joined combination of `vertex`, `edge`, `face`, and `body`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RayFilter {
    Single(Option<Kind>),
    Combo { vertex: bool, edge: bool, face: bool, body: bool },
}

impl RayFilter {
    fn parse(t: &str) -> Option<Self> {
        if t == "any" {
            return Some(Self::Single(None));
        }
        if t.contains('+') {
            let (mut vertex, mut edge, mut face, mut body) = (false, false, false, false);
            for part in t.split('+') {
                match part {
                    "vertex" => vertex = true,
                    "edge" => edge = true,
                    "face" => face = true,
                    "body" => body = true,
                    _ => return None,
                }
            }
            if !vertex && !edge && !face && !body {
                return None;
            }
            return Some(match (vertex, edge, face, body) {
                (true, false, false, false) => Self::Single(Some(Kind::Vertex)),
                (false, true, false, false) => Self::Single(Some(Kind::Edge)),
                (false, false, true, false) => Self::Single(Some(Kind::Face)),
                (false, false, false, true) => Self::Single(Some(Kind::Body)),
                (true, true, true, false) => Self::Single(None),
                _ => Self::Combo { vertex, edge, face, body },
            });
        }
        Kind::parse(t).map(|k| Self::Single(Some(k)))
    }

    fn allows_vertex(self) -> bool {
        match self {
            Self::Single(None | Some(Kind::Vertex)) => true,
            Self::Combo { vertex, .. } => vertex,
            _ => false,
        }
    }

    fn allows_edge(self) -> bool {
        match self {
            Self::Single(None | Some(Kind::Edge | Kind::Chain | Kind::Crease | Kind::Edges)) => true,
            Self::Combo { edge, .. } => edge,
            _ => false,
        }
    }

    fn allows_body(self) -> bool {
        match self {
            Self::Single(Some(Kind::Body)) => true,
            Self::Combo { body, .. } => body,
            _ => false,
        }
    }

    fn vertex_px(self) -> Option<f64> {
        match self {
            Self::Single(Some(Kind::Vertex)) => Some(VERTEX_MODE_PX),
            Self::Single(None) => Some(VERTEX_ANY_PX),
            Self::Combo { vertex: true, edge: false, .. } => Some(12.0),
            Self::Combo { vertex: true, edge: true, .. } => Some(VERTEX_ANY_PX),
            _ => None,
        }
    }

    fn edge_px(self) -> Option<f64> {
        match self {
            Self::Single(Some(Kind::Edge | Kind::Chain | Kind::Crease | Kind::Edges)) => Some(EDGE_MODE_PX),
            Self::Single(None) => Some(EDGE_ANY_PX),
            Self::Combo { edge: true, face: false, body: false, .. } => Some(EDGE_MODE_PX),
            Self::Combo { edge: true, .. } => Some(EDGE_ANY_PX),
            _ => None,
        }
    }
}

/// An exact pick's selector as the names it is made of, to write it with the names another place
/// in the code has for its parts ([`Written::text`]): a script fn's code names them its own way.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// The id of each part its names come from, by the key of the part's step.
    pub parts: std::collections::HashMap<makepad_csg_graph::Key, String>,
    /// Direct Path references for the parts this selector uses in their original scope.
    pub sides: std::collections::HashMap<makepad_csg_graph::Key, Vec<Option<String>>>,
    pub names: WrittenNames,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WrittenNames {
    Face(makepad_csg_graph::edges::FaceName),
    /// `m.edge(a, b)`: its two faces, the point near it, the chain.
    Edge([makepad_csg_graph::edges::FaceName; 2], Option<P3>, bool),
    /// `{near: [x y z]}` (with optional `chain: true`): fallback sharp edge without top-level writable face names.
    EdgeNear(P3, bool),
    /// `m.vertex(f1, f2, f3)`: its meeting faces and optional disambiguating point.
    Vertex(Vec<makepad_csg_graph::edges::FaceName>, Option<P3>),
}

impl Written {
    fn new(b: &fab_model::eval::ExactBody, names: WrittenNames) -> Written {
        fn origins(n: &makepad_csg_graph::edges::FaceName, out: &mut Vec<makepad_csg_graph::Key>) {
            use makepad_csg_graph::edges::Role;
            out.push(n.origin);
            match &n.role {
                Role::Inner(Some(outer)) => origins(outer, out),
                Role::Blend(a, c) => {
                    origins(a, out);
                    origins(c, out);
                }
                Role::Corner(round) => round.iter().for_each(|x| origins(x, out)),
                _ => {}
            }
        }
        let mut keys = Vec::new();
        match &names {
            WrittenNames::Face(f) => origins(f, &mut keys),
            WrittenNames::Edge([a, c], ..) => {
                origins(a, &mut keys);
                origins(c, &mut keys);
            }
            WrittenNames::EdgeNear(..) => {}
            WrittenNames::Vertex(fs, _) => fs.iter().for_each(|f| origins(f, &mut keys)),
        }
        let parts: std::collections::HashMap<_, _> = keys.into_iter().filter_map(|k| Some((k, b.parts.get(&k)?.clone()))).collect();
        let sides = parts.keys().filter_map(|k| Some((*k, b.sides.get(k)?.clone()))).collect();
        Written { parts, sides, names }
    }

    /// The selector with each part's id written as `name` gives it. Err: the id of a part `name`
    /// gives none for.
    pub fn text(&self, name: impl Fn(&str) -> Option<String>) -> Result<String, String> {
        let mut parts = std::collections::HashMap::new();
        let mut sides = std::borrow::Cow::Borrowed(&self.sides);
        for (key, id) in &self.parts {
            let local = name(id).ok_or_else(|| id.clone())?;
            if local != *id && sides.contains_key(key) {
                sides.to_mut().remove(key);
            }
            parts.insert(*key, local);
        }
        Ok(match &self.names {
            WrittenNames::Face(f) => inspect::written(f, &parts, &sides),
            WrittenNames::Edge([a, c], near, chain) => {
                let mut pair = [inspect::written(a, &parts, &sides), inspect::written(c, &parts, &sides)];
                pair.sort();
                inspect::edge_text(&pair[0], &pair[1], *near, *chain)
            }
            WrittenNames::EdgeNear(near, chain) => inspect::edge_near_text(*near, *chain),
            WrittenNames::Vertex(fs, near) => {
                let mut names: Vec<String> = fs.iter().map(|f| inspect::written(f, &parts, &sides)).collect();
                names.sort();
                names.dedup();
                inspect::vertex_text(&names, *near)
            }
        })
    }
}

/// An exact part's face, edge or corner vertex as a script names it, and how a pick finds it
/// again after a build: a face's name (`b.top`), an edge's two faces, or a vertex's meeting faces.
#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    Face(String),
    FaceNear(P3),
    Edge([String; 2]),
    EdgeNear(P3),
    Vertex(Vec<String>),
}

/// Compact triangle surface of a picked or hovered exact face, in the solid's model frame (mm).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceSurface {
    pub positions: Vec<P3>,
    pub indices: Vec<u32>,
}

/// One pick.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// Its name while it lasts (`p3`): what the chat's chip and `remove` say.
    pub id: String,
    pub kind: Kind,
    /// The printed object it is on (`instance/object`).
    pub object: String,
    /// The solid this pick resolves on (`instance/solid`). For a whole-part pick this is `object`.
    pub on: String,
    /// The solids it names (`instance/solid`): two for a crease, else one.
    pub solids: Vec<String>,
    /// Where it was pointed at, in `on`'s model frame: the point and the outward normal.
    pub at: Option<(P3, P3)>,
    /// The first solid's box in the model frame, to draw a pick without a point.
    pub bounds: Option<(P3, P3)>,
    /// The chip's words.
    pub label: String,
    /// What to write: the bindings, the statements and the value sites.
    pub write: Vec<String>,
    /// What it is.
    pub what: String,
    /// On an exact part, what a script writes for it: `b.top`, `m.edge(b.top, b.front)`.
    pub selector: Option<String>,
    /// The same as the names it is made of, to write it where the code names its parts otherwise.
    pub written: Option<Written>,
    /// How it is found again after a build, on an exact part.
    pub named: Option<Named>,
    /// What the view draws of it, in `on`'s model frame: an edge's curve, a face's outline.
    pub outline: Vec<Vec<P3>>,
    /// On an exact face pick, the face's own triangle mesh in `on`'s model frame (mm) so the
    /// viewport can highlight the face surface itself rather than its boundary edges.
    pub surface: Option<Arc<FaceSurface>>,
    /// On a part drawn from its field, the features the view tints and how strongly
    /// ([`makepad_csg_sdf::SdfNode::Id`]): an edit's, or a crease's two at half.
    pub tint: Vec<(u32, f32)>,
    /// A crease's way at its point (model frame, unit): the view draws a short tick along it.
    pub tick: Option<(P3, P3)>,
    /// True when this face pick lands on an editable fillet/chamfer bevel step so the UI can
    /// re-open the direct bidirectional Edge Bevel gizmo on it.
    pub editable_bevel: bool,
}

impl Pick {
    /// What the model is told with the person's line.
    pub fn detail(&self) -> String {
        let mut out = format!("write: {}. {}", self.write.join("; "), self.what);
        if self.on != self.object {
            out.push_str(&format!(" Picked on step `{}`.", short(&self.on)));
        }
        if let Some((p, nm)) = self.at {
            out.push_str(&format!(" At [{:.2} {:.2} {:.2}] mm, normal [{:.3} {:.3} {:.3}], in {}'s model frame (Y up).", p[0], p[1], p[2], nm[0], nm[1], nm[2], self.on));
        }
        out
    }

    fn value(&self) -> S {
        let mut f = vec![("id", s(&self.id)), ("kind", s(self.kind.name())), ("label", s(&self.label)), ("object", s(&self.object)), ("solids", arr(self.solids.iter().map(s))), ("write", arr(self.write.iter().map(s))), ("what", s(&self.what))];
        if self.on != self.object {
            f.push(("on", s(&self.on)));
        }
        if let Some(sel) = &self.selector {
            f.push(("select", s(sel)));
        }
        if let Some((p, nm)) = self.at {
            f.push(("point", mm3(p)));
            f.push(("normal", arr(nm.iter().map(|x| n(*x)))));
        }
        obj(f)
    }
}

/// The viewport's installed step surface hit, in the step's model frame (mm).
#[derive(Clone, Debug)]
pub struct ViewHit {
    pub object: String,
    pub on: String,
    pub at: P3,
    pub normal: P3,
    /// Model displacement per plate mm along the viewing ray.
    pub dir: P3,
    pub depth: f64,
    /// Model mm per pixel at the hit.
    pub pixel: f64,
}

/// Private host operations for the person's view.
pub enum ViewPick {
    Point { hit: Option<ViewHit>, kind: String, gesture: Gesture, edge_loop: bool },
    Select(Value),
    Retain(Option<String>),
}

#[derive(Clone, Copy)]
pub enum Gesture {
    Click { add: bool },
    Hover,
    Along,
}

/// The picks of the document on the bed.
#[derive(Default)]
pub struct Picks {
    pub list: Vec<Pick>,
    /// Moves whenever the list or a pick's description changes.
    pub rev: u64,
    next: u64,
    /// The build they were described on, and the document.
    on: Option<Arc<fab_model::eval::Evaluated>>,
    switched: u64,
    /// The picks a build dropped since the AI last read them: why.
    dropped: Vec<String>,
    /// The exact bodies read on the build `on`, by resolved solid (`None`: not exact).
    exact: Vec<(String, Option<Arc<fab_model::eval::ExactBody>>)>,
    /// Cached per-triangle face meshes read on the build `on`, by resolved solid.
    exact_meshes: Vec<(String, Option<Arc<(Arc<makepad_csg_graph::TriMesh>, Arc<Vec<u32>>)>>)>,
    /// Those read on the build before, until the picks follow the newer one: what a renamed
    /// solid's key was called.
    before: Vec<(String, Option<Arc<fab_model::eval::ExactBody>>)>,
    /// Face surface extracted by the most recent `Gesture::Hover` query (taken once by the host
    /// to avoid JSON-serializing triangle arrays on every pointer move).
    pub last_hover_surface: Option<Arc<FaceSurface>>,
}

/// What is asked for: a pick named by the AI, or by the view's ray.
#[derive(Clone, Debug)]
struct Want {
    kind: Kind,
    on: String,
    solids: Vec<String>,
    /// A point in `on`'s model frame to snap onto its surface.
    at: Option<P3>,
    /// On the exact solid `on`, the face or edge by its names.
    named: Option<Named>,
    /// When Alt edge-loop picking expanded an exact sharp edge into its loop, the ordered edge
    /// IDs on `on`'s `ExactBody` (clicked seed edge last). Empty for ordinary single picks.
    loop_edges: Vec<u32>,
}

/// One Id of a field at a point: its tag, its subtree's distance (the field's frame), the tags
/// round it (outermost first), the Combines above it (their address, which operand, op, blend),
/// and its subtree in the field's frame.
struct IdAt {
    id: u32,
    d: f64,
    within: Vec<u32>,
    joins: Vec<(usize, usize, SdfOp, f64)>,
    node: SdfNode,
}

/// True when `edge_id` is a longitudinal boundary edge between bevel face `face_id` and one of
/// its own `Role::Blend` / `Role::Corner` parent faces (NOT a cross-corner miter/arc edge where
/// two sibling bevel faces of the same step meet).
fn is_bevel_face_own_edge(b: &fab_model::eval::ExactBody, edge_id: u32, face_id: u32) -> bool {
    use makepad_csg_graph::edges::Role;
    let Some(edge) = b.edges.iter().find(|e| e.id == edge_id) else { return false };
    if edge.faces.len() != 2 || !edge.faces.contains(&face_id) {
        return false;
    }
    let Some(&other_id) = edge.faces.iter().find(|&&f| f != face_id) else { return false };
    let Some(face) = b.faces.iter().find(|f| f.id == face_id) else { return false };
    let Some(other) = b.faces.iter().find(|f| f.id == other_id) else { return false };
    let face_blend_origin = face
        .names
        .iter()
        .find_map(|n| matches!(n.role, Role::Blend(..) | Role::Corner(..)).then_some(n.origin));
    if let Some(orig) = face_blend_origin {
        let other_same_blend = other
            .names
            .iter()
            .any(|n| n.origin == orig && matches!(n.role, Role::Blend(..)));
        if other_same_blend {
            return false;
        }
    }
    face.names.iter().any(|n| match &n.role {
        Role::Blend(a, c) => other.names.iter().any(|o| o == a.as_ref() || o == c.as_ref()),
        Role::Corner(round) => other.names.iter().any(|o| round.iter().any(|r| o == r)),
        _ => false,
    })
}

/// The solid face `face` of exact solid `on` comes from: the part of the name a pick
/// takes (`b` of `b.top`, the fillet of a blend), else of its outermost part's name (an
/// anonymous one).
fn exact_feature(b: &fab_model::eval::ExactBody, face: u32, on: &str) -> Option<String> {
    let names = &b.faces.iter().find(|f| f.id == face)?.names;
    let outer = || names.iter().filter_map(|n| b.order.iter().position(|k| *k == n.origin)).min().map(|i| b.order[i]);
    let key = inspect::face_names(b, face).first().map(|n| n.origin).or_else(outer)?;
    let id = b.parts.get(&key)?;
    Some(match on.rsplit_once('/') {
        Some((instance, _)) => fab_model::program::part_id(instance, id),
        None => id.clone(),
    })
}

/// A selector as `fab.exact` writes it: a face's name (`b.top`), `m.edge(a, b)`, or
/// `m.vertex(a, b, c)` with options (`{near: [x y z] chain: true}`): the names, the chain, the point near.
fn parse_selector(text: &str) -> Result<(Named, bool, Option<P3>), String> {
    let parse_near = |options: &str| -> Result<Option<P3>, String> {
        match options.find("near:") {
            Some(i) => {
                let rest = &options[i + 5..];
                let open = rest.find('[').ok_or("`near:` is a point: [x y z]")?;
                let close = rest.find(']').ok_or("`near:` is a point: [x y z]")?;
                let xs: Vec<f64> = rest[open + 1..close].split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).map(|x| x.trim_end_matches("mm").parse::<f64>()).collect::<Result<_, _>>().map_err(|_| "`near:` is a point: [x y z] in mm")?;
                match xs[..] {
                    [x, y, z] => Ok(Some([x, y, z])),
                    _ => Err("`near:` is a point: [x y z]".into()),
                }
            }
            None => Ok(None),
        }
    };
    fn split_args(inner: &str) -> Vec<&str> {
        let (mut args, mut depth, mut from) = (Vec::new(), 0i32, 0);
        for (i, c) in inner.char_indices() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    args.push(inner[from..i].trim());
                    from = i + 1;
                }
                _ => {}
            }
        }
        args.push(inner[from..].trim());
        args
    }
    let t = text.trim();
    if t.starts_with('{') && t.ends_with('}') {
        if let Some(near) = parse_near(t)? {
            let chain = t
                .split(|c: char| c == ',' || c == '{' || c == '}' || c.is_whitespace())
                .collect::<Vec<_>>()
                .windows(2)
                .any(|w| w[0] == "chain:" && w[1] == "true");
            return Ok((Named::Vertex(Vec::new()), chain, Some(near)));
        }
    }
    if let Some(inner) = t.strip_prefix("m.vertex(").and_then(|r| r.strip_suffix(')')) {
        let args = split_args(inner);
        let mut faces: Vec<String> = Vec::new();
        let mut options = "";
        for a in args {
            if a.is_empty() {
                continue;
            }
            if a.starts_with('{') {
                options = a;
            } else if let Some(list) = a.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                let (mut cur, mut depth, mut from) = (Vec::new(), 0i32, 0);
                for (i, c) in list.char_indices() {
                    match c {
                        '(' | '[' | '{' => depth += 1,
                        ')' | ']' | '}' => depth -= 1,
                        ch if depth == 0 && (ch == ',' || ch.is_whitespace()) => {
                            let part = list[from..i].trim();
                            if !part.is_empty() {
                                cur.push(part.to_string());
                            }
                            from = i + 1;
                        }
                        _ => {}
                    }
                }
                let tail = list[from..].trim();
                if !tail.is_empty() {
                    cur.push(tail.to_string());
                }
                faces.extend(cur);
            } else {
                faces.push(a.to_string());
            }
        }
        if faces.len() < 3 {
            return Err(format!("`m.vertex(a, b, c)` names at least three faces: `{t}`"));
        }
        faces.sort();
        faces.dedup();
        return Ok((Named::Vertex(faces), false, parse_near(options)?));
    }
    let Some(inner) = t.strip_prefix("m.edge(").and_then(|r| r.strip_suffix(')')) else {
        if t.is_empty() || t.contains(char::is_whitespace) && !t.contains('(') {
            return Err(format!("'select' is a face's name (`b.top`), `m.edge(a, b)` or `m.vertex(a, b, c)`, not `{t}`"));
        }
        return Ok((Named::Face(t.to_string()), false, None));
    };
    let args = split_args(inner);
    let (a, b) = match args[..] {
        [a, b] | [a, b, _] if !a.is_empty() && !b.is_empty() => (a, b),
        _ => return Err(format!("`m.edge(a, b)` names two faces: `{t}`")),
    };
    let mut pair = [a.to_string(), b.to_string()];
    pair.sort();
    let options = args.get(2).copied().unwrap_or("");
    let chain = options.split(|c: char| c == ',' || c == '{' || c == '}' || c.is_whitespace()).collect::<Vec<_>>().windows(2).any(|w| w[0] == "chain:" && w[1] == "true");
    Ok((Named::Edge(pair), chain, parse_near(options)?))
}

/// How far `p` is from a polyline.
pub(crate) fn polyline_distance(points: &[P3], p: P3) -> f64 {
    if let [only] = points {
        return dot(sub(p, *only), sub(p, *only)).sqrt();
    }
    points
        .windows(2)
        .map(|w| {
            let ab = sub(w[1], w[0]);
            let t = (dot(sub(p, w[0]), ab) / dot(ab, ab).max(1e-30)).clamp(0.0, 1.0);
            let q = add_scaled(w[0], ab, t);
            dot(sub(p, q), sub(p, q)).sqrt()
        })
        .fold(f64::MAX, f64::min)
}

/// Closest perpendicular distance from a 3D ray `o + t * d` (`|d| = 1`, `t > 0`) to a polyline,
/// returning `(perp_dist, t_along_ray, closest_point_on_polyline)`.
fn ray_to_polyline(o: P3, d: P3, points: &[P3]) -> Option<(f64, f64, P3)> {
    let eval_pt = |q: P3| -> Option<(f64, f64, P3)> {
        let pq = sub(q, o);
        let t = dot(pq, d);
        if t <= 0.0 {
            return None;
        }
        let perp = sub(pq, [d[0] * t, d[1] * t, d[2] * t]);
        Some((dot(perp, perp).sqrt(), t, q))
    };
    if let [only] = points {
        return eval_pt(*only);
    }
    let mut best: Option<(f64, f64, P3)> = None;
    for w in points.windows(2) {
        let a = w[0];
        let ab = sub(w[1], a);
        let p0 = sub(a, o);
        let p0_t = dot(p0, d);
        let ab_t = dot(ab, d);
        let p0_perp = sub(p0, [d[0] * p0_t, d[1] * p0_t, d[2] * p0_t]);
        let ab_perp = sub(ab, [d[0] * ab_t, d[1] * ab_t, d[2] * ab_t]);
        let ab_perp2 = dot(ab_perp, ab_perp);
        let cand = if ab_perp2 > 1e-24 {
            let u = (-dot(p0_perp, ab_perp) / ab_perp2).clamp(0.0, 1.0);
            eval_pt(add_scaled(a, ab, u))
        } else {
            // Segment is parallel to the view ray: pick the nearer visible endpoint.
            match (eval_pt(a), eval_pt(w[1])) {
                (Some(ca), Some(cb)) => Some(if ca.1 <= cb.1 { ca } else { cb }),
                (Some(c), None) | (None, Some(c)) => Some(c),
                (None, None) => None,
            }
        };
        if let Some(c) = cand {
            if best.is_none_or(|b| c.0 < b.0 - 1e-9 || ((c.0 - b.0).abs() <= 1e-9 && c.1 < b.1)) {
                best = Some(c);
            }
        }
    }
    best
}

/// Perpendicular distance from a 3D ray `o + t * d` (`|d| = 1`, `t > 0`) to point `q`, returning
/// `(perp_dist, t_along_ray)`.
fn ray_to_point(o: P3, d: P3, q: P3) -> Option<(f64, f64)> {
    let pq = sub(q, o);
    let t = dot(pq, d);
    if t <= 0.0 {
        return None;
    }
    let perp = sub(pq, [d[0] * t, d[1] * t, d[2] * t]);
    Some((dot(perp, perp).sqrt(), t))
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The node `inner` under the move, copies or warp `w` stands for.
fn rewrap(w: &SdfNode, inner: SdfNode) -> SdfNode {
    match w {
        SdfNode::Transform { at, rotate, scale, .. } => SdfNode::Transform { at: *at, rotate: *rotate, scale: *scale, of: Box::new(inner) },
        SdfNode::Instance { places, .. } => SdfNode::Instance { places: places.clone(), of: Box::new(inner) },
        SdfNode::Deform { deform, .. } => SdfNode::deform(*deform, inner),
        _ => inner,
    }
}

/// Every Id of field `root` read at `p`. Per pick, not per frame: a subtree is copied per Id
/// above it.
fn ids_at(root: &SdfNode, p: P3) -> Vec<IdAt> {
    fn walk<'a>(n: &'a SdfNode, wraps: &mut Vec<&'a SdfNode>, within: &mut Vec<u32>, joins: &mut Vec<(usize, usize, SdfOp, f64)>, p: P3, out: &mut Vec<IdAt>) {
        match n {
            SdfNode::Id { id, of } => {
                let node = wraps.iter().rev().fold(n.clone(), |inner, w| rewrap(w, inner));
                out.push(IdAt { id: *id, d: makepad_csg_sdf::distance(&node, v(p)), within: within.clone(), joins: joins.clone(), node });
                within.push(*id);
                walk(of, wraps, within, joins, p, out);
                within.pop();
            }
            SdfNode::Transform { of, .. } | SdfNode::Instance { of, .. } | SdfNode::Deform { of, .. } => {
                wraps.push(n);
                walk(of, wraps, within, joins, p, out);
                wraps.pop();
            }
            SdfNode::Combine { op, blend, of } => {
                for (k, c) in of.iter().enumerate() {
                    joins.push((n as *const SdfNode as usize, k, *op, *blend));
                    walk(c, wraps, within, joins, p, out);
                    joins.pop();
                }
            }
            SdfNode::Material { of, .. } | SdfNode::Bone { of, .. } | SdfNode::Shell { of, .. } | SdfNode::Round { of, .. } | SdfNode::Sculpt { of, .. } | SdfNode::Clay { of, .. } | SdfNode::Texture { of, .. } => walk(of, wraps, within, joins, p, out),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(root, &mut Vec::new(), &mut Vec::new(), &mut Vec::new(), p, &mut out);
    out
}

/// What a field shows at a surface point: the edit that wins, the nearest other edit with how far
/// its surface is, the op joining the two (op and blend), and whether the surface turns sharply
/// within `tol` there (an edit's own edge).
struct FieldAt {
    winner: Option<u32>,
    runner: Option<(u32, f64)>,
    joint: Option<(SdfOp, f64)>,
    /// The two edits' own outward normals at the point.
    normals: Option<(P3, P3)>,
    sharp: bool,
}

fn field_at(root: &SdfNode, p: P3, normal: P3, tol: f64) -> FieldAt {
    let winner = makepad_csg_sdf::distance_id(root, v(p)).1;
    let ids = ids_at(root, p);
    let w = winner.and_then(|w| ids.iter().find(|e| e.id == w));
    let runner = w.and_then(|w| ids.iter().filter(|e| e.id != w.id && !w.within.contains(&e.id)).min_by(|a, b| a.d.abs().total_cmp(&b.d.abs())));
    let joint = match (w, runner) {
        (Some(w), Some(r)) => w.joins.iter().zip(&r.joins).take_while(|(a, b)| a.0 == b.0).find(|(a, b)| a.1 != b.1).map(|(a, _)| (a.2, a.3)),
        _ => None,
    };
    let normals = match (w, runner) {
        (Some(w), Some(r)) => match (unit(gradient(&w.node, p)), unit(gradient(&r.node, p))) {
            // a cutter's surface faces into its hole
            (Some(a), Some(b)) => Some((a, if matches!(joint, Some((SdfOp::Difference, _))) { b.map(|x| -x) } else { b })),
            _ => None,
        },
        _ => None,
    };
    // An edge of the winner's own: round the point, at `tol`, the surface (still the winner's)
    // faces another way.
    let sharp = winner.is_some() && {
        let side = unit(if normal[0].abs() < 0.9 { [0.0, -normal[2], normal[1]] } else { [normal[2], 0.0, -normal[0]] }).unwrap_or([1.0, 0.0, 0.0]);
        let other = [normal[1] * side[2] - normal[2] * side[1], normal[2] * side[0] - normal[0] * side[2], normal[0] * side[1] - normal[1] * side[0]];
        (0..8).any(|k| {
            let a = k as f64 * std::f64::consts::FRAC_PI_4;
            let q = onto(root, add_scaled(add_scaled(p, side, tol * a.cos()), other, tol * a.sin()));
            makepad_csg_sdf::distance_id(root, v(q)).1 == winner && unit(gradient(root, q)).is_some_and(|m| dot(m, normal).clamp(-1.0, 1.0).acos().to_degrees() > EDGE_TURN)
        })
    };
    FieldAt { winner, runner: runner.map(|r| (r.id, r.d)), joint, normals, sharp }
}

/// How far into field `root` the wall at `p` goes along `-normal` (mm), when it ends in reach.
fn wall(root: &SdfNode, p: P3, normal: P3) -> Option<f64> {
    let mut t = 1e-3;
    while t < WALL_MAX {
        let d = makepad_csg_sdf::distance(root, v(add_scaled(p, normal, -t)));
        if d > 0.0 {
            return Some(t);
        }
        t += d.abs().max(1e-2);
    }
    None
}

/// The side of box `lo..hi` a point on it with outward `normal` is on, in words: "its top (+Y),
/// toward its -X end".
fn side_words(lo: P3, hi: P3, p: P3, normal: P3) -> String {
    const AXES: [char; 3] = ['X', 'Y', 'Z'];
    let k = (0..3).max_by(|a, b| normal[*a].abs().total_cmp(&normal[*b].abs())).unwrap();
    let up = normal[k] >= 0.0;
    let face = match (k, up) {
        (1, true) => "top (+Y)".to_string(),
        (1, false) => "bottom (-Y)".to_string(),
        (0, true) => "+X side".to_string(),
        (0, false) => "-X side".to_string(),
        (_, true) => "+Z side (front)".to_string(),
        (_, false) => "-Z side (back)".to_string(),
    };
    let toward: Vec<String> = (0..3)
        .filter(|a| *a != k && hi[*a] - lo[*a] > 1e-6)
        .filter_map(|a| {
            let f = (p[a] - lo[a]) / (hi[a] - lo[a]);
            if f < 1.0 / 3.0 {
                Some(format!("-{}", AXES[a]))
            } else if f > 2.0 / 3.0 {
                Some(format!("+{}", AXES[a]))
            } else {
                None
            }
        })
        .collect();
    match toward.as_slice() {
        [] => format!("its {face}, near the middle"),
        [one] => format!("its {face}, toward its {one} end"),
        _ => format!("its {face}, toward its {} corner", toward.join(" ")),
    }
}

/// What a description says of one solid.
pub(crate) struct Facts {
    pub(crate) id: String,
    pub(crate) short: String,
    pub(crate) builder: String,
    /// `file:line` and the line itself.
    statement: Option<(String, String)>,
    bounds: Option<(P3, P3)>,
    values: Vec<String>,
    /// The solid it is part of, then that one's, outward.
    pub(crate) parents: Vec<String>,
    /// The printed object it is in, and that part's index on the plate.
    object: String,
    part: usize,
    /// Its feature's id in its part's field ([`makepad_csg_sdf::part_id`]).
    tag: u32,
}

fn short(id: &str) -> &str {
    id.rsplit_once('/').map_or(id, |(_, s)| s)
}

fn value_text(p: &fab_model::params::Param) -> Option<String> {
    let r = |x: f64| (x * 1000.0).round() / 1000.0;
    let v = match &p.value {
        PValue::Num(x) => format!("{}{}", r(*x), p.unit),
        PValue::Bool(b) => format!("{b}"),
        PValue::Choice(i) => p.choices.get(*i).map(|c| c.1.clone())?,
        PValue::Point(c) => format!("[{}]", c.iter().map(|x| format!("{}{}", r(*x), p.unit)).collect::<Vec<_>>().join(" ")),
        PValue::Profile(_) => return None,
    };
    Some(format!("{} = {v}", p.key))
}

fn tol_of(pixel: Option<(f64, f64)>, depth: f64, scale: f64) -> f64 {
    let (fixed, per_depth) = pixel.unwrap_or((0.0, 0.002));
    NEAR_PX * (fixed + per_depth * depth.max(0.0)) / scale.max(1e-9)
}

impl Session {
    /// The committed solid the tool's picks were resolved on.
    pub(crate) fn build_on(&self, picks: &[&Pick]) -> Result<(&fab_model::program::Instance, usize), String> {
        let first = picks.first().ok_or("no picks to build on")?;
        if let Some(other) = picks.iter().find(|p| p.on != first.on) {
            return Err(format!("the picks are on different steps: `{}` and `{}`", first.on, other.on));
        }
        self.compiled.as_ref().ok_or("nothing is built yet")?.part(&first.on).ok_or_else(|| format!("no solid '{}'", first.on))
    }

    /// Solid `name`'s facts for a description.
    pub(crate) fn facts(&mut self, name: &str) -> Result<Facts, String> {
        let located = self.locate(name)?;
        let (ev, c) = (self.shown_last().ok_or("nothing is built yet")?, self.shown_compiled().ok_or("nothing is built yet")?);
        let (inst, i) = c.part(&located.name).ok_or_else(|| format!("no solid '{}'", located.name))?;
        let program = &inst.script.program;
        let solid = &program.solids[i];
        let statement = solid.loc.map(|(line, _)| {
            let text = self.model.state().scripts.get(&inst.script.file).and_then(|t| t.lines().nth(line.saturating_sub(1) as usize)).unwrap_or("").trim();
            let text: String = text.chars().take(LINE_CHARS).collect();
            (format!("{}:{line}", inst.script.file), text)
        });
        let mut parents = Vec::new();
        let mut at = solid.parent;
        while let Some(j) = at {
            parents.push(fab_model::program::part_id(&inst.name, &program.solids[j].id));
            at = program.solids[j].parent;
        }
        let prefix = format!("{}.", located.name);
        // its sizes first, where it is placed last
        let mut values: Vec<(bool, String)> = self.params().map(|model| model.iter().filter(|pp| pp.part == located.part).flat_map(|pp| pp.params.iter()).filter(|p| p.key.starts_with(&prefix) && !p.derived).filter_map(|p| Some((p.key[prefix.len()..].starts_with("at"), value_text(p)?))).collect()).unwrap_or_default();
        values.sort_by_key(|v| v.0);
        let values = values.into_iter().map(|v| v.1).take(VALUES).collect();
        Ok(Facts {
            short: short(&located.name).to_string(),
            builder: solid.proto.to_lowercase(),
            statement,
            bounds: located.bounds,
            values,
            parents,
            object: ev.plate.parts[located.part].object.clone(),
            part: located.part,
            tag: makepad_csg_sdf::part_id(&solid.id),
            id: located.name,
        })
    }

    /// The field part `k` is drawn from (its model frame), when it is.
    fn part_field(&self, k: usize) -> Option<SdfNode> {
        self.shown_last()?.fields.get(k)?.as_ref().map(|f| f.shape.root.clone())
    }

    /// The tags of the solids of the instance printed object `object` is in, by name.
    fn tag_names(&self, object: &str) -> Vec<(u32, String)> {
        self.shown_compiled().as_ref().and_then(|c| c.part(object)).map(|(inst, _)| inst.script.program.solids.iter().map(|s| (makepad_csg_sdf::part_id(&s.id), fab_model::program::part_id(&inst.name, &s.id))).collect()).unwrap_or_default()
    }

    /// A pick of `want` described: what to write, what it is, where.
    fn describe(&mut self, want: &Want) -> Result<Pick, String> {
        self.describe_hit(want, None)
    }

    fn describe_hit(&mut self, want: &Want, normal: Option<P3>) -> Result<Pick, String> {
        let first = self.facts(&want.solids[0])?;
        let second = match want.solids.get(1) {
            Some(b) => Some(self.facts(b)?),
            None => None,
        };
        // A feature can also belong to another printed part. The pick belongs to the part hit.
        let part = if want.on == first.object { first.part } else { self.locate(&want.on)?.part };
        let object = self.shown_last().ok_or("nothing is built yet")?.plate.parts[part].object.clone();
        // A step supplies its own surface. Field features of a whole part snap to their individual solids.
        let surface = if want.on == object { &first.id } else { &want.on };
        let root = if want.on == object { self.part_field(part) } else { None };
        let at = match (want.at, normal) {
            (Some(p), Some(n)) => Some((p, n)),
            (Some(p), None) => {
                let q = match (want.kind, &root) {
                    (Kind::Crease | Kind::Body, Some(root)) => {
                        let q = onto(root, p);
                        Some((q, unit(gradient(root, q)).unwrap_or([0.0, 1.0, 0.0])))
                    }
                    _ => self.surface_query(surface).ok().and_then(|sq| sq.nearest_model(p)),
                };
                q.or(Some((p, [0.0, 1.0, 0.0])))
            }
            (None, _) => None,
        };
        let solids: Vec<String> = std::iter::once(first.id.clone()).chain(second.as_ref().map(|b| b.id.clone())).collect();
        let wall_there = match (&root, at) {
            (Some(root), Some((p, nm))) => wall(root, p, nm),
            _ => None,
        };
        let statement = |f: &Facts| f.statement.as_ref().map_or(String::new(), |(place, text)| format!(" at {place} `{text}`"));
        let values = |f: &Facts| if f.values.is_empty() { String::new() } else { format!("; values: {}", f.values.join(", ")) };
        let size = |f: &Facts| f.bounds.map_or(String::new(), |(lo, hi)| format!(" {:.1} x {:.1} x {:.1} mm", hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]));
        let side = |f: &Facts| match (f.bounds, at) {
            (Some((lo, hi)), Some((p, nm))) => format!(" Pointed at {}.", side_words(lo, hi, p, nm)),
            _ => String::new(),
        };
        let wall_words = wall_there.map_or(String::new(), |t| format!(" The wall there is about {t:.1} mm thick along the normal."));
        // on a part drawn from its field: the edits the view lights up
        let tint = match (want.kind, &root, &second) {
            (Kind::Edit | Kind::Edges, Some(_), _) => vec![(first.tag, 1.0)],
            (Kind::Crease, Some(_), Some(b)) => vec![(first.tag, 0.5), (b.tag, 0.5)],
            _ => Vec::new(),
        };
        let mut tick = None;
        let (label, write, what) = match want.kind {
            Kind::Edit | Kind::Feature => (
                first.short.clone(),
                vec![format!("`{}`{}{}", first.short, statement(&first), values(&first))],
                format!("{} `{}`: {}{}.{}{}", if want.kind == Kind::Edit { "The edit" } else { "The feature" }, first.short, first.builder, size(&first), side(&first), wall_words),
            ),
            Kind::Edges => {
                let rounding = first.values.iter().filter(|v| v.contains(".round =") || v.contains(".radius =")).cloned().collect::<Vec<_>>();
                (
                    first.short.clone(),
                    vec![format!("`{}`{}{}", first.short, statement(&first), values(&first))],
                    format!(
                        "The edges of `{}` ({}{}): a field edit's edges round all alike, by its rounding: {}.{}",
                        first.short,
                        first.builder,
                        size(&first),
                        if rounding.is_empty() { "it has no rounding value yet (sharp)".to_string() } else { rounding.join(", ") },
                        side(&first)
                    ),
                )
            }
            Kind::Crease => {
                let b = second.as_ref().ok_or("a crease names two solids")?;
                // the statement joining them: their nearest common solid
                let joint = first.parents.iter().find(|p| b.parents.contains(p)).cloned();
                let joint_facts = match &joint {
                    Some(j) => Some(self.facts(j)?),
                    None => None,
                };
                let mut write = Vec::new();
                match &joint_facts {
                    Some(j) => write.push(format!("joined by `{}`{}{}", j.short, statement(j), values(j))),
                    None => write.push(format!("they meet in `{}`, the object's own statement", short(&first.object))),
                }
                write.push(format!("`{}`{}", first.short, statement(&first)));
                write.push(format!("`{}`{}", b.short, statement(b)));
                let mut what = format!("The crease where `{}` and `{}` meet.", first.short, b.short);
                if let (Some(root), Some((p, nm))) = (&root, at) {
                    let tol = 1e-3;
                    let f = field_at(root, p, nm, tol);
                    // along the crease: across both surfaces' normals
                    tick = f.normals.and_then(|(a, c)| unit([a[1] * c[2] - a[2] * c[1], a[2] * c[0] - a[0] * c[2], a[0] * c[1] - a[1] * c[0]])).map(|d| (p, d));
                    if let Some((op, blend)) = f.joint {
                        // a union's crease is an inner corner; a cut's and an intersection's a rim
                        let (op, shape) = match op {
                            SdfOp::Union => ("a union", "concave: rounding it is a fillet"),
                            SdfOp::Difference => ("a cut", "convex: rounding it rounds the rim"),
                            SdfOp::Intersection => ("an intersection", "convex: rounding it rounds the rim"),
                        };
                        let sharp = if blend > 0.0 { format!("blended {blend:.2} mm") } else { "sharp".to_string() };
                        what.push_str(&format!(" They are joined by {op}, {sharp}; the crease is {shape}."));
                    }
                    if let Some((a, c)) = f.normals {
                        let turn = dot(a, c).clamp(-1.0, 1.0).acos().to_degrees();
                        what.push_str(&format!(" The two surfaces meet at about {:.0} deg.", 180.0 - turn));
                    }
                }
                what.push_str(&wall_words);
                (format!("{} + {}", first.short, b.short), write, what)
            }
            Kind::Spot => (
                format!("on {}", first.short),
                vec![format!("a point on `{}`{} (a new edit goes `at:` the point)", first.short, statement(&first))],
                format!("A spot on `{}` ({}{}).{}{}", first.short, first.builder, size(&first), side(&first), wall_words),
            ),
            Kind::Body => (
                first.short.clone(),
                vec![format!("`{}`{}{}", first.short, statement(&first), values(&first))],
                format!("The whole printed object `{}` ({}{}).{}", first.short, first.builder, size(&first), wall_words),
            ),
            Kind::Face | Kind::Edge | Kind::Chain | Kind::Vertex => {
                let (label, write, what, (selector, written), outline, surface, editable_bevel, exact_at) = self.describe_exact(want, &first, want.at)?;
                return Ok(Pick { id: String::new(), kind: want.kind, object, on: want.on.clone(), solids, at: exact_at.or(at), bounds: first.bounds, label, write, what: format!("{what}{wall_words}"), selector: Some(selector), written, named: want.named.clone(), outline, surface, tint, tick, editable_bevel });
            }
        };
        // On an exact solid, build surface triangles for Feature picks (while retaining edge outlines
        // as fallback) and edge outlines for Body picks.
        let mut surface = None;
        let outline = if matches!(want.kind, Kind::Feature | Kind::Body) {
            if let Ok(Some(b)) = self.exact_topology(&want.on) {
                match want.kind {
                    Kind::Feature => {
                        let fids: Vec<u32> = b.faces.iter()
                            .filter(|f| exact_feature(&b, f.id, &want.on).as_deref() == Some(first.id.as_str()))
                            .map(|f| f.id)
                            .collect();
                        if !fids.is_empty() {
                            surface = self.exact_face_surface(&want.on, &fids);
                            b.edges.iter()
                                .filter(|e| e.faces.iter().any(|f| fids.contains(f)))
                                .take(256)
                                .map(|e| e.points.clone())
                                .collect()
                        } else {
                            Vec::new()
                        }
                    }
                    Kind::Body => {
                        let mut lines: Vec<Vec<P3>> = b.edges.iter()
                            .filter(|e| !e.smooth)
                            .take(256)
                            .map(|e| e.points.clone())
                            .collect();
                        if lines.is_empty() {
                            lines = b.edges.iter().take(256).map(|e| e.points.clone()).collect();
                        }
                        lines
                    }
                    _ => Vec::new(),
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        Ok(Pick { id: String::new(), kind: want.kind, object, on: want.on.clone(), solids, at, bounds: first.bounds, label, write, what, selector: None, written: None, named: None, outline, surface, tint, tick, editable_bevel: false })
    }

    /// Fallback corner-vertex ray pick when the ray grazes outside a silhouette corner (missing
    /// the mesh) or passes into a background part behind a foreground silhouette corner.
    fn off_mesh_vertex_at_ray(
        &mut self,
        tracer: &crate::surface::Tracer,
        from: P3,
        dir: P3,
        pixel: Option<(f64, f64)>,
        filter: RayFilter,
        max_depth: Option<f64>,
    ) -> Result<Option<Want>, String> {
        let Some(v_px) = filter.vertex_px() else {
            return Ok(None);
        };
        let ev = self.shown_last().ok_or("nothing is built yet")?;
        let candidates: Vec<(String, [[f64; 4]; 3])> = ev
            .plate
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                ev.fields.get(*i).and_then(|f| f.as_ref()).is_none()
                    && !ev.placed_handles(*i).is_some_and(|h| h.hidden)
            })
            .map(|(i, p)| (p.object.clone(), ev.model_to_plate[i]))
            .collect();
        let ortho = pixel.is_some_and(|(fixed, per_depth)| fixed > 0.0 && per_depth.abs() < 1e-12);
        let mut best: Option<(f64, f64, Want)> = None;
        for (object, to_plate) in candidates {
            let Some(b) = self.exact_topology(&object)? else { continue };
            let scale = frame_scale(&to_plate);
            let to_model = fab_model::weave::invert(&to_plate);
            let Some(d_model) = unit(xf_dir(&to_model, dir)) else { continue };
            let o_model = xf_point(&to_model, from);
            for v in inspect::exact_vertices(&b) {
                let Some((perp_m, _t_m)) = ray_to_point(o_model, d_model, v.at) else { continue };
                let plate_v = xf_point(&to_plate, v.at);
                let depth = dot(sub(plate_v, from), dir);
                if depth <= 0.0 {
                    continue;
                }
                if let Some(limit) = max_depth {
                    if depth > limit {
                        continue;
                    }
                }
                let tol = tol_of(pixel, depth, scale);
                let pixel_mm = (tol / NEAR_PX).max(1e-6);
                let px_err = perp_m / pixel_mm;
                if px_err > v_px {
                    continue;
                }
                let (sight_from, sight_dir, sight_dist) = if ortho {
                    (add_scaled(plate_v, dir, -depth), dir, depth)
                } else {
                    let to_v = sub(plate_v, from);
                    let dist_v = dot(to_v, to_v).sqrt();
                    (from, unit(to_v).unwrap_or(dir), dist_v)
                };
                if tracer.hit(sight_from, sight_dir).is_some_and(|h| h.depth < sight_dist - 1.5) {
                    continue;
                }
                let better = best.as_ref().map_or(true, |(b_px, b_d, _)| {
                    px_err < *b_px - 1e-6 || ((px_err - *b_px).abs() <= 1e-6 && depth < *b_d)
                });
                if better {
                    let faces = inspect::vertex_faces(&b, &v).unwrap_or_default();
                    let w = Want {
                        kind: Kind::Vertex,
                        on: object.clone(),
                        solids: vec![object.clone()],
                        at: Some(v.at),
                        named: Some(Named::Vertex(faces)),
                        loop_edges: Vec::new(),
                    };
                    best = Some((px_err, depth, w));
                }
            }
        }
        Ok(best.map(|(_, _, w)| w))
    }

    /// Fallback sharp-edge ray pick when the ray grazes just outside an outer silhouette edge
    /// (missing the mesh) or passes into a background part behind a foreground silhouette edge.
    fn off_mesh_edge_at_ray(
        &mut self,
        tracer: &crate::surface::Tracer,
        from: P3,
        dir: P3,
        pixel: Option<(f64, f64)>,
        filter: RayFilter,
        max_depth: Option<f64>,
        edge_loop: bool,
    ) -> Result<Option<Want>, String> {
        let Some(mut e_px) = filter.edge_px() else {
            return Ok(None);
        };
        if edge_loop {
            e_px = e_px.max(EDGE_MODE_PX);
        }
        let ev = self.shown_last().ok_or("nothing is built yet")?;
        let candidates: Vec<(String, [[f64; 4]; 3])> = ev
            .plate
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                ev.fields.get(*i).and_then(|f| f.as_ref()).is_none()
                    && !ev.placed_handles(*i).is_some_and(|h| h.hidden)
            })
            .map(|(i, p)| (p.object.clone(), ev.model_to_plate[i]))
            .collect();
        let ortho = pixel.is_some_and(|(fixed, per_depth)| fixed > 0.0 && per_depth.abs() < 1e-12);
        let mut best: Option<(f64, f64, String, u32, P3, P3)> = None;
        for (object, to_plate) in candidates {
            let Some(b) = self.exact_topology(&object)? else { continue };
            let scale = frame_scale(&to_plate);
            let to_model = fab_model::weave::invert(&to_plate);
            let Some(d_model) = unit(xf_dir(&to_model, dir)) else { continue };
            let o_model = xf_point(&to_model, from);
            for e in b.edges.iter().filter(|e| !e.smooth && e.size >= 1e-6 && e.points.len() >= 2) {
                let Some((perp_m, _t_m, q_model)) = ray_to_polyline(o_model, d_model, &e.points) else { continue };
                let plate_q = xf_point(&to_plate, q_model);
                let depth = dot(sub(plate_q, from), dir);
                if depth <= 0.0 {
                    continue;
                }
                if let Some(limit) = max_depth {
                    if depth > limit {
                        continue;
                    }
                }
                let tol = tol_of(pixel, depth, scale);
                let pixel_mm = (tol / NEAR_PX).max(1e-6);
                let px_err = perp_m / pixel_mm;
                if px_err > e_px {
                    continue;
                }
                let (sight_from, sight_dir, sight_dist) = if ortho {
                    (add_scaled(plate_q, dir, -depth), dir, depth)
                } else {
                    let to_q = sub(plate_q, from);
                    let dist_q = dot(to_q, to_q).sqrt();
                    (from, unit(to_q).unwrap_or(dir), dist_q)
                };
                if tracer.hit(sight_from, sight_dir).is_some_and(|h| h.depth < sight_dist - 1.5) {
                    continue;
                }
                let better = best.as_ref().map_or(true, |(b_px, b_d, ..)| {
                    px_err < *b_px - 1e-6 || ((px_err - *b_px).abs() <= 1e-6 && depth < *b_d)
                });
                if better {
                    best = Some((px_err, depth, object.clone(), e.id, q_model, d_model));
                }
            }
        }
        let Some((_, _, object, eid, q_model, d_model)) = best else { return Ok(None) };
        let Some(b) = self.exact_topology(&object)? else { return Ok(None) };
        let is_blend_face = |fid: u32| {
            b.faces
                .iter()
                .find(|f| f.id == fid)
                .is_some_and(|f| f.names.iter().any(|n| matches!(n.role, makepad_csg_graph::edges::Role::Blend(..))))
        };
        let edge_of = |id: u32| {
            let e = b.edges.iter().find(|e| e.id == id)?;
            let pair = inspect::edge_pair(&b, e)?;
            let blends = e.faces.iter().filter(|&&f| is_blend_face(f)).count();
            Some((blends, pair))
        };
        let chain = self
            .eval
            .object_exact_at(&object, q_model, 1e-2)?
            .map(|a| a.chain)
            .filter(|c| c.contains(&eid))
            .unwrap_or_else(|| vec![eid]);
        let chained = chain.len() > 1;
        let loop_edges = if edge_loop {
            inspect::exact_edge_loop(&b, eid, None, Some(d_model))
        } else {
            Vec::new()
        };
        let loop_is_chain = !loop_edges.is_empty()
            && chained
            && loop_edges.len() == chain.len()
            && loop_edges.iter().all(|id| chain.contains(id));
        let use_chain = if edge_loop {
            loop_is_chain || filter == RayFilter::Single(Some(Kind::Chain))
        } else {
            chained || filter == RayFilter::Single(Some(Kind::Chain))
        };
        let edge_pair = if use_chain && chained {
            chain
                .iter()
                .filter_map(|&id| edge_of(id))
                .min_by(|a, c| a.0.cmp(&c.0).then_with(|| a.1.cmp(&c.1)))
                .map(|(_, pair)| pair)
        } else {
            edge_of(eid).map(|(_, pair)| pair)
        };
        let named = match edge_pair {
            Some(pair) => Named::Edge(pair),
            None => {
                let Some(e) = b.edges.iter().find(|e| e.id == eid) else { return Ok(None) };
                Named::EdgeNear(e.at)
            }
        };
        let out_kind = if use_chain { Kind::Chain } else { Kind::Edge };
        Ok(Some(Want {
            kind: out_kind,
            on: object.clone(),
            solids: vec![object],
            at: Some(q_model),
            named: Some(named),
            loop_edges,
        }))
    }

    /// What the view's ray (plate frame) points at, as `filter` asks (`Single(None)`: as it lands).
    /// `pixel`: plate mm per pixel at the eye and per mm of depth.
    fn want_at_ray(&mut self, from: P3, dir: P3, pixel: Option<(f64, f64)>, filter: RayFilter, edge_loop: bool) -> Result<Option<Want>, String> {
        let tracer = self.tracer()?;
        let Some(hit) = tracer.hit(from, dir) else {
            if edge_loop && filter.allows_edge() {
                if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, None, true)? {
                    return Ok(Some(w));
                }
                return self.off_mesh_vertex_at_ray(&tracer, from, dir, pixel, filter, None);
            }
            if let Some(w) = self.off_mesh_vertex_at_ray(&tracer, from, dir, pixel, filter, None)? {
                return Ok(Some(w));
            }
            return self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, None, false);
        };
        let ev = self.shown_last().ok_or("nothing is built yet")?;
        let to_plate = ev.fields.get(hit.part).and_then(|f| f.as_ref()).map_or(ev.model_to_plate[hit.part], |f| f.to_printer);
        let tol = tol_of(pixel, hit.depth, frame_scale(&to_plate));
        let at = Some(hit.point);
        let want = |kind, solids| Want { kind, on: hit.object.clone(), solids, at, named: None, loop_edges: Vec::new() };
        let body = want(Kind::Body, vec![hit.object.clone()]);
        if filter == RayFilter::Single(Some(Kind::Body)) {
            return Ok(Some(body));
        }
        let Some(root) = self.part_field(hit.part) else {
            // an exact part: its faces and edges by their names
            if filter != RayFilter::Single(Some(Kind::Spot)) {
                let to_model = fab_model::weave::invert(&to_plate);
                let ray_model = unit(xf_dir(&to_model, dir)).map(|d| {
                    let o = xf_point(&to_model, from);
                    let hit_t = dot(sub(hit.point, o), d);
                    (o, d, hit_t)
                });
                match self.exact_want(&hit.object, &hit.object, hit.point, ray_model, filter, tol, edge_loop) {
                    Ok(Some(w)) => return Ok(Some(w)),
                    Ok(None) => {
                        if filter.allows_body() && self.exact_topology(&hit.object)?.is_some() {
                            if edge_loop && filter.allows_edge() {
                                if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), true)? {
                                    return Ok(Some(w));
                                }
                            }
                            if filter.allows_vertex() {
                                if let Some(w) = self.off_mesh_vertex_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5))? {
                                    return Ok(Some(w));
                                }
                            }
                            if filter.allows_edge() && !edge_loop {
                                if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), false)? {
                                    return Ok(Some(w));
                                }
                            }
                            return Ok(Some(body));
                        }
                    }
                    Err(e) => {
                        if edge_loop && filter.allows_edge() {
                            if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), true)? {
                                return Ok(Some(w));
                            }
                        }
                        if filter.allows_vertex() {
                            if let Some(w) = self.off_mesh_vertex_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5))? {
                                return Ok(Some(w));
                            }
                        }
                        if filter.allows_edge() && !edge_loop {
                            if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), false)? {
                                return Ok(Some(w));
                            }
                        }
                        return Err(e);
                    }
                }
            }
            if edge_loop && filter.allows_edge() {
                if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), true)? {
                    return Ok(Some(w));
                }
            }
            if filter.allows_vertex() {
                if let Some(w) = self.off_mesh_vertex_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5))? {
                    return Ok(Some(w));
                }
            }
            if filter.allows_edge() && !edge_loop {
                if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), false)? {
                    return Ok(Some(w));
                }
            }
            // a mesh part: the smallest of its solids round the point
            let feature = self.feature_at(hit.part, &hit.object, hit.point, tol);
            return Ok(Some(match (filter, feature) {
                (RayFilter::Single(Some(Kind::Spot)), f) => want(Kind::Spot, vec![f.unwrap_or(hit.object.clone())]),
                (RayFilter::Single(Some(Kind::Vertex)), _) => return Err("corner vertices are picked on exact (m.brep) parts".into()),
                (RayFilter::Single(Some(Kind::Crease | Kind::Edges | Kind::Edge | Kind::Chain)), _) => return Err("creases and edges are picked on parts drawn from their field or exact (m.brep) parts; on this part pick a feature or a spot".into()),
                (RayFilter::Combo { face: true, .. }, Some(f)) => want(Kind::Feature, vec![f]),
                (RayFilter::Combo { body: true, .. }, _) | (RayFilter::Combo { face: true, .. }, None) => body,
                (RayFilter::Combo { .. }, _) => return Err("nothing matching the active selection filter on this mesh part".into()),
                (_, Some(f)) => want(Kind::Feature, vec![f]),
                (_, None) => body,
            }));
        };
        if edge_loop && filter.allows_edge() {
            if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), true)? {
                return Ok(Some(w));
            }
        }
        if filter.allows_vertex() {
            if let Some(w) = self.off_mesh_vertex_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5))? {
                return Ok(Some(w));
            }
        }
        if filter.allows_edge() && !edge_loop {
            if let Some(w) = self.off_mesh_edge_at_ray(&tracer, from, dir, pixel, filter, Some(hit.depth + 1.5), false)? {
                return Ok(Some(w));
            }
        }
        let names = self.tag_names(&hit.object);
        let name = |tag: u32| names.iter().find(|(t, _)| *t == tag).map(|(_, n)| n.clone());
        let reach = if filter == RayFilter::Single(Some(Kind::Crease)) { 3.0 * tol } else { tol };
        let f = field_at(&root, hit.point, hit.normal, tol);
        let Some(winner) = f.winner.and_then(name) else {
            return Ok(Some(if filter == RayFilter::Single(Some(Kind::Spot)) { want(Kind::Spot, vec![hit.object.clone()]) } else { body }));
        };
        let crease = f.runner.filter(|(_, d)| d.abs() <= reach + f.joint.map_or(0.0, |j| j.1)).and_then(|(t, _)| name(t));
        // A field part has no faces: a face is the edit there, an edge the crease or its own edges.
        Ok(Some(match filter {
            RayFilter::Single(Some(Kind::Spot)) => want(Kind::Spot, vec![winner]),
            RayFilter::Single(Some(Kind::Vertex)) => return Err("corner vertices are picked on exact (m.brep) parts".into()),
            RayFilter::Single(Some(Kind::Edit | Kind::Feature | Kind::Face)) => want(Kind::Edit, vec![winner]),
            RayFilter::Single(Some(Kind::Edges)) => want(Kind::Edges, vec![winner]),
            RayFilter::Single(Some(Kind::Crease)) => match crease {
                Some(other) => want(Kind::Crease, vec![winner, other]),
                None => return Err(format!("no crease within {NEAR_PX} pixels: point nearer where two edits meet")),
            },
            RayFilter::Single(Some(Kind::Edge | Kind::Chain)) => match crease {
                Some(other) => want(Kind::Crease, vec![winner, other]),
                None if f.sharp => want(Kind::Edges, vec![winner]),
                None => return Err(format!("no crease or edge within {NEAR_PX} pixels: point nearer an edge")),
            },
            RayFilter::Combo { edge, face, body: allow_body, .. } => {
                if edge {
                    if let Some(other) = crease {
                        want(Kind::Crease, vec![winner, other])
                    } else if f.sharp {
                        want(Kind::Edges, vec![winner])
                    } else if face {
                        want(Kind::Edit, vec![winner])
                    } else if allow_body {
                        body
                    } else {
                        return Err(format!("no crease or edge within {NEAR_PX} pixels: point nearer an edge"));
                    }
                } else if face {
                    want(Kind::Edit, vec![winner])
                } else if allow_body {
                    body
                } else {
                    return Err("corner vertices are picked on exact (m.brep) parts".into());
                }
            }
            RayFilter::Single(_) => match crease {
                Some(other) => want(Kind::Crease, vec![winner, other]),
                None if f.sharp => want(Kind::Edges, vec![winner]),
                None => want(Kind::Edit, vec![winner]),
            },
        }))
    }

    /// Solid `on`'s exact topology (bounds, edges, faces, naming lineage) on this build, read once
    /// per build without running volumetric mass/area integration; `None` when it is not exact.
    pub(crate) fn exact_topology(&mut self, on: &str) -> Result<Option<Arc<fab_model::eval::ExactBody>>, String> {
        let current = match (&self.picks.on, &self.shown_last()) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !current && !self.picks.exact.is_empty() {
            self.picks.before = std::mem::take(&mut self.picks.exact);
            self.picks.exact_meshes.clear();
        }
        if let Some((_, b)) = self.picks.exact.iter().find(|(o, _)| o == on) {
            return Ok(b.clone());
        }
        let b = self.eval.object_exact_topology(on)?.map(Arc::new);
        if current {
            self.picks.exact.push((on.to_string(), b.clone()));
        }
        Ok(b)
    }

    /// Solid `on`'s exact body with full volumetric measure (`volume` and `area`).
    #[cfg(test)]
    pub(crate) fn exact_body(&mut self, on: &str) -> Result<Option<Arc<fab_model::eval::ExactBody>>, String> {
        Ok(self.eval.object_exact(on)?.map(Arc::new))
    }

    fn exact_face_mesh(&mut self, on: &str) -> Option<Arc<(Arc<makepad_csg_graph::TriMesh>, Arc<Vec<u32>>)>> {
        let current = match (&self.picks.on, &self.shown_last()) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !current && !self.picks.exact_meshes.is_empty() {
            self.picks.exact_meshes.clear();
        }
        if let Some((_, m)) = self.picks.exact_meshes.iter().find(|(o, _)| o == on) {
            return m.clone();
        }
        let m = self.eval.object_exact_face_mesh(on).ok().flatten().map(Arc::new);
        if current {
            self.picks.exact_meshes.push((on.to_string(), m.clone()));
        }
        m
    }

    fn exact_face_surface(&mut self, on: &str, ids: &[u32]) -> Option<Arc<FaceSurface>> {
        if ids.is_empty() {
            return None;
        }
        let pair = self.exact_face_mesh(on)?;
        let (mesh, tri_face) = (&pair.0, &pair.1);
        if mesh.triangles.len() != tri_face.len() {
            return None;
        }
        let mut remap = std::collections::HashMap::<u32, u32>::new();
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for (tri, &fid) in mesh.triangles.iter().zip(tri_face.iter()) {
            if !ids.contains(&fid) {
                continue;
            }
            for &vi in tri {
                let Some(&p) = mesh.vertices.get(vi as usize) else {
                    return None;
                };
                let out_i = *remap.entry(vi).or_insert_with(|| {
                    let idx = positions.len() as u32;
                    positions.push([p.x, p.y, p.z]);
                    idx
                });
                indices.push(out_i);
            }
        }
        if indices.is_empty() {
            return None;
        }
        Some(Arc::new(FaceSurface { positions, indices }))
    }

    /// On exact solid `on`, what model point `p` (and optional model-space view ray
    /// `(origin, unit_dir, hit_t)`) points at as `kind` asks (`None`: as it lands: the edge within
    /// reach, else the face): a face, edge, chain, corner vertex, or the feature the face comes
    /// from. When `ray` is supplied, edges and vertices are tested by true perpendicular
    /// screen-space ray distance rather than a 3D sphere around `p`, so oblique foreshortened
    /// faces never prevent picking their sharp edges.
    fn exact_want(&mut self, object: &str, on: &str, p: P3, ray: Option<(P3, P3, f64)>, filter: RayFilter, tol: f64, edge_loop: bool) -> Result<Option<Want>, String> {
        let Some(b) = self.exact_topology(on)? else { return Ok(None) };
        let loop_edges_active = edge_loop && filter.allows_edge();
        let edge_primary = matches!(
            filter,
            RayFilter::Single(Some(Kind::Edge | Kind::Chain | Kind::Crease | Kind::Edges))
                | RayFilter::Combo { edge: true, face: false, body: false, .. }
        );
        let reach = if edge_primary || loop_edges_active { 3.0 * tol } else { tol };
        let Some(at) = self.eval.object_exact_at(on, p, reach)? else { return Ok(None) };
        let face = at.face.and_then(|f| inspect::face_pick(&b, f));
        let is_blend_face = |fid: u32| {
            b.faces
                .iter()
                .find(|f| f.id == fid)
                .is_some_and(|f| f.names.iter().any(|n| matches!(n.role, makepad_csg_graph::edges::Role::Blend(..))))
        };
        let edge_of = |id: u32| {
            let e = b.edges.iter().find(|e| e.id == id)?;
            let pair = inspect::edge_pair(&b, e)?;
            let blends = e.faces.iter().filter(|&&f| is_blend_face(f)).count();
            Some((blends, pair))
        };
        // Screen-space ray-perpendicular pick for sharp edges so tilted/oblique faces never hide
        // their own edges behind 3D foreshortening.
        let pixel_mm = (tol / NEAR_PX).max(1e-6);
        let ray_edge = ray.and_then(|(o, d, hit_t)| {
            let base_px = filter.edge_px().unwrap_or(EDGE_ANY_PX);
            let edge_reach = (if loop_edges_active { base_px.max(EDGE_MODE_PX) } else { base_px }) * pixel_mm;
            let on_face_slack = (edge_reach * 5.0).max(5.0);
            let other_slack = (edge_reach * 1.25).max(0.5);
            b.edges
                .iter()
                .filter(|e| !e.smooth && e.size >= 1e-6 && e.points.len() >= 2)
                .filter_map(|e| {
                    let (perp, t_edge, q) = ray_to_polyline(o, d, &e.points)?;
                    if perp > edge_reach {
                        return None;
                    }
                    let on_hit_face = at.face.is_some_and(|fid| e.faces.contains(&fid));
                    let depth_slack = if on_hit_face { on_face_slack } else { other_slack };
                    if t_edge > hit_t + depth_slack {
                        return None;
                    }
                    Some((e.id, perp, t_edge, q))
                })
                .min_by(|a, c| a.1.total_cmp(&c.1).then_with(|| a.2.total_cmp(&c.2)))
        });
        let (picked_edge_id, edge_chain, edge_at) = if let Some((eid, _, _, q)) = ray_edge {
            if at.edge == Some(eid) {
                (Some(eid), at.chain.clone(), q)
            } else {
                let chain = self
                    .eval
                    .object_exact_at(on, q, 1e-2)?
                    .map(|a| a.chain)
                    .filter(|c| c.contains(&eid))
                    .unwrap_or_else(|| vec![eid]);
                (Some(eid), chain, q)
            }
        } else {
            (at.edge, at.chain.clone(), p)
        };
        let chained = edge_chain.len() > 1;
        let resolved_loop_edges = if loop_edges_active {
            picked_edge_id
                .map(|eid| inspect::exact_edge_loop(&b, eid, at.face, ray.map(|(_, d, _)| d)))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let loop_is_chain = !resolved_loop_edges.is_empty()
            && chained
            && resolved_loop_edges.len() == edge_chain.len()
            && resolved_loop_edges.iter().all(|id| edge_chain.contains(id));
        let use_chain = if loop_edges_active {
            loop_is_chain
        } else {
            chained
        };
        let edge_pair = if use_chain {
            // Canonical anchor for the chain: prefer non-blend faces (so clicking either the
            // straight edge or its beveled continuation yields the same clean selector,
            // deduplicates Shift-clicks, and supplies planar face normals for drag gizmos).
            edge_chain
                .iter()
                .filter_map(|&id| edge_of(id))
                .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
                .map(|(_, pair)| pair)
        } else {
            picked_edge_id.and_then(|id| edge_of(id)).map(|(_, pair)| pair)
        };
        let edge_named = match edge_pair {
            Some(pair) => Some(Named::Edge(pair)),
            None => picked_edge_id
                .and_then(|id| b.edges.iter().find(|e| e.id == id && !e.smooth && e.size >= 1e-6 && e.points.len() >= 2))
                .map(|e| Named::EdgeNear(e.at)),
        };
        let edge_kind = if use_chain { Kind::Chain } else { Kind::Edge };
        let hit_bevel_face = at.face.filter(|&fid| {
            crate::round::bevel_origin_solid(&b, fid)
                .is_some_and(|(_, sid)| self.existing_bevel_for_solid(on, &sid).is_some())
        });
        let prefer_bevel_face = !loop_edges_active
            && hit_bevel_face.is_some_and(|fid| {
                edge_named.is_none() || picked_edge_id.is_some_and(|eid| is_bevel_face_own_edge(&b, eid, fid))
            });
        let want = |kind: Kind, named: Named| {
            let is_edge = matches!(kind, Kind::Edge | Kind::Chain);
            let at_pt = if is_edge { edge_at } else { p };
            let loop_edges = if is_edge { resolved_loop_edges.clone() } else { Vec::new() };
            Some(Want { kind, on: on.to_string(), solids: vec![object.to_string()], at: Some(at_pt), named: Some(named), loop_edges })
        };
        let nearest_vertex = |v_px: f64, v_sphere: f64| {
            let verts = inspect::exact_vertices(&b);
            let best = if let Some((o, d, hit_t)) = ray {
                let v_reach = v_px * pixel_mm;
                let v_slack = (v_reach * 3.0).max(3.0);
                verts
                    .iter()
                    .filter_map(|v| {
                        let (perp, t_v) = ray_to_point(o, d, v.at)?;
                        (perp <= v_reach && t_v <= hit_t + v_slack).then_some((v, perp, t_v))
                    })
                    .min_by(|a, c| a.1.total_cmp(&c.1).then_with(|| a.2.total_cmp(&c.2)))
                    .map(|(v, _, _)| v)
            } else {
                verts
                    .iter()
                    .filter_map(|v| {
                        let d = dot(sub(v.at, p), sub(v.at, p)).sqrt();
                        (d <= v_sphere).then_some((v, d))
                    })
                    .min_by(|a, c| a.1.total_cmp(&c.1))
                    .map(|(v, _)| v)
            };
            best.map(|v| (v.at, inspect::vertex_faces(&b, v).unwrap_or_default()))
        };
        Ok(match filter {
            RayFilter::Combo { vertex, edge, face: allow_face, body } => {
                if (edge || allow_face) && prefer_bevel_face {
                    if let Some(w) = face.as_deref().and_then(|f| want(Kind::Face, Named::Face(f.to_string()))) {
                        return Ok(Some(w));
                    }
                }
                if loop_edges_active && edge {
                    if let Some(named) = edge_named {
                        return Ok(want(edge_kind, named));
                    }
                }
                if vertex {
                    if !edge && !allow_face {
                        let hit_corner_bevel = hit_bevel_face.is_some_and(|fid| {
                            b.faces
                                .iter()
                                .find(|f| f.id == fid)
                                .is_some_and(|f| f.names.iter().any(|n| matches!(n.role, makepad_csg_graph::edges::Role::Corner(..))))
                        });
                        if hit_corner_bevel {
                            if let Some(w) = face.as_deref().and_then(|f| want(Kind::Face, Named::Face(f.to_string()))) {
                                return Ok(Some(w));
                            }
                        }
                    }
                    let v_px = filter.vertex_px().unwrap_or(VERTEX_ANY_PX);
                    let v_sphere = if edge { 1.8 * tol } else { 3.0 * tol };
                    if let Some((vat, fs)) = nearest_vertex(v_px, v_sphere) {
                        return Ok(Some(Want {
                            kind: Kind::Vertex,
                            on: on.to_string(),
                            solids: vec![object.to_string()],
                            at: Some(vat),
                            named: Some(Named::Vertex(fs)),
                            loop_edges: Vec::new(),
                        }));
                    }
                }
                if edge {
                    if let Some(named) = edge_named {
                        return Ok(want(edge_kind, named));
                    }
                    if !allow_face && !body {
                        let near_smooth_bevel = b
                            .edges
                            .iter()
                            .filter(|e| e.smooth)
                            .filter_map(|e| {
                                let d = if let Some((o, d_ray, hit_t)) = ray {
                                    let (perp, t_e, _) = ray_to_polyline(o, d_ray, &e.points)?;
                                    if t_e > hit_t + (reach * 2.0).max(2.0) {
                                        return None;
                                    }
                                    perp
                                } else {
                                    polyline_distance(&e.points, p)
                                };
                                if d > reach {
                                    return None;
                                }
                                let bf = e.faces.iter().copied().find(|&fid| {
                                    crate::round::bevel_origin_solid(&b, fid)
                                        .is_some_and(|(_, sid)| self.existing_bevel_for_solid(on, &sid).is_some())
                                })?;
                                Some((d, bf))
                            })
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                            .and_then(|(_, bf)| inspect::face_pick(&b, bf));
                        if let Some(f) = near_smooth_bevel {
                            return Ok(want(Kind::Face, Named::Face(f)));
                        }
                    }
                }
                if allow_face {
                    if let Some(w) = face
                        .and_then(|f| {
                            let is_split = hit_bevel_face.is_none()
                                && b.faces.iter().filter(|fe| inspect::face_holds(&b, fe.id, &f)).count() > 1;
                            let named = if is_split { Named::FaceNear(p) } else { Named::Face(f) };
                            want(Kind::Face, named)
                        })
                        .or_else(|| at.face.and_then(|_| want(Kind::Face, Named::FaceNear(p))))
                    {
                        return Ok(Some(w));
                    }
                }
                if body {
                    None
                } else {
                    return Err("nothing matching the active selection filter under the pointer".into());
                }
            }
            RayFilter::Single(kind) => match kind {
            Some(Kind::Body) => None,
            Some(Kind::Edit | Kind::Feature) => at.face.and_then(|f| exact_feature(&b, f, on)).map(|f| Want { kind: Kind::Feature, on: on.to_string(), solids: vec![f], at: Some(p), named: None, loop_edges: Vec::new() }),
            Some(Kind::Face) => face
                .and_then(|f| {
                    let is_split = hit_bevel_face.is_none()
                        && b.faces.iter().filter(|fe| inspect::face_holds(&b, fe.id, &f)).count() > 1;
                    let named = if is_split { Named::FaceNear(p) } else { Named::Face(f) };
                    want(Kind::Face, named)
                })
                .or_else(|| at.face.and_then(|_| want(Kind::Face, Named::FaceNear(p)))),
            Some(Kind::Vertex) => {
                // Re-selecting an already-beveled corner face in Vertex mode re-opens its bevel gizmo.
                let hit_corner_bevel = hit_bevel_face.is_some_and(|fid| {
                    b.faces
                        .iter()
                        .find(|f| f.id == fid)
                        .is_some_and(|f| f.names.iter().any(|n| matches!(n.role, makepad_csg_graph::edges::Role::Corner(..))))
                });
                if hit_corner_bevel {
                    if let Some(w) = face.and_then(|f| want(Kind::Face, Named::Face(f))) {
                        return Ok(Some(w));
                    }
                }
                match nearest_vertex(VERTEX_MODE_PX, 4.0 * tol) {
                    Some((vat, fs)) => Some(Want {
                        kind: Kind::Vertex,
                        on: on.to_string(),
                        solids: vec![object.to_string()],
                        at: Some(vat),
                        named: Some(Named::Vertex(fs)),
                        loop_edges: Vec::new(),
                    }),
                    None => return Err(format!("no corner vertex within {} pixels: point nearer a corner", VERTEX_MODE_PX)),
                }
            }
            Some(Kind::Chain) => match edge_named {
                Some(named) => want(Kind::Chain, named),
                None => return Err(format!("no edge within {} pixels: point nearer an edge", 3.0 * NEAR_PX)),
            },
            Some(_) if edge_primary => {
                if prefer_bevel_face {
                    face.and_then(|f| want(Kind::Face, Named::Face(f)))
                } else if let Some(named) = edge_named {
                    want(edge_kind, named)
                } else {
                    // When hovering/clicking near a narrow filleted edge whose tangent boundaries
                    // are smooth, snap to its editable bevel face within `reach` so already-beveled
                    // edges remain easy to re-select and adjust in Edge selection mode.
                    let near_smooth_bevel = b
                        .edges
                        .iter()
                        .filter(|e| e.smooth)
                        .filter_map(|e| {
                            let d = if let Some((o, d_ray, hit_t)) = ray {
                                let (perp, t_e, _) = ray_to_polyline(o, d_ray, &e.points)?;
                                if t_e > hit_t + (reach * 2.0).max(2.0) {
                                    return None;
                                }
                                perp
                            } else {
                                polyline_distance(&e.points, p)
                            };
                            if d > reach {
                                return None;
                            }
                            let bf = e.faces.iter().copied().find(|&fid| {
                                crate::round::bevel_origin_solid(&b, fid)
                                    .is_some_and(|(_, sid)| self.existing_bevel_for_solid(on, &sid).is_some())
                            })?;
                            Some((d, bf))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .and_then(|(_, bf)| inspect::face_pick(&b, bf));
                    match near_smooth_bevel {
                        Some(f) => want(Kind::Face, Named::Face(f)),
                        None => return Err(format!("no edge within {} pixels: point nearer an edge", 3.0 * NEAR_PX)),
                    }
                }
            }
            _ => {
                if prefer_bevel_face {
                    face.and_then(|f| want(Kind::Face, Named::Face(f)))
                } else if loop_edges_active {
                    match (edge_named, face, at.face) {
                        (Some(named), _, _) => want(edge_kind, named),
                        (None, Some(f), _) => {
                            let is_split = hit_bevel_face.is_none()
                                && b.faces.iter().filter(|fe| inspect::face_holds(&b, fe.id, &f)).count() > 1;
                            let named = if is_split { Named::FaceNear(p) } else { Named::Face(f) };
                            want(Kind::Face, named)
                        }
                        (None, None, Some(_)) => want(Kind::Face, Named::FaceNear(p)),
                        _ => None,
                    }
                } else {
                    // Check sharp corner vertices first (tighter reach than explicit Vertex mode
                    // and edges so corners snap cleanly without stealing nearby edges).
                    if let Some((vat, fs)) = nearest_vertex(VERTEX_ANY_PX, 1.8 * tol) {
                        Some(Want {
                            kind: Kind::Vertex,
                            on: on.to_string(),
                            solids: vec![object.to_string()],
                            at: Some(vat),
                            named: Some(Named::Vertex(fs)),
                            loop_edges: Vec::new(),
                        })
                    } else {
                        match (edge_named, face, at.face) {
                            (Some(named), _, _) => want(edge_kind, named),
                            (None, Some(f), _) => {
                                let is_split = hit_bevel_face.is_none()
                                    && b.faces.iter().filter(|fe| inspect::face_holds(&b, fe.id, &f)).count() > 1;
                                let named = if is_split { Named::FaceNear(p) } else { Named::Face(f) };
                                want(Kind::Face, named)
                            }
                            (None, None, Some(_)) => want(Kind::Face, Named::FaceNear(p)),
                            _ => None,
                        }
                    }
                }
            }
            }
        })
    }

    /// An exact pick (face, edge, chain or vertex) found by its names on this build: what to write,
    /// what it is, its selector (as text and as names), outline, optional face triangle surface,
    /// whether it is an editable bevel face, and an optional snapped exact `(point, normal)`
    /// override (used for corner vertices).
    /// `at`: where it was pointed at (it chooses among an edge's pieces).
    fn describe_exact(&mut self, want: &Want, first: &Facts, at: Option<P3>) -> Result<(String, Vec<String>, String, (String, Option<Written>), Vec<Vec<P3>>, Option<Arc<FaceSurface>>, bool, Option<(P3, P3)>), String> {
        let b = self.exact_topology(&want.on)?.ok_or_else(|| format!("`{}` is no longer an exact solid", short(&want.on)))?;
        let named = want.named.clone().ok_or("an exact pick without its names")?;
        let statement = |f: &Facts| f.statement.as_ref().map_or(String::new(), |(place, text)| format!(" at {place} `{text}`"));
        let of = format!("`{}`{}", first.short, statement(first));
        let feature_words = |me: &mut Session, face: u32| -> String {
            let Some(name) = exact_feature(&b, face, &want.on).filter(|f| *f != first.id) else { return String::new() };
            match me.facts(&name) {
                Ok(f) => format!("; it comes from `{}` ({}){}", f.short, f.builder, statement(&f)),
                Err(_) => String::new(),
            }
        };
        match named {
            Named::Face(name) => {
                let pieces: Vec<&makepad_csg_graph::BrepEntity> = b.faces.iter().filter(|f| inspect::face_holds(&b, f.id, &name)).collect();
                let Some(face) = pieces.first().copied() else { return Err(format!("`{}` has no face `{name}` any more", short(&want.on))) };
                let bevel_info = crate::round::bevel_origin_solid(&b, face.id).and_then(|(origin_key, sid)| {
                    self.existing_bevel_for_solid(&want.on, &sid).map(|(_, signed_val)| (origin_key, signed_val))
                });
                let ids: Vec<u32> = if let Some((origin_key, _)) = bevel_info {
                    b.faces
                        .iter()
                        .filter(|f| crate::round::bevel_origin_solid(&b, f.id).is_some_and(|(k, _)| k == origin_key))
                        .map(|f| f.id)
                        .collect()
                } else {
                    pieces.iter().map(|f| f.id).collect()
                };
                let outline = b.edges.iter().filter(|e| e.faces.iter().any(|f| ids.contains(f))).map(|e| e.points.clone()).collect();
                let surface = self.exact_face_surface(&want.on, &ids);
                let area: f64 = pieces.iter().map(|f| f.size).sum();
                let normal = face.normal.map_or(String::new(), |n| format!(", facing [{:.2} {:.2} {:.2}]", n[0], n[1], n[2]));
                let split = if pieces.len() > 1 { format!(", in {} pieces", pieces.len()) } else { String::new() };
                let comes = feature_words(self, face.id);
                let write = vec![format!("`{name}`: a face of {of}{comes}. A shell opens it with `{{open: {name}}}`; an edge of it is `m.edge({name}, <the other face>)`")];
                let what = format!("The face `{name}` of `{}`: {}, {:.1} mm²{normal}{split}.", short(&want.on), face.kind, area);
                let written = inspect::face_named(&b, face.id, &name).map(|n| Written::new(&b, WrittenNames::Face(n.clone())));
                let label = match bevel_info {
                    Some((_, v)) => {
                        let style = if v < 0.0 { "chamfer" } else { "fillet" };
                        let mag = format!("{:.1}", v.abs());
                        let mag = mag.trim_end_matches('0').trim_end_matches('.');
                        format!("{style} {mag} mm")
                    }
                    None => name.clone(),
                };
                Ok((label, write, what, (name, written), outline, surface, bevel_info.is_some(), None))
            }
            Named::FaceNear(near_pt) => {
                let probe_pt = at.unwrap_or(near_pt);
                let fid = self
                    .eval
                    .object_exact_at(&want.on, probe_pt, 1e-2)
                    .ok()
                    .flatten()
                    .and_then(|a| a.face)
                    .or_else(|| {
                        b.faces
                            .iter()
                            .min_by(|x, y| {
                                let dx = dot(sub(x.at, probe_pt), sub(x.at, probe_pt));
                                let dy = dot(sub(y.at, probe_pt), sub(y.at, probe_pt));
                                dx.total_cmp(&dy)
                            })
                            .map(|f| f.id)
                    })
                    .ok_or_else(|| format!("face is no longer present on `{}`", short(&want.on)))?;
                let face = b.faces.iter().find(|f| f.id == fid).ok_or_else(|| format!("face is no longer present on `{}`", short(&want.on)))?;
                let bevel_info = crate::round::bevel_origin_solid(&b, face.id).and_then(|(origin_key, sid)| {
                    self.existing_bevel_for_solid(&want.on, &sid).map(|(_, signed_val)| (origin_key, signed_val))
                });
                let ids: Vec<u32> = if let Some((origin_key, _)) = bevel_info {
                    b.faces
                        .iter()
                        .filter(|f| crate::round::bevel_origin_solid(&b, f.id).is_some_and(|(k, _)| k == origin_key))
                        .map(|f| f.id)
                        .collect()
                } else {
                    vec![face.id]
                };
                let outline = b.edges.iter().filter(|e| e.faces.iter().any(|f| ids.contains(f))).map(|e| e.points.clone()).collect();
                let surface = self.exact_face_surface(&want.on, &ids);
                let normal = face.normal.map_or(String::new(), |n| format!(", facing [{:.2} {:.2} {:.2}]", n[0], n[1], n[2]));
                let comes = feature_words(self, face.id);
                let selector = inspect::face_near_text(probe_pt);
                let label = match bevel_info {
                    Some((_, v)) => {
                        let style = if v < 0.0 { "chamfer" } else { "fillet" };
                        let mag = format!("{:.1}", v.abs());
                        let mag = mag.trim_end_matches('0').trim_end_matches('.');
                        format!("{style} {mag} mm")
                    }
                    None => face.kind.to_string(),
                };
                let write = vec![format!("A {} face of {of} near ({:.1}, {:.1}, {:.1}) mm{comes}", face.kind, probe_pt[0], probe_pt[1], probe_pt[2])];
                let what = format!("The {} face of `{}` near ({:.1}, {:.1}, {:.1}) mm: {:.1} mm²{normal}.", face.kind, short(&want.on), probe_pt[0], probe_pt[1], probe_pt[2], face.size);
                let exact_at = face.normal.map(|n| (probe_pt, n));
                Ok((label, write, what, (selector, None), outline, surface, bevel_info.is_some(), exact_at))
            }
            Named::Edge(pair) => {
                let pieces = inspect::edges_between(&b, &pair[0], &pair[1]);
                let d = |e: &makepad_csg_graph::BrepEntity| at.map_or(0.0, |p| polyline_distance(&e.points, p));
                let Some(edge) = pieces.iter().copied().min_by(|x, y| d(x).total_cmp(&d(y))) else {
                    return Err(format!("`{}` and `{}` no longer meet on `{}`", pair[0], pair[1], short(&want.on)));
                };
                let chain = want.kind == Kind::Chain;
                let selector = inspect::edge_selector(&b, &pair, edge, chain);
                let edges: Vec<&makepad_csg_graph::BrepEntity> = if chain {
                    let probe = edge.points.get(edge.points.len() / 2).copied().unwrap_or(edge.at);
                    let ids = self.eval.object_exact_at(&want.on, probe, 1e-2)?.map(|a| a.chain).unwrap_or_default();
                    let list: Vec<_> = b.edges.iter().filter(|e| ids.contains(&e.id)).collect();
                    if list.is_empty() { vec![edge] } else { list }
                } else {
                    vec![edge]
                };
                let outline = edges.iter().map(|e| e.points.clone()).collect();
                let comes = edge.faces.first().map_or(String::new(), |f| feature_words(self, *f));
                let radius = edge.radius.map_or(String::new(), |r| format!(" of radius {r:.2} mm"));
                let shape = format!("{} {:.1} mm long{radius}, {}", edge.kind, edge.size, if edge.convex { "convex (an outside edge)" } else { "concave (an inside corner)" });
                let (write, what) = if chain {
                    let length: f64 = edges.iter().map(|e| e.size).sum();
                    (
                        vec![format!("`{selector}`: {} edges of {of} continuing tangent from where `{}` meets `{}`{comes}. Round them all with `m.brep.fillet(<part>, <radius>, {{edges: {selector}}})`", edges.len(), pair[0], pair[1])],
                        format!("A chain of {} edges, {:.1} mm in all, starting at the edge where `{}` meets `{}` on `{}` ({shape}).", edges.len(), length, pair[0], pair[1], short(&want.on)),
                    )
                } else {
                    (
                        vec![format!("`{selector}`: an edge of {of}{comes}. Round or bevel it with `m.brep.fillet(<part>, <radius>, {{edges: {selector}}})` or `m.brep.chamfer`")],
                        format!("The edge where `{}` meets `{}` on `{}`: {shape}.", pair[0], pair[1], short(&want.on)),
                    )
                };
                let named = |text: &str| edge.faces.iter().find_map(|f| inspect::face_named(&b, *f, text)).cloned();
                let written = named(&pair[0]).zip(named(&pair[1])).map(|(a, c)| Written::new(&b, WrittenNames::Edge([a, c], inspect::edge_near(&b, [pair[0].as_str(), pair[1].as_str()], edge), chain)));
                Ok((pair.join(", "), write, what, (selector, written), outline, None, false, None))
            }
            Named::EdgeNear(near_pt) => {
                let probe_pt = at.unwrap_or(near_pt);
                let Some(edge) = inspect::edge_near_point(&b, probe_pt) else {
                    return Err(format!("edge is no longer present on `{}`", short(&want.on)));
                };
                let chain = want.kind == Kind::Chain;
                let selector = inspect::edge_near_text(edge.at, chain);
                let edges: Vec<&makepad_csg_graph::BrepEntity> = if chain {
                    let probe = edge.points.get(edge.points.len() / 2).copied().unwrap_or(edge.at);
                    let ids = self.eval.object_exact_at(&want.on, probe, 1e-2)?.map(|a| a.chain).unwrap_or_default();
                    let list: Vec<_> = b.edges.iter().filter(|e| ids.contains(&e.id)).collect();
                    if list.is_empty() { vec![edge] } else { list }
                } else {
                    vec![edge]
                };
                let outline = edges.iter().map(|e| e.points.clone()).collect();
                let comes = edge.faces.first().map_or(String::new(), |f| feature_words(self, *f));
                let radius = edge.radius.map_or(String::new(), |r| format!(" of radius {r:.2} mm"));
                let shape = format!("{} {:.1} mm long{radius}, {}", edge.kind, edge.size, if edge.convex { "convex (an outside edge)" } else { "concave (an inside corner)" });
                let (write, what) = if chain {
                    let length: f64 = edges.iter().map(|e| e.size).sum();
                    (
                        vec![format!("`{selector}`: {} edges of {of} continuing tangent from the picked edge{comes}. Round them all with `m.brep.fillet(<part>, <radius>, {{edges: {selector}}})`", edges.len())],
                        format!("A chain of {} edges, {:.1} mm in all, near ({:.1}, {:.1}, {:.1}) mm on `{}` ({shape}).", edges.len(), length, edge.at[0], edge.at[1], edge.at[2], short(&want.on)),
                    )
                } else {
                    (
                        vec![format!("`{selector}`: an edge of {of}{comes}. Round or bevel it with `m.brep.fillet(<part>, <radius>, {{edges: {selector}}})` or `m.brep.chamfer`")],
                        format!("The edge near ({:.1}, {:.1}, {:.1}) mm on `{}`: {shape}.", edge.at[0], edge.at[1], edge.at[2], short(&want.on)),
                    )
                };
                let written = Some(Written::new(&b, WrittenNames::EdgeNear(edge.at, chain)));
                let label = format!("edge ({:.1}, {:.1}, {:.1})", edge.at[0], edge.at[1], edge.at[2]);
                Ok((label, write, what, (selector, written), outline, None, false, None))
            }
            Named::Vertex(faces) => {
                let vertex = if faces.is_empty() {
                    let Some(v) = at.and_then(|p| inspect::vertex_near_point(&b, p)) else {
                        return Err(format!("corner vertex is no longer present on `{}`", short(&want.on)));
                    };
                    v
                } else {
                    let matches = inspect::vertices_at_faces(&b, &faces);
                    let d = |v: &inspect::ExactVertex| at.map_or(0.0, |p| dot(sub(v.at, p), sub(v.at, p)));
                    let Some(vertex) = matches.into_iter().min_by(|x, y| d(x).total_cmp(&d(y))) else {
                        return Err(format!("faces ({}) no longer meet at a corner on `{}`", faces.join(", "), short(&want.on)));
                    };
                    vertex
                };
                let selector = inspect::vertex_selector(&b, &faces, &vertex);
                let outline = inspect::vertex_outline(&b, &vertex);
                let comes = vertex.faces.first().map_or(String::new(), |f| feature_words(self, *f));
                let shape = if vertex.all_convex {
                    format!("convex corner of {} edges (shortest {:.1} mm)", vertex.edges.len(), vertex.min_edge_len)
                } else {
                    format!("concave corner of {} edges", vertex.edges.len())
                };
                let write = vec![format!(
                    "`{selector}`: a corner vertex of {of}{comes}. Round or chamfer it with `m.brep.fillet(<part>, <radius>, {{vertices: {selector}}})` or `m.brep.chamfer`"
                )];
                let what = if faces.is_empty() {
                    format!("The corner vertex at ({:.1}, {:.1}, {:.1}) mm on `{}`: {shape}.", vertex.at[0], vertex.at[1], vertex.at[2], short(&want.on))
                } else {
                    format!("The corner vertex where {} meet on `{}`: {shape}.", faces.join(", "), short(&want.on))
                };
                let written = if faces.is_empty() {
                    Some(Written::new(&b, WrittenNames::Vertex(Vec::new(), Some(vertex.at))))
                } else {
                    let face_names: Option<Vec<makepad_csg_graph::edges::FaceName>> = faces
                        .iter()
                        .map(|nm| vertex.faces.iter().find_map(|&fid| inspect::face_named(&b, fid, nm)).cloned())
                        .collect();
                    face_names.map(|fs| Written::new(&b, WrittenNames::Vertex(fs, inspect::vertex_near(&b, &faces, &vertex))))
                };
                let label = if faces.is_empty() {
                    format!("corner ({:.1}, {:.1}, {:.1})", vertex.at[0], vertex.at[1], vertex.at[2])
                } else if faces.len() <= 3 {
                    faces.join(", ")
                } else {
                    format!("corner ({} faces)", faces.len())
                };
                Ok((label, write, what, (selector, written), outline, None, false, Some((vertex.at, vertex.dir))))
            }
        }
    }

    /// The smallest solid of plate part `k` (not the object itself) whose box holds model point
    /// `p` (within `tol`).
    fn feature_at(&mut self, k: usize, object: &str, p: P3, tol: f64) -> Option<String> {
        let ev = self.shown_last()?;
        let model = self.params().ok()?;
        let pp = model.iter().find(|pp| pp.part == k)?;
        pp.objects
            .iter()
            .filter(|o| o.as_str() != object)
            .filter_map(|o| {
                let (lo, hi) = ev.objects.iter().find(|i| &i.name == o)?.bounds?;
                (0..3).all(|a| p[a] >= lo[a] - tol && p[a] <= hi[a] + tol).then(|| (o.clone(), (0..3).map(|a| (hi[a] - lo[a]).max(0.1)).product::<f64>()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(o, _)| o)
    }

    /// Select Other: everything along the view's ray, front to back: the edits whose own surface
    /// it crosses (a field part's), or the features whose box it passes (any other's), the
    /// creases near where it lands, and the body. Each row as `add` takes it.
    fn along(&mut self, from: P3, dir: P3, pixel: Option<(f64, f64)>) -> Result<Vec<(Want, f64)>, String> {
        let Some(hit) = self.tracer()?.hit(from, dir) else { return Ok(Vec::new()) };
        let ev = self.shown_last().ok_or("nothing is built yet")?;
        let field = ev.fields.get(hit.part).and_then(|f| f.as_ref());
        let to_plate = field.map_or(ev.model_to_plate[hit.part], |f| f.to_printer);
        let to_model = fab_model::weave::invert(&to_plate);
        let (o, d) = (xf_point(&to_model, from), xf_dir(&to_model, dir));
        let scale = dot(d, d).sqrt();
        let d = d.map(|x| x / scale);
        let tol = tol_of(pixel, hit.depth, frame_scale(&to_plate));
        let mut rows: Vec<(Want, f64)> = Vec::new();
        match field {
            Some(f) => {
                let names = self.tag_names(&hit.object);
                let name = |tag: u32| names.iter().find(|(t, _)| *t == tag).map(|(_, n)| n.clone());
                for e in ids_at(&f.shape.root, hit.point) {
                    let Some(solid) = name(e.id) else { continue };
                    if rows.iter().any(|(w, _)| w.solids[0] == solid) {
                        continue;
                    }
                    if let Some(t) = trace_field(&e.node, o, d, f.shape.min, f.shape.max) {
                        rows.push((Want { on: hit.object.clone(), kind: Kind::Edit, solids: vec![solid], at: Some(add_scaled(o, d, t)), named: None, loop_edges: Vec::new() }, t / scale));
                    }
                }
                rows.sort_by(by_depth);
                let at = field_at(&f.shape.root, hit.point, hit.normal, tol);
                if let (Some(w), Some((r, dist))) = (at.winner.and_then(name), at.runner) {
                    if dist.abs() <= 3.0 * tol + at.joint.map_or(0.0, |j| j.1) {
                        if let Some(r) = name(r) {
                            rows.push((Want { on: hit.object.clone(), kind: Kind::Crease, solids: vec![w, r], at: Some(hit.point), named: None, loop_edges: Vec::new() }, hit.depth));
                        }
                    }
                }
            }
            None => {
                // an exact part: the face there, the edge near it and its chain, first
                rows = self.exact_rows(&hit.object, &hit.object, hit.point, hit.depth, tol)?;
                let exact_rows = rows.len();
                let model = self.params()?;
                if let Some(pp) = model.iter().find(|pp| pp.part == hit.part) {
                    for solid in pp.objects.iter().filter(|s| **s != hit.object) {
                        let Some((lo, hi)) = ev.objects.iter().find(|i| &i.name == solid).and_then(|i| i.bounds) else { continue };
                        if let Some((t0, _)) = slab(o, d, lo, hi) {
                            rows.push((Want { on: hit.object.clone(), kind: Kind::Feature, solids: vec![solid.clone()], at: Some(add_scaled(o, d, t0.max(0.0))), named: None, loop_edges: Vec::new() }, t0 / scale));
                        }
                    }
                }
                rows[exact_rows..].sort_by(by_depth);
            }
        }
        rows.push((Want { on: hit.object.clone(), kind: Kind::Body, solids: vec![hit.object.clone()], at: Some(hit.point), named: None, loop_edges: Vec::new() }, hit.depth));
        Ok(rows)
    }

    fn exact_rows(&mut self, object: &str, on: &str, at_point: P3, depth: f64, tol: f64) -> Result<Vec<(Want, f64)>, String> {
        let mut rows = Vec::new();
        if let Some(b) = self.exact_topology(on)? {
            if let Some(at) = self.eval.object_exact_at(on, at_point, 3.0 * tol)? {
                let row = |kind: Kind, named: Named| (Want { on: on.to_string(), kind, solids: vec![object.to_string()], at: Some(at_point), named: Some(named), loop_edges: Vec::new() }, depth);
                if let Some(face) = at.face.and_then(|f| inspect::face_pick(&b, f)) {
                    rows.push(row(Kind::Face, Named::Face(face)));
                }
                if let Some(edge) = at.edge.and_then(|id| b.edges.iter().find(|e| e.id == id && !e.smooth)) {
                    let named = inspect::edge_pair(&b, edge).map_or_else(|| Named::EdgeNear(edge.at), Named::Edge);
                    if at.chain.len() > 1 {
                        rows.push(row(Kind::Chain, named.clone()));
                    }
                    rows.push(row(Kind::Edge, named));
                }
                if let Some((vat, fs)) = inspect::exact_vertices(&b)
                    .iter()
                    .filter_map(|v| {
                        let d = dot(sub(v.at, at_point), sub(v.at, at_point)).sqrt();
                        (d <= 4.0 * tol).then_some((v, d))
                    })
                    .min_by(|a, c| a.1.total_cmp(&c.1))
                    .map(|(v, _)| (v.at, inspect::vertex_faces(&b, v).unwrap_or_default()))
                {
                    rows.push((
                        Want { on: on.to_string(), kind: Kind::Vertex, solids: vec![object.to_string()], at: Some(vat), named: Some(Named::Vertex(fs)), loop_edges: Vec::new() },
                        depth,
                    ));
                }
                if on != object {
                    if let Some(id) = at.face.and_then(|f| exact_feature(&b, f, on)) {
                        rows.push((Want { kind: Kind::Feature, on: on.into(), solids: vec![id], at: Some(at_point), named: None, loop_edges: Vec::new() }, depth));
                    }
                }
            }
        }
        Ok(rows)
    }

    /// Resolve a step relative to its printed object's instance, including on a later build.
    fn pick_step(&mut self, object: &str, step: &str) -> Result<String, String> {
        let (instance, _) = fab_model::program::split_id(object).ok_or_else(|| format!("no instance for '{object}'"))?;
        let on = if step.contains('/') { step.to_string() } else { fab_model::program::part_id(instance, step) };
        if on != object {
            let reason = || format!("'{on}' is not a step of '{object}'");
            let target = self.facts(&on).map_err(|e| format!("{}: {e}", reason()))?;
            let compiled = self.shown_compiled().ok_or("nothing is built yet")?;
            let (inst, body) = compiled.part(object).ok_or_else(reason)?;
            let solids = &inst.script.program.solids;
            let mut spine = std::iter::successors(Some(&solids[body]), |s| s.inputs.first().map(|&i| &solids[i]));
            if target.object != object || !spine.any(|s| s.id == target.short) {
                return Err(reason());
            }
        }
        if self.exact_topology(&on)?.is_none() {
            return Err(format!("'{on}' of '{object}' is not an exact solid"));
        }
        Ok(on)
    }

    /// A pick as the AI or a row of Select Other names it: a solid's name (the edit, or on a
    /// part not drawn from its field the feature; the printed object itself is the body), two
    /// names (the crease where they meet), or `{solid, at, kind}` (`at`: a model point, snapped
    /// onto the surface; `kind` defaults to spot; `solids` for a crease).
    fn want_of(&mut self, v: &Value, view_row: bool) -> Result<Want, String> {
        let kind_for = |me: &Session, f: &Facts| {
            if f.id == f.object { Kind::Body } else if me.part_field(f.part).is_some() { Kind::Edit } else { Kind::Feature }
        };
        match v {
            Value::Str(name) => {
                let f = self.facts(name)?;
                Ok(Want { kind: kind_for(self, &f), on: f.object, solids: vec![f.id], at: None, named: None, loop_edges: Vec::new() })
            }
            Value::Arr(pair) => {
                let names: Vec<String> = pair.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
                if names.len() != 2 || pair.len() != 2 {
                    return Err("a crease is two solids' names: [\"body\" \"knob\"]".into());
                }
                Ok(Want { kind: Kind::Crease, on: self.facts(&names[0])?.object, solids: names, at: None, named: None, loop_edges: Vec::new() })
            }
            Value::Obj(_) => {
                let at = match v.get("at") {
                    Some(a) => Some(point_arg::<3>(a).map_err(|e| format!("'at': {e}"))?),
                    None => None,
                };
                let solids: Vec<String> = match (str_arg(v, "solid"), v.get("solids").and_then(Value::as_arr)) {
                    (Some(one), _) => vec![one.to_string()],
                    (None, Some(list)) => list.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                    _ => return Err("a pick object names its 'solid' (or 'solids' for a crease)".into()),
                };
                let kind = match str_arg(v, "kind") {
                    Some(k) => Some(Kind::parse(k).ok_or_else(|| format!("'kind' is one of edit, crease, edges, spot, feature, body, face, edge, chain, vertex; not '{k}'"))?),
                    None => None,
                };
                let first = self.facts(solids.first().ok_or("a pick needs a solid")?)?;
                let on = match v.get("on") {
                    Some(step) => self.pick_step(&first.object, step.as_str().ok_or("'on' names a step of the printed object")?)?,
                    None => first.object.clone(),
                };
                // an exact part's face, edge or vertex by what a script writes for it
                if let Some(text) = str_arg(v, "select") {
                    let (mut named, chain, near) = parse_selector(text)?;
                    if matches!(&named, Named::Vertex(fs) if fs.is_empty()) {
                        if let Some(q) = near {
                            if matches!(kind, Some(Kind::Edge | Kind::Chain)) || (kind.is_none() && chain) {
                                named = Named::EdgeNear(q);
                            } else if matches!(kind, Some(Kind::Face)) {
                                named = Named::FaceNear(q);
                            }
                        }
                    }
                    let kind = match (&named, kind) {
                        (Named::Face(_) | Named::FaceNear(_), None | Some(Kind::Face)) => Kind::Face,
                        (Named::Edge(_) | Named::EdgeNear(_), None) => if chain { Kind::Chain } else { Kind::Edge },
                        (Named::Edge(_) | Named::EdgeNear(_), Some(k @ (Kind::Edge | Kind::Chain))) => k,
                        (Named::Vertex(_), None | Some(Kind::Vertex)) => Kind::Vertex,
                        (_, Some(k)) => return Err(format!("'select' `{text}` is not a {}", k.name())),
                    };
                    return Ok(Want { kind, on, solids: vec![first.object], at: near.or(at), named: Some(named), loop_edges: Vec::new() });
                }
                let kind = match kind {
                    Some(k) => k,
                    None if solids.len() == 2 => Kind::Crease,
                    None if at.is_some() => Kind::Spot,
                    None => kind_for(self, &first),
                };
                if (kind == Kind::Crease) != (solids.len() == 2) {
                    return Err("a crease names two solids, every other pick one".into());
                }
                let expected_normal = match v.get("normal") {
                    Some(nv) => Some(unit(point_arg::<3>(nv).map_err(|e| format!("'normal': {e}"))?).ok_or("'normal' has no length")?),
                    None => None,
                };
                let max_off = v.get("max_off").and_then(number);
                if matches!(kind, Kind::Face) && (expected_normal.is_some() || max_off.is_some()) {
                    let p = at.ok_or("a face with 'normal' or 'max_off' needs 'at'")?;
                    let Some(b) = self.exact_topology(&on)? else {
                        return Err(format!("`{}` is not an exact part with named faces", short(&on)));
                    };
                    let max_d = max_off.unwrap_or(1.0);
                    let at_res = self
                        .eval
                        .object_exact_at(&on, p, 1.0 / 3.0)?
                        .ok_or_else(|| format!("`{}` has no exact face at point", short(&on)))?;
                    if at_res.off > max_d {
                        return Err(format!("no face within {max_d:.2} mm of cap point (nearest is {:.2} mm)", at_res.off));
                    }
                    let fid = at_res.face.ok_or("no face at cap point")?;
                    if let Some(exp_n) = expected_normal {
                        if let Some(fe) = b.faces.iter().find(|f| f.id == fid) {
                            if let Some(fnorm) = fe.normal {
                                if dot(fnorm, exp_n) < 0.65 {
                                    return Err("nearest face normal does not match cap normal".into());
                                }
                            }
                        }
                    }
                    let named = match inspect::face_pick(&b, fid) {
                        Some(f) => {
                            let is_split = b.faces.iter().filter(|fe| inspect::face_holds(&b, fe.id, &f)).count() > 1;
                            if is_split { Named::FaceNear(p) } else { Named::Face(f) }
                        }
                        None => Named::FaceNear(p),
                    };
                    return Ok(Want {
                        kind: Kind::Face,
                        on,
                        solids: vec![first.object],
                        at: Some(p),
                        named: Some(named),
                        loop_edges: Vec::new(),
                    });
                }
                if matches!(kind, Kind::Face | Kind::Edge | Kind::Chain | Kind::Vertex) || (!view_row && at.is_some() && v.get("on").is_some() && matches!(kind, Kind::Feature | Kind::Edit)) {
                    let p = at.ok_or("a face, edge, chain or vertex is named by 'select' (as fab.exact writes it), or pointed at with 'at'")?;
                    // a point the AI names has no pixel: an edge within a millimetre
                    return self.exact_want(&first.object, &on, p, None, RayFilter::Single(Some(kind)), 1.0 / 3.0, false)?.ok_or_else(|| format!("`{}` is not an exact part with named faces: pick a feature or a spot", short(&on)));
                }
                Ok(Want { kind, on, solids, at, named: None, loop_edges: Vec::new() })
            }
            _ => Err("a pick is a solid's name, two names (a crease), or {solid at kind}".into()),
        }
    }

    fn add_pick(&mut self, mut pick: Pick) {
        self.picks.next += 1;
        pick.id = format!("p{}", self.picks.next);
        self.picks.list.push(pick);
        self.picks.rev += 1;
    }

    /// The picks follow a build: each described again by its names on the new build (its point
    /// snapped back onto the surface); a pick whose solid is gone drops, and the next read says
    /// why. A name through a solid renamed by a step written after it (`r.face(..)` once `r` is
    /// `r_chamfer` and `r` a pull of it) reads the new name. Another document on the bed clears
    /// them. Per build: one description per pick.
    pub fn picks_follow_build(&mut self) {
        if self.picks.switched != self.switched {
            self.picks.switched = self.switched;
            if !self.picks.list.is_empty() {
                self.picks.list.clear();
                self.picks.rev += 1;
            }
            self.picks.dropped.clear();
        }
        let same = match (&self.picks.on, &self.shown_last()) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.picks.on = self.shown_last();
        let mut before = std::mem::take(&mut self.picks.exact);
        self.picks.exact_meshes.clear();
        if before.is_empty() {
            before = std::mem::take(&mut self.picks.before);
        }
        self.picks.before.clear();
        if self.picks.list.is_empty() {
            return;
        }
        let list = std::mem::take(&mut self.picks.list);
        let mut changed = false;
        for old in list {
            let described = (|| {
                if old.on != old.object {
                    self.pick_step(&old.object, &old.on)?;
                }
                let named = old.named.as_ref().and_then(|n| self.renamed(&before, &old.on, n)).or_else(|| old.named.clone());
                self.describe(&Want { kind: old.kind, on: old.on.clone(), solids: old.solids.clone(), at: old.at.map(|a| a.0), named, loop_edges: Vec::new() })
            })();
            match described {
                Ok(mut pick) => {
                    pick.id = old.id.clone();
                    changed |= pick != old;
                    self.picks.list.push(pick);
                }
                Err(e) => {
                    changed = true;
                    self.picks.dropped.push(format!("{} ({} {}): {e}", old.id, old.kind.name(), old.label));
                }
            }
        }
        if changed {
            self.picks.rev += 1;
        }
    }

    /// Name `named` on solid `on` on the build before (its exact body in `before`) read with
    /// the solids since renamed (a key whose solid has another id now); None when none was.
    fn renamed(&mut self, before: &[(String, Option<Arc<fab_model::eval::ExactBody>>)], on: &str, named: &Named) -> Option<Named> {
        let old = before.iter().find(|(o, _)| o == on)?.1.clone()?;
        let new = self.exact_topology(on).ok()??;
        let ids: Vec<(&str, &str)> = old.parts.iter().filter_map(|(k, was)| new.parts.get(k).filter(|now| *now != was).map(|now| (was.as_str(), now.as_str()))).collect();
        if ids.is_empty() {
            return None;
        }
        // each solid's id read through (`r.` in `r.face(..)`) the id it has now
        let rename = |t: &str| {
            let mut out = String::with_capacity(t.len());
            let mut rest = t;
            while let Some(c) = rest.chars().next() {
                if c.is_alphabetic() || c == '_' {
                    let n = rest.find(|ch: char| !(ch.is_alphanumeric() || ch == '_')).unwrap_or(rest.len());
                    let word = &rest[..n];
                    let dotted = rest[n..].starts_with('.');
                    out.push_str(ids.iter().find(|(was, _)| dotted && *was == word).map_or(word, |(_, now)| now));
                    rest = &rest[n..];
                } else {
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
            out
        };
        Some(match named {
            Named::Face(t) => Named::Face(rename(t)),
            Named::FaceNear(p) => Named::FaceNear(*p),
            Named::Edge([a, b]) => Named::Edge([rename(a), rename(b)]),
            Named::EdgeNear(p) => Named::EdgeNear(*p),
            Named::Vertex(fs) => {
                let mut out: Vec<String> = fs.iter().map(|t| rename(t)).collect();
                out.sort();
                out.dedup();
                Named::Vertex(out)
            }
        })
    }

    fn view_rows(&mut self, rows: Vec<(Want, f64)>, normal: Option<P3>) -> S {
        let mut out = Vec::new();
        for (want, depth) in rows {
            let Ok(p) = self.describe_hit(&want, normal.filter(|_| want.kind != Kind::Feature)) else { continue };
            let mut f = vec![("kind", s(p.kind.name())), ("label", s(&p.label)), ("depth", mm(depth))];
            let mut spec = vec![("kind", s(p.kind.name())), ("solids", arr(p.solids.iter().map(s)))];
            if p.on != p.object {
                spec.push(("on", s(&p.on)));
            }
            if let Some((at, _)) = p.at {
                spec.push(("at", arr(at.iter().map(|x| n(*x)))));
            }
            if let Some(sel) = &p.selector {
                spec.push(("select", s(sel)));
            }
            f.push(("pick", obj(spec)));
            out.push(obj(f));
        }
        obj(vec![("rows", arr(out))])
    }

    fn point_result(&mut self, want: Option<Want>, gesture: Gesture, normal: Option<P3>, drain: bool) -> Result<S, String> {
        if matches!(gesture, Gesture::Hover) {
            // the view draws what a click would take: its outline (and face surface) too
            return Ok(match want {
                Some(w) => {
                    let mut pick = self.describe_hit(&w, normal)?;
                    if !w.loop_edges.is_empty() {
                        if let Ok(Some(b)) = self.exact_topology(&w.on) {
                            let lines: Vec<Vec<P3>> = w
                                .loop_edges
                                .iter()
                                .filter_map(|&eid| b.edges.iter().find(|e| e.id == eid))
                                .map(|e| e.points.clone())
                                .collect();
                            if !lines.is_empty() {
                                pick.outline = lines;
                            }
                        }
                        pick.kind = Kind::Edge;
                        pick.label = if w.loop_edges.len() > 1 {
                            format!("loop ({} edges)", w.loop_edges.len())
                        } else {
                            format!("loop ({})", pick.label)
                        };
                    }
                    self.picks.last_hover_surface = if matches!(pick.kind, Kind::Face | Kind::Feature) {
                        pick.surface.clone()
                    } else {
                        None
                    };
                    let mut f = vec![("hover", pick.value())];
                    if !pick.outline.is_empty() {
                        f.push(("outline", arr(pick.outline.iter().map(|line| arr(line.iter().map(|p| arr(p.iter().map(|x| n(*x)))))))));
                    }
                    // the view's own: the features it tints, a crease's tick
                    if !pick.tint.is_empty() {
                        f.push(("tint", arr(pick.tint.iter().map(|(id, w)| arr([int(*id), n(*w as f64)])))));
                    }
                    if let Some((p, d)) = pick.tick {
                        f.push(("tick", arr([arr(p.iter().map(|x| n(*x))), arr(d.iter().map(|x| n(*x)))])));
                    }
                    if pick.kind == Kind::Vertex {
                        if let Some((p, _)) = pick.at {
                            f.push(("vertex_at", arr(p.iter().map(|x| n(*x)))));
                        }
                    }
                    obj(f)
                }
                None => {
                    self.picks.last_hover_surface = None;
                    obj(vec![("hover", S::Nil)])
                }
            });
        }
        let adding = matches!(gesture, Gesture::Click { add: true });
        let Some(want) = want else {
            if !adding && !self.picks.list.is_empty() {
                self.picks.list.clear();
                self.picks.rev += 1;
            }
            return Ok(self.picks_value(drain));
        };
        let same_pick = |a: &Pick, b: &Pick| a.on == b.on && a.kind == b.kind && a.solids == b.solids && a.selector == b.selector;
        if want.loop_edges.len() > 1 && want.kind != Kind::Chain {
            let mut loop_picks: Vec<Pick> = Vec::new();
            if let Ok(Some(b)) = self.exact_topology(&want.on) {
                let last_i = want.loop_edges.len().saturating_sub(1);
                for (idx, &eid) in want.loop_edges.iter().enumerate() {
                    let Some(e) = b.edges.iter().find(|e| e.id == eid) else { continue };
                    let named = match inspect::edge_pair(&b, e) {
                        Some(pair) => Named::Edge(pair),
                        None => Named::EdgeNear(e.at),
                    };
                    let at_pt = if idx == last_i { want.at.or(Some(e.at)) } else { Some(e.at) };
                    let edge_want = Want {
                        kind: Kind::Edge,
                        on: want.on.clone(),
                        solids: want.solids.clone(),
                        at: at_pt,
                        named: Some(named),
                        loop_edges: Vec::new(),
                    };
                    if let Ok(p) = self.describe_hit(&edge_want, if idx == last_i { normal } else { None }) {
                        if !loop_picks.iter().any(|q| same_pick(q, &p)) {
                            loop_picks.push(p);
                        }
                    }
                }
            }
            if !loop_picks.is_empty() {
                if !adding {
                    self.picks.list.clear();
                    for p in loop_picks {
                        self.add_pick(p);
                    }
                } else {
                    let all_present = loop_picks
                        .iter()
                        .all(|lp| self.picks.list.iter().any(|p| same_pick(p, lp)));
                    if all_present {
                        self.picks.list.retain(|p| !loop_picks.iter().any(|lp| same_pick(p, lp)));
                        self.picks.rev += 1;
                    } else {
                        for p in loop_picks {
                            if !self.picks.list.iter().any(|q| same_pick(q, &p)) {
                                self.add_pick(p);
                            }
                        }
                    }
                }
                return Ok(self.picks_value(drain));
            }
        }
        let pick = self.describe_hit(&want, normal)?;
        if !adding {
            self.picks.list.clear();
        }
        // Picking what is picked again takes it off (Shift), or keeps it alone.
        let again = self.picks.list.iter().position(|p| same_pick(p, &pick));
        match again {
            Some(i) if adding => {
                self.picks.list.remove(i);
                self.picks.rev += 1;
            }
            _ => self.add_pick(pick),
        }
        Ok(self.picks_value(drain))
    }

    /// Drop picks of a surface the person has left. Only an AI read consumes the reasons.
    fn retain_picks_for_view(&mut self, target: Option<&str>) {
        let before = self.picks.list.len();
        self.picks.list.retain(|p| {
            let keep = p.on == target.unwrap_or(&p.object);
            if !keep {
                self.picks.dropped.push(format!("{} ({} {}): marker moved from {} to {}", p.id, p.kind.name(), p.label, p.on, target.unwrap_or("the whole part")));
            }
            keep
        });
        if self.picks.list.len() != before {
            self.picks.rev += 1;
        }
    }

    /// A host operation, never dispatched by tool name. A marked view supplies its own hit.
    pub fn view_pick(&mut self, request: ViewPick) -> Reply {
        self.picks.last_hover_surface = None;
        self.picks_follow_build();
        let result = match request {
            ViewPick::Retain(on) => {
                self.retain_picks_for_view(on.as_deref());
                Ok(S::Nil)
            }
            ViewPick::Select(args) => self.select(&args, false),
            ViewPick::Point { hit, kind, gesture, edge_loop } => self.view_point(hit.as_ref(), &kind, gesture, edge_loop),
        };
        match result {
            Ok(v) => Reply::ok(v),
            Err(e) => Reply::err(e),
        }
    }

    fn view_point(&mut self, hit: Option<&ViewHit>, filter: &str, gesture: Gesture, edge_loop: bool) -> Result<S, String> {
        let Some(hit) = hit else {
            return if matches!(gesture, Gesture::Along) { Ok(self.view_rows(Vec::new(), None)) } else { self.point_result(None, gesture, None, false) };
        };
        let on = self.pick_step(&hit.object, &hit.on)?;
        let tol = NEAR_PX * hit.pixel;
        let want = |kind| Want { on: on.clone(), kind, solids: vec![hit.object.clone()], at: Some(hit.at), named: None, loop_edges: Vec::new() };
        if matches!(gesture, Gesture::Along) {
            let mut rows = self.exact_rows(&hit.object, &on, hit.at, hit.depth, tol)?;
            let first_feature = rows.len();
            let c = self.shown_compiled().ok_or("nothing is built yet")?;
            let ev = self.shown_last().ok_or("nothing is built yet")?;
            let (inst, k) = c.part(&on).ok_or("the shown step is gone")?;
            let solids = &inst.script.program.solids;
            let mut inputs = solids[k].inputs.clone();
            let mut seen = std::collections::HashSet::new();
            let from = add_scaled(hit.at, hit.dir, -hit.depth);
            while let Some(i) = inputs.pop() {
                if !seen.insert(i) { continue; }
                inputs.extend_from_slice(&solids[i].inputs);
                let id = fab_model::program::part_id(&inst.name, &solids[i].id);
                if rows[..first_feature].iter().any(|(w, _)| w.kind == Kind::Feature && w.solids[0] == id) { continue; }
                let Some((lo, hi)) = ev.objects.iter().find(|o| o.name == id).and_then(|o| o.bounds) else { continue };
                if let Some((t, _)) = slab(from, hit.dir, lo, hi) {
                    rows.push((Want { solids: vec![id], at: Some(add_scaled(from, hit.dir, t.max(0.0))), ..want(Kind::Feature) }, t));
                }
            }
            rows[first_feature..].sort_by(by_depth);
            rows.push((want(Kind::Body), hit.depth));
            return Ok(self.view_rows(rows, Some(hit.normal)));
        }
        let rf = RayFilter::parse(filter).unwrap_or(RayFilter::Single(None));
        let w = match rf {
            RayFilter::Single(Some(k @ (Kind::Body | Kind::Spot))) => Some(want(k)),
            _ => {
                let dir_len = dot(hit.dir, hit.dir).sqrt();
                let ray_model = unit(hit.dir).map(|d| {
                    let hit_t = hit.depth * dir_len;
                    let o = add_scaled(hit.at, d, -hit_t);
                    (o, d, hit_t)
                });
                match self.exact_want(&hit.object, &on, hit.at, ray_model, rf, tol, edge_loop)? {
                    Some(w) => Some(w),
                    None if rf.allows_body() => Some(want(Kind::Body)),
                    None => None,
                }
            }
        };
        self.point_result(w, gesture, Some(hit.normal), false)
    }

    fn picks_value(&mut self, drain: bool) -> S {
        let mut f = vec![("picks", arr(self.picks.list.iter().map(Pick::value)))];
        if drain && !self.picks.dropped.is_empty() {
            f.push(("dropped", arr(std::mem::take(&mut self.picks.dropped).into_iter().map(s))));
        }
        if self.picks.list.is_empty() {
            f.push(("note", s("nothing is picked: the person picks in the Edit shape mode (E); `set` picks for them")));
        }
        obj(f)
    }

    /// `fab.select`: read the picks; `set` or `add` picks (a solid's name, two names for a crease,
    /// `{solid at kind}`, or `{camera x y}` a pixel of a render's view); `remove` one by id;
    /// `clear`. The view's own: `ray` `{from dir}` (plate mm) with `pixel` `[fixed per_depth]`,
    /// `kind` and `add`, `hover` (what a pick there would be, nothing changes) and `along`
    /// (Select Other's rows).
    pub(crate) fn select_tool(&mut self, args: &Value) -> Reply {
        self.picks_follow_build();
        match self.select(args, true) {
            Ok(v) => Reply::ok(v),
            Err(e) => Reply::err(e),
        }
    }

    fn select(&mut self, args: &Value, drain: bool) -> Result<S, String> {
        if args.get("camera").is_some() && args.get("on").is_some() {
            return Err("a pixel picks what the view shows: name the step's face with 'select', or point at it with 'at'".into());
        }
        let kind = match str_arg(args, "kind") {
            None | Some("any") => RayFilter::Single(None),
            Some(k) => RayFilter::parse(k).ok_or_else(|| format!("'kind' is any, edit, crease, edges, spot, feature, body, face, edge, chain, vertex, or a '+' combination; not '{k}'"))?,
        };
        let adding = args.get("add").and_then(Value::as_bool) == Some(true);
        let edge_loop = args.get("loop").and_then(Value::as_bool) == Some(true);
        // The view's ray, or a pixel of a render's view.
        let ray = match (args.get("ray"), args.get("camera")) {
            (Some(r), _) => {
                let from = point_arg::<3>(r.get("from").ok_or("'ray' is {from dir}")?).map_err(|e| format!("'ray.from': {e}"))?;
                let dir = unit(point_arg::<3>(r.get("dir").ok_or("'ray' is {from dir}")?).map_err(|e| format!("'ray.dir': {e}"))?).ok_or("'ray.dir' has no length")?;
                let pixel = match args.get("pixel") {
                    Some(p) => Some(point_arg::<2>(p).map(|p| (p[0], p[1])).map_err(|e| format!("'pixel': {e}"))?),
                    None => None,
                };
                Some((from, dir, pixel))
            }
            (None, Some(camera)) => {
                let cam = crate::annotate::Cam::from_value(camera)?;
                let (Some(x), Some(y)) = (args.get("x").and_then(number), args.get("y").and_then(number)) else { return Err("with 'camera', 'x' and 'y' are the pixel in that view's picture".into()) };
                let (from, dir) = cam.ray(x, y)?;
                let pixel = match (cam.fov, cam.across) {
                    (Some(fov), _) => (0.0, 2.0 * (fov.to_radians() * 0.5).tan() / cam.h.max(1.0)),
                    (_, Some(across)) => (across / cam.w.max(1.0), 0.0),
                    _ => (0.0, 0.002),
                };
                Some((from, dir, Some(pixel)))
            }
            _ => None,
        };
        if let Some((from, dir, pixel)) = ray {
            if args.get("along").and_then(Value::as_bool) == Some(true) {
                let rows = self.along(from, dir, pixel)?;
                return Ok(self.view_rows(rows, None));
            }
            let want = self.want_at_ray(from, dir, pixel, kind, edge_loop)?;
            let gesture = if args.get("hover").and_then(Value::as_bool) == Some(true) { Gesture::Hover } else { Gesture::Click { add: adding } };
            return self.point_result(want, gesture, None, drain);
        }
        if let Some(r) = args.get("remove") {
            let ids: Vec<&str> = match r {
                Value::Arr(list) => list.iter().filter_map(Value::as_str).collect(),
                other => other.as_str().into_iter().collect(),
            };
            let before = self.picks.list.len();
            self.picks.list.retain(|p| !ids.contains(&p.id.as_str()));
            if self.picks.list.len() == before {
                return Err(format!("no pick {}: the picks are {}", ids.join(", "), self.picks.list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")));
            }
            self.picks.rev += 1;
            return Ok(self.picks_value(drain));
        }
        if args.get("clear").and_then(Value::as_bool) == Some(true) {
            if !self.picks.list.is_empty() {
                self.picks.list.clear();
                self.picks.rev += 1;
            }
            return Ok(self.picks_value(drain));
        }
        let (list, replace) = match (args.get("set"), args.get("add")) {
            (Some(list), _) => (list, true),
            (None, Some(list)) if !matches!(list, Value::Bool(_)) => (list, false),
            _ => return Ok(self.picks_value(drain)),
        };
        // a list of picks, or one
        let items: Vec<&Value> = match list {
            Value::Arr(items) => items.iter().collect(),
            one => vec![one],
        };
        let best_effort = args.get("best_effort").and_then(Value::as_bool) == Some(true);
        // Every pick resolves, or nothing changes (unless `best_effort` skips unresolved caps,
        // e.g. when a downward surface extrusion cuts all the way through as a through-hole).
        let mut picks = Vec::new();
        let mut problems = Vec::new();
        for (i, item) in items.iter().enumerate() {
            match self.want_of(item, !drain).and_then(|w| self.describe(&w)) {
                Ok(p) => picks.push(p),
                Err(e) => problems.push(format!("pick {}: {e}", i + 1)),
            }
        }
        if !best_effort && !problems.is_empty() {
            return Err(format!("{}. Nothing was changed", problems.join("; ")));
        }
        if replace && (!best_effort || !picks.is_empty()) {
            self.picks.list.clear();
            self.picks.rev += 1;
        }
        for p in picks {
            self.add_pick(p);
        }
        Ok(self.picks_value(drain))
    }
}

/// Picks in the order a ray meets them.
fn by_depth(a: &(Want, f64), b: &(Want, f64)) -> std::cmp::Ordering {
    a.1.total_cmp(&b.1)
}
