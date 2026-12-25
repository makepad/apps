//! STEP (ISO 10303-21) export: AP242 product structure, assemblies, names and colours.
//!
//! Each body's record is written as it is, the exact B-rep, by
//! [`topology`]: its material regions as solids, its open shells as a
//! surface model. Around it this writes one header, a representation context that states the
//! loosest body's accuracy (and one for each finer accuracy, which the bodies that have it are
//! written in), a product per part with its shape representation, named solids, surface and
//! face colours, and assemblies as
//! next-assembly-usage occurrences placed by item-defined transformations (the structure the
//! CAx-IF recommends and our reader follows), and each body's presentation layer as a
//! `PRESENTATION_LAYER_ASSIGNMENT` of its solids and surface model. Identical geometric entities (points, directions,
//! placements, curves, surfaces) are written once and referenced; ids are dense from `#1`.
//!
//! A body's physical material ([`Material`]) is written as the CAx-IF's recommended practices
//! for material identification and density give it ("material as property", their section 4):
//! a `PROPERTY_DEFINITION` named `material property` for its name, whose representation holds a
//! `DESCRIPTIVE_REPRESENTATION_ITEM` (the material's id and name), and one for its density, whose
//! representation holds a `MEASURE_REPRESENTATION_ITEM` named `density measure`, a
//! `POSITIVE_RATIO_MEASURE` in grams per cubic centimetre (a `DERIVED_UNIT` of the gram and the
//! centimetre). Both are properties of the part's `PRODUCT_DEFINITION` when every body of the
//! part that is written has the same material; otherwise each body with a material has them on a
//! `SHAPE_ASPECT` of the part's shape that its solids and surface model represent, as the
//! practice gives for a part whose solids have materials of their own. A body with no material
//! writes none of this.
//!
//! [`products`] writes products and assemblies, [`bodies`] the bodies of one part, and
//! [`solidcore_bodies`] solidcore bodies (`solidcore_ops::Body`) as one part, in one call.
//!
//! Origin: moved from SolidCraft's STEP export adapter (MIT OR Apache-2.0) with its history
//! (RFC 0003, 1.7).

use std::fmt::Write as _;

use solidcore_record::Vec3;
use solidcore_record::brep::Brep;
use solidcore_record::step::protocol::Ap242Edition;

use super::{GeomWriter, Writer, string, topology};
use crate::p21::Param;
use crate::vec::Vec3Geom as _;

/// A surface colour: sRGB as 0..1, its opacity (1 = opaque) and its name (`COLOUR_RGB`'s name,
/// empty for none).
#[derive(Clone, Debug, PartialEq)]
pub struct Colour {
    /// Red, green and blue, each from 0 to 1; anything else is refused ([`ExportError::Colour`]).
    pub rgb: [f32; 3],
    /// Opacity from 0 (invisible) to 1 (opaque); anything else is refused.
    pub opacity: f32,
    /// The colour's name (`COLOUR_RGB`'s name), empty for none.
    pub name: String,
}

/// A named body to export (coordinates in its part's frame, mm): its record, its colour if it has
/// one, and the faces with colours of their own (the record's face index and its colour).
pub struct ExportBody<'a> {
    /// The body's name: its solids' and surface model's name.
    pub name: String,
    /// The body's B-rep record, written as it is.
    pub record: &'a Brep,
    /// The colour of the whole body, if it has one.
    pub color: Option<Colour>,
    /// Faces with colours of their own: an index into the record's faces (one out of range is
    /// refused, [`ExportError::Face`]) and its colour.
    pub faces: Vec<(usize, Colour)>,
    /// The presentation layer the body is on, empty for none: bodies with the same layer name,
    /// in any product, are assigned to one `PRESENTATION_LAYER_ASSIGNMENT` named so.
    pub layer: String,
    /// The body's physical material, if the file is to state one (see the module's note).
    pub material: Option<Material>,
}

/// A physical material as a STEP file states it: its name and its density.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// The material's name, written as both the id and the name of its
    /// `DESCRIPTIVE_REPRESENTATION_ITEM`.
    pub name: String,
    /// Its density in grams per cubic centimetre: above 0 and finite, anything else is refused
    /// ([`ExportError::Material`]).
    pub density: f64,
}

/// A part or assembly: its own bodies and placed child products.
pub struct ExportProduct<'a> {
    /// `PRODUCT.id`; empty means no part number.
    pub part_number: String,
    /// `PRODUCT_DEFINITION_FORMATION.id`.
    pub revision: String,
    /// The product's name; `Part` when blank.
    pub name: String,
    /// The product's own bodies, in its frame.
    pub bodies: Vec<ExportBody<'a>>,
    /// (child product index, rigid placement in this product, column-major 4×4, occurrence name).
    pub children: Vec<(usize, [[f64; 4]; 4], String)>,
}

/// STEP text with the exact correspondence from input faces and edges to written entities.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    /// The complete Part 21 exchange structure.
    pub text: String,
    /// `ADVANCED_FACE` entity ids, indexed by input product, body and record face.
    /// An unreachable product has no body maps; a face used by no shell has id 0.
    pub face_ids: Vec<Vec<Vec<u64>>>,
    /// `EDGE_CURVE` entity ids, indexed as `face_ids` by product and body, then record edge.
    /// An edge used by no written face has id 0, and so has a whole sphere's seam, unless it was
    /// asked for ([`bodies_keeping_edges`]).
    pub edge_ids: Vec<Vec<Vec<u64>>>,
    /// `VERTEX_POINT` entity ids, indexed as `face_ids` by product and body, then record vertex.
    /// A vertex no written edge ends at has id 0.
    pub vertex_ids: Vec<Vec<Vec<u64>>>,
}

/// The FILE_NAME preprocessor version SolidCraft's exports write. The reader knows its own files
/// by it: a surface model of closed shells only, in such a file, is a closed surface
/// (`crate::topology`), where in another system's file it is taken as the solid it encloses.
pub const PREPROCESSOR: &str = "SolidCraft";

/// The application protocol the exchange declares: its `FILE_SCHEMA`, its application context
/// and its protocol definition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StepSchema {
    /// ISO 10303-242 (`AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF`), the default: exact
    /// bodies, assemblies, colours and layers.
    #[default]
    Ap242,
    /// ISO 10303-214 (`AUTOMOTIVE_DESIGN`): the same content, for readers that take no AP242.
    Ap214,
    /// ISO 10303-203 edition 2
    /// (`AP203_CONFIGURATION_CONTROLLED_3D_DESIGN_OF_MECHANICAL_PARTS_AND_ASSEMBLIES_MIM_LF`):
    /// bodies and assemblies; colours and layers are left out.
    Ap203Ed2,
}

impl StepSchema {
    /// The `FILE_SCHEMA` name with its object identifier; `edition` is AP242's.
    pub fn file_schema(self, edition: Ap242Edition) -> String {
        match self {
            Self::Ap242 => edition.schema(),
            Self::Ap214 => "AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }".to_owned(),
            Self::Ap203Ed2 => "AP203_CONFIGURATION_CONTROLLED_3D_DESIGN_OF_MECHANICAL_PARTS_AND_ASSEMBLIES_MIM_LF { 1 0 10303 403 1 1 4 }".to_owned(),
        }
    }

    /// `APPLICATION_CONTEXT`'s application.
    fn application(self) -> &'static str {
        match self {
            Self::Ap242 => "managed model based 3d engineering",
            Self::Ap214 => "core data for automotive mechanical design processes",
            Self::Ap203Ed2 => "configuration controlled 3d designs of mechanical parts and assemblies",
        }
    }

    /// `APPLICATION_PROTOCOL_DEFINITION`'s schema name and year; `edition` is AP242's.
    fn protocol(self, edition: Ap242Edition) -> (&'static str, i64) {
        match self {
            Self::Ap242 => ("ap242_managed_model_based_3d_engineering", edition.year()),
            Self::Ap214 => ("automotive_design", 2000),
            Self::Ap203Ed2 => ("ap203_configuration_controlled_3d_design_of_mechanical_parts_and_assemblies", 2011),
        }
    }

    /// Whether colours (`STYLED_ITEM`) and layers (`PRESENTATION_LAYER_ASSIGNMENT`) are written.
    fn presentation(self) -> bool {
        self != Self::Ap203Ed2
    }
}

/// Header fields. Each is written as given; an empty field is written as an empty string.
#[derive(Clone, Debug, Default)]
pub struct Header {
    /// The application protocol the file is written as; AP242 by default.
    pub schema: StepSchema,
    /// Part number for a single-part export; empty means unspecified.
    pub part_number: String,
    /// Revision in `PRODUCT_DEFINITION_FORMATION.id` for a single-part export; empty means unspecified.
    pub revision: String,
    /// FILE_NAME name (the file's own name).
    pub file_name: String,
    /// FILE_NAME time stamp (ISO 8601), empty when unknown.
    pub time_stamp: String,
    /// FILE_NAME author.
    pub author: String,
    /// FILE_NAME organization.
    pub organization: String,
    /// FILE_DESCRIPTION text.
    pub description: String,
    /// FILE_NAME preprocessor version: the program that wrote the file.
    pub preprocessor_version: String,
    /// FILE_NAME originating system: the system the model comes from.
    pub originating_system: String,
    /// The AP242 edition an [`StepSchema::Ap242`] file declares. It changes the header and the protocol's year alone:
    /// every record written here is one Edition 1 has and the later editions keep.
    pub edition: Ap242Edition,
}

/// Why products could not be written.
#[derive(Clone, Debug, PartialEq)]
pub enum ExportError {
    /// No product, a root that is not one of them, or no body with a face in the products the
    /// root reaches.
    Nothing,
    /// A child that is not one of the products.
    BadReference,
    /// A product that contains itself (or a tree deeper than 64).
    Recursive,
    /// A placement that is not a rotation and a translation.
    NotRigid,
    /// A body's record that does not write.
    Body {
        /// The body's name.
        name: String,
        /// Why the writer refused it.
        reason: String,
    },
    /// A solidcore body whose record could not be made.
    Record {
        /// The body's name.
        name: String,
        /// Why its record could not be made.
        reason: String,
    },
    /// A body or face colour with a component or opacity that is not a number from 0 to 1.
    Colour {
        /// The body's name.
        name: String,
    },
    /// A body whose geometry holds a number that is not finite (a coordinate, a weight, a knot):
    /// STEP has no form for it.
    NotFinite {
        /// The body's name.
        name: String,
    },
    /// A body's material with a density that is not a finite number above 0.
    Material {
        /// The body's name.
        name: String,
    },
    /// A face colour for a face the body's record does not have.
    Face {
        /// The body's name.
        name: String,
        /// The face index given.
        face: usize,
        /// How many faces the record has.
        faces: usize,
    },
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Nothing => f.write_str("nothing to export"),
            Self::BadReference => f.write_str("bad component reference"),
            Self::Recursive => f.write_str("the component tree is recursive"),
            Self::NotRigid => f.write_str("component placements must be rigid (rotation and translation) to export as STEP"),
            Self::Body { name, reason } => write!(f, "STEP export of '{name}': {reason}"),
            Self::Record { name, reason } => write!(f, "STEP export of '{name}': no record: {reason}"),
            Self::Colour { name } => write!(f, "STEP export of '{name}': a colour or opacity is not a number from 0 to 1"),
            Self::NotFinite { name } => write!(f, "STEP export of '{name}': its geometry holds a number that is not finite"),
            Self::Material { name } => write!(f, "STEP export of '{name}': its material's density is not a number above 0"),
            Self::Face { name, face, faces } => write!(f, "STEP export of '{name}': face {face} has a colour, but the body has {faces} faces"),
        }
    }
}

impl std::error::Error for ExportError {}

type Result<T> = std::result::Result<T, ExportError>;

/// The least distance uncertainty written (mm).
const MIN_UNCERTAINTY: f64 = 1e-6;

fn s(text: &str) -> Param {
    Param::Str(text.to_string())
}
fn r(id: u64) -> Param {
    Param::Ref(id)
}
fn refs(ids: &[u64]) -> Param {
    Param::List(ids.iter().map(|i| r(*i)).collect())
}

/// The placement's origin, z and x axes; refused unless it is a rotation and a translation.
///
/// `m` is column-major: `m[0]`, `m[1]` and `m[2]` are the x, y and z axes and `m[3]` the
/// origin, each with its homogeneous entry last. The axes must be unit length, mutually
/// orthogonal and right-handed, and the bottom row (`m[0..3][3]`, `m[3][3]`) must be `0 0 0 1`,
/// each within 1e-6.
fn rigid_frame(m: &[[f64; 4]; 4]) -> Result<([f64; 3], [f64; 3], [f64; 3])> {
    let axis = |c: &[f64; 4]| Vec3::new(c[0], c[1], c[2]);
    let (x, y, z) = (axis(&m[0]), axis(&m[1]), axis(&m[2]));
    // Products by the kernel (`Vec3Geom`); here they are only compared with the tolerances.
    let dot = |a: Vec3, b: Vec3| a.dot(b);
    let cross = x.cross(y);
    let unit = |a: Vec3| (dot(a, a) - 1.0).abs() < 1e-6;
    let rotation =
        unit(x) && unit(y) && unit(z) && dot(x, y).abs() < 1e-6 && dot(x, z).abs() < 1e-6 && dot(y, z).abs() < 1e-6 && dot(cross, z) > 0.999_999;
    let affine = m[0][3].abs() < 1e-6 && m[1][3].abs() < 1e-6 && m[2][3].abs() < 1e-6 && (m[3][3] - 1.0).abs() < 1e-6;
    if !rotation || !affine || m.iter().flatten().any(|v| !v.is_finite()) {
        return Err(ExportError::NotRigid);
    }
    Ok(([m[3][0], m[3][1], m[3][2]], [z.x, z.y, z.z], [x.x, x.y, x.z]))
}

/// STEP text for products with bodies and assembly placements, as the protocol `header.schema`
/// names (AP242 by default); `root` is the top product.
///
/// # Errors
///
/// [`ExportError`]: nothing to write, a bad child reference, a recursive tree, a placement that
/// is not rigid, or a body whose record the writer refuses.
pub fn products(products: &[ExportProduct], root: usize, header: &Header) -> Result<String> {
    products_with_face_ids(products, root, header).map(|written| written.text)
}

/// [`products`] with the written entity id of every input record face and edge.
///
/// # Errors
///
/// As [`products`].
pub fn products_with_face_ids(products: &[ExportProduct], root: usize, header: &Header) -> Result<Exported> {
    products_with_face_names(products, root, header, |_, _, _| String::new())
}

/// Write AP242 products, naming each ADVANCED_FACE from its product, body and record face index.
/// An empty string leaves a face unnamed. Several faces can have the same name.
///
/// # Errors
///
/// As [`products`].
pub fn products_with_face_names(
    products: &[ExportProduct],
    root: usize,
    header: &Header,
    face_name: impl Fn(usize, usize, usize) -> String,
) -> Result<Exported> {
    products_naming(products, root, header, face_name, |_, _, _| false)
}

/// [`products_with_face_names`], writing as an EDGE_CURVE each edge `keep_edge` picks (by product,
/// body and record edge index) because something added to the file refers to it: a whole sphere's
/// seam is otherwise left out ([`topology`]).
fn products_naming(
    products: &[ExportProduct],
    root: usize,
    header: &Header,
    face_name: impl Fn(usize, usize, usize) -> String,
    keep_edge: impl Fn(usize, usize, usize) -> bool,
) -> Result<Exported> {
    if products.is_empty() || root >= products.len() {
        return Err(ExportError::Nothing);
    }
    // Products reachable from the root.
    let mut reach = vec![false; products.len()];
    let mut todo = vec![root];
    while let Some(p) = todo.pop() {
        if let Some(seen) = reach.get_mut(p)
            && !*seen
        {
            *seen = true;
            if let Some(x) = products.get(p) {
                todo.extend(x.children.iter().map(|(c, _, _)| *c));
            }
        }
    }
    let reached: Vec<(usize, &ExportProduct)> = products.iter().enumerate().filter(|(i, _)| reach.get(*i).copied().unwrap_or(false)).collect();
    // Only these are written: bodies in products the root does not reach do not count, and
    // neither do bodies with no face (they write no shape).
    if !reached.iter().flat_map(|(_, p)| &p.bodies).any(|b| !b.record.faces.is_empty()) {
        return Err(ExportError::Nothing);
    }
    for p in products {
        if p.children.iter().any(|(c, _, _)| *c >= products.len()) {
            return Err(ExportError::BadReference);
        }
    }
    if recursive(products, root) {
        return Err(ExportError::Recursive);
    }
    for b in reached.iter().flat_map(|(_, p)| &p.bodies) {
        let colours = b.color.iter().chain(b.faces.iter().map(|(_, c)| c));
        if colours.flat_map(|c| c.rgb.iter().chain(std::iter::once(&c.opacity))).any(|v| !(0.0..=1.0).contains(v)) {
            return Err(ExportError::Colour { name: b.name.clone() });
        }
        if b.record.vertices.iter().any(|v| v.point.iter().any(|x| !x.is_finite())) {
            return Err(ExportError::NotFinite { name: b.name.clone() });
        }
        if b.material.as_ref().is_some_and(|m| !(m.density.is_finite() && m.density > 0.0)) {
            return Err(ExportError::Material { name: b.name.clone() });
        }
        let faces = b.record.faces.len();
        if let Some(&(face, _)) = b.faces.iter().find(|(i, _)| *i >= faces) {
            return Err(ExportError::Face { name: b.name.clone(), face, faces });
        }
    }
    // The file's context states the loosest accuracy of the bodies ([`accuracy`]); a body whose
    // own accuracy is finer has a context of its own stating it, so a reader takes each body as
    // good as it is and not as good as the loosest body beside it.
    let uncertainty = reached.iter().flat_map(|(_, p)| &p.bodies).map(|b| accuracy(b.record)).fold(MIN_UNCERTAINTY, f64::max);

    let mut w = Writer::after(head(header));
    let app = w.add_distinct("APPLICATION_CONTEXT", &[s(header.schema.application())]);
    let (protocol, year) = header.schema.protocol(header.edition);
    w.add_distinct("APPLICATION_PROTOCOL_DEFINITION", &[s("international standard"), s(protocol), Param::Int(year), r(app)]);
    // AP203 edition 2 has no presentation: colours and layers are left out of it.
    let presentation = header.schema.presentation();
    let pctx = w.add_distinct("PRODUCT_CONTEXT", &[s(""), r(app), s("mechanical")]);
    let pdctx = w.add_distinct("PRODUCT_DEFINITION_CONTEXT", &[s("part definition"), r(app), s("design")]);
    let mm = w.add_complex(&[
        ("LENGTH_UNIT", vec![]),
        ("NAMED_UNIT", vec![Param::Derived]),
        ("SI_UNIT", vec![Param::Enum("MILLI".into()), Param::Enum("METRE".into())]),
    ]);
    let rad = w.add_complex(&[
        ("NAMED_UNIT", vec![Param::Derived]),
        ("PLANE_ANGLE_UNIT", vec![]),
        ("SI_UNIT", vec![Param::Null, Param::Enum("RADIAN".into())]),
    ]);
    let sr = w.add_complex(&[
        ("NAMED_UNIT", vec![Param::Derived]),
        ("SI_UNIT", vec![Param::Null, Param::Enum("STERADIAN".into())]),
        ("SOLID_ANGLE_UNIT", vec![]),
    ]);
    let units = [mm, rad, sr];
    let ctx = context(&mut w, units, uncertainty, 1);
    // The contexts of bodies finer than the file's, by their accuracy's bits.
    let mut finer: Vec<(u64, u64)> = Vec::new();
    let origin =
        GeomWriter::new(&mut w).placement(&crate::geom::Placement { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], ref_direction: [1.0, 0.0, 0.0] });

    // Placements of children inside each parent, made before the parent's representation.
    let mut placements: Vec<Vec<u64>> = vec![Vec::new(); products.len()];
    for &(pi, p) in &reached {
        for (_, m, _) in &p.children {
            let (t, z, x) = rigid_frame(m)?;
            let mut g = GeomWriter::new(&mut w);
            let (pt, dz, dx) = (g.point(t), g.direction(z), g.direction(x));
            // Its own entity: it is an item of the parent's representation.
            let a = w.add_distinct("AXIS2_PLACEMENT_3D", &[s(""), r(pt), r(dz), r(dx)]);
            if let Some(v) = placements.get_mut(pi) {
                v.push(a);
            }
        }
    }
    let mut pd = vec![0u64; products.len()];
    let mut shape_rep = vec![0u64; products.len()];
    let mut product_ids = Vec::new();
    let mut styled = Vec::new();
    // Layers by name, in the order they are first met, with the items assigned to each.
    let mut layers: Vec<(&str, Vec<u64>)> = Vec::new();
    // The density unit, written with the first material.
    let mut density_unit: Option<u64> = None;
    let mut face_ids: Vec<Vec<Vec<u64>>> = products.iter().map(|_| Vec::new()).collect();
    let mut edge_ids: Vec<Vec<Vec<u64>>> = products.iter().map(|_| Vec::new()).collect();
    let mut vertex_ids: Vec<Vec<Vec<u64>>> = products.iter().map(|_| Vec::new()).collect();
    for &(pi, p) in &reached {
        let name = product_name(p);
        let prod = w.add_distinct("PRODUCT", &[s(&p.part_number), s(&name), s(""), refs(&[pctx])]);
        product_ids.push(prod);
        let pdf = w.add_distinct("PRODUCT_DEFINITION_FORMATION", &[s(&p.revision), s(""), r(prod)]);
        let d = w.add_distinct("PRODUCT_DEFINITION", &[s("design"), s(""), r(pdf), r(pdctx)]);
        let pds = w.add_distinct("PRODUCT_DEFINITION_SHAPE", &[s(""), s(""), r(d)]);
        // A named property distinguishes an explicit identifier such as BODY-1 from a
        // generated display name. An absent identifier stays empty in PRODUCT.id.
        if !p.part_number.is_empty() {
            let property = w.add_distinct("PROPERTY_DEFINITION", &[s("part_number"), s(""), r(d)]);
            let item = w.add_distinct("DESCRIPTIVE_REPRESENTATION_ITEM", &[s(""), s(&p.part_number)]);
            let rep = w.add_distinct("REPRESENTATION", &[s(""), refs(&[item]), r(ctx)]);
            w.add_distinct("PROPERTY_DEFINITION_REPRESENTATION", &[r(property), r(rep)]);
        }
        let mut items = vec![origin];
        items.extend(placements.get(pi).into_iter().flatten().copied());
        let srep = w.add_distinct("SHAPE_REPRESENTATION", &[s(&name), refs(&items), r(ctx)]);
        w.add_distinct("SHAPE_DEFINITION_REPRESENTATION", &[r(pds), r(srep)]);
        if let Some(slot) = pd.get_mut(pi) {
            *slot = d;
        }
        if let Some(slot) = shape_rep.get_mut(pi) {
            *slot = srep;
        }
        // The product's solids and its sheets, each in runs of bodies that come one after another
        // and share the context that states their accuracy. SolidCraft's reader meets a product's
        // linked representations last written first, and a file with one context gave it every
        // sheet, then every solid, each in body order: the runs are written in the reverse of
        // that, so it meets the bodies in the same order (a link update keeps body names by
        // position), and a file whose bodies are all as accurate is written as it was.
        let (mut solid_runs, mut sheet_runs): (Vec<(u64, Vec<u64>)>, Vec<(u64, Vec<u64>)>) = (Vec::new(), Vec::new());
        let mut product_faces = Vec::new();
        // Each written body's material, items and context, for its material property.
        let mut materials: Vec<(&ExportBody, Vec<u64>, u64)> = Vec::new();
        let mut product_edges = Vec::new();
        let mut product_vertices = Vec::new();
        for (bi, b) in p.bodies.iter().enumerate() {
            let before = w.non_finite();
            let written = topology::brep_with_face_names(&mut GeomWriter::new(&mut w), b.record, &b.name, &|fi| face_name(pi, bi, fi), &|e| {
                keep_edge(pi, bi, e)
            })
            .map_err(|reason| ExportError::Body { name: b.name.clone(), reason })?;
            if w.non_finite() != before {
                return Err(ExportError::NotFinite { name: b.name.clone() });
            }
            let items: Vec<u64> = written.solids.iter().copied().chain(written.sheets).chain(written.closed_sheets).collect();
            if let Some(c) = b.color.as_ref().filter(|_| presentation) {
                for item in &items {
                    styled.push(style(&mut w, *item, c));
                }
            }
            let layer = b.layer.trim();
            if presentation && !layer.is_empty() && !items.is_empty() {
                match layers.iter_mut().find(|(name, _)| *name == layer) {
                    Some((_, assigned)) => assigned.extend(&items),
                    None => layers.push((layer, items.clone())),
                }
            }
            // Faces with colours of their own.
            for (index, c) in b.faces.iter().filter(|_| presentation) {
                if let Some(&face) = written.faces.get(*index).filter(|id| **id != 0) {
                    styled.push(style(&mut w, face, c));
                }
            }
            product_faces.push(written.faces);
            product_edges.push(written.edges);
            product_vertices.push(written.vertices);
            let own = accuracy(b.record);
            let body_ctx = if own < uncertainty {
                match finer.iter().find(|(bits, _)| *bits == own.to_bits()) {
                    Some(&(_, c)) => c,
                    None => {
                        let c = context(&mut w, units, own, finer.len() + 2);
                        finer.push((own.to_bits(), c));
                        c
                    }
                }
            } else {
                ctx
            };
            if !items.is_empty() {
                materials.push((b, items.clone(), body_ctx));
            }
            let surface_items: Vec<u64> = written.sheets.into_iter().chain(written.closed_sheets).collect();
            for (runs, items) in [(&mut solid_runs, written.solids), (&mut sheet_runs, surface_items)] {
                if items.is_empty() {
                    continue;
                }
                match runs.last_mut().filter(|(c, _)| *c == body_ctx) {
                    Some((_, list)) => list.extend(items),
                    None => runs.push((body_ctx, items)),
                }
            }
        }
        if let Some(slot) = face_ids.get_mut(pi) {
            *slot = product_faces;
        }
        if let Some(slot) = edge_ids.get_mut(pi) {
            *slot = product_edges;
        }
        if let Some(slot) = vertex_ids.get_mut(pi) {
            *slot = product_vertices;
        }
        let solids = solid_runs.into_iter().rev().map(|run| ("ADVANCED_BREP_SHAPE_REPRESENTATION", run));
        let sheets = sheet_runs.into_iter().rev().map(|run| ("MANIFOLD_SURFACE_SHAPE_REPRESENTATION", run));
        for (kind, (body_ctx, list)) in solids.chain(sheets) {
            let rep = w.add_distinct(kind, &[s(&name), refs(&[list, vec![origin]].concat()), r(body_ctx)]);
            w.add_distinct("SHAPE_REPRESENTATION_RELATIONSHIP", &[s(""), s(""), r(srep), r(rep)]);
        }
        // The part's material when all its written bodies share one, else each body's own.
        let first = materials.first().and_then(|(b, _, _)| b.material.as_ref());
        if let Some(m) = first.filter(|m| materials.iter().all(|(b, _, _)| b.material.as_ref() == Some(*m))) {
            material_property(&mut w, &mut density_unit, d, m, ctx);
        } else {
            for (b, items, body_ctx) in &materials {
                let Some(m) = &b.material else { continue };
                let aspect = w.add_distinct("SHAPE_ASPECT", &[s(&b.name), s(""), r(pds), Param::Enum("F".into())]);
                let shape = w.add_distinct("PROPERTY_DEFINITION", &[s(""), s(""), r(aspect)]);
                let rep = w.add_distinct("SHAPE_REPRESENTATION", &[s(&b.name), refs(items), r(*body_ctx)]);
                w.add_distinct("SHAPE_DEFINITION_REPRESENTATION", &[r(shape), r(rep)]);
                material_property(&mut w, &mut density_unit, aspect, m, ctx);
            }
        }
    }
    if !product_ids.is_empty() {
        w.add_distinct("PRODUCT_RELATED_PRODUCT_CATEGORY", &[s("part"), s(""), refs(&product_ids)]);
    }
    // Assembly occurrences.
    for &(pi, p) in &reached {
        for (k, (ci, _, oname)) in p.children.iter().enumerate() {
            let (Some(&parent_pd), Some(&child_pd), Some(&parent_sr), Some(&child_sr), Some(&target)) =
                (pd.get(pi), pd.get(*ci), shape_rep.get(pi), shape_rep.get(*ci), placements.get(pi).and_then(|v| v.get(k)))
            else {
                continue;
            };
            let nm = if oname.trim().is_empty() {
                format!("{}:{}", products.get(*ci).map(product_name).unwrap_or_default(), k + 1)
            } else {
                oname.clone()
            };
            let nauo = w.add_distinct("NEXT_ASSEMBLY_USAGE_OCCURRENCE", &[s(&nm), s(&nm), s(""), r(parent_pd), r(child_pd), Param::Null]);
            let pds = w.add_distinct("PRODUCT_DEFINITION_SHAPE", &[s(""), s(""), r(nauo)]);
            let idt = w.add_distinct("ITEM_DEFINED_TRANSFORMATION", &[s(""), s(""), r(origin), r(target)]);
            let rr = w.add_complex(&[
                ("REPRESENTATION_RELATIONSHIP", vec![s(""), s(""), r(child_sr), r(parent_sr)]),
                ("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION", vec![r(idt)]),
                ("SHAPE_REPRESENTATION_RELATIONSHIP", vec![]),
            ]);
            w.add_distinct("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION", &[r(rr), r(pds)]);
        }
    }
    if !styled.is_empty() {
        w.add_distinct("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION", &[s(""), refs(&styled), r(ctx)]);
    }
    for (name, assigned) in &layers {
        w.add_distinct("PRESENTATION_LAYER_ASSIGNMENT", &[s(name), s(""), refs(assigned)]);
    }

    let mut text = w.into_text();
    text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(Exported { text, face_ids, edge_ids, vertex_ids })
}

/// The file up to its first entity.
fn head(header: &Header) -> String {
    let mut text = String::new();
    text.push_str("ISO-10303-21;\nHEADER;\n");
    let _ = writeln!(text, "FILE_DESCRIPTION(({}),'2;1');", string(&header.description));
    let _ = writeln!(
        text,
        "FILE_NAME({},{},({}),({}),{},{},'');",
        string(&header.file_name),
        string(&header.time_stamp),
        string(&header.author),
        string(&header.organization),
        string(&header.preprocessor_version),
        string(&header.originating_system)
    );
    let _ = write!(text, "FILE_SCHEMA(({}));\nENDSEC;\nDATA;\n", string(&header.schema.file_schema(header.edition)));
    text
}

/// A body's accuracy: the loosest tolerance of its record, edges and vertices, at least
/// [`MIN_UNCERTAINTY`]. STEP keeps no tolerance per edge, so an edge that lies off its faces (an
/// intersection curve fitted within its tolerance) is only as good as its context says (#11997).
fn accuracy(r: &Brep) -> f64 {
    std::iter::once(r.tolerance)
        .chain(r.edges.iter().map(|e| e.tolerance))
        .chain(r.vertices.iter().map(|v| v.tolerance))
        .filter(|t| t.is_finite())
        .fold(MIN_UNCERTAINTY, f64::max)
}

/// A geometric representation context `Context #number` in millimetres, radians and steradians
/// (`units`) that states `uncertainty` mm as its distance accuracy.
fn context(w: &mut Writer, units: [u64; 3], uncertainty: f64, number: usize) -> u64 {
    let unc = w.add_distinct(
        "UNCERTAINTY_MEASURE_WITH_UNIT",
        &[Param::Typed("LENGTH_MEASURE".into(), vec![Param::Real(uncertainty)]), r(units[0]), s("distance_accuracy_value"), s("confusion accuracy")],
    );
    w.add_complex(&[
        ("GEOMETRIC_REPRESENTATION_CONTEXT", vec![Param::Int(3)]),
        ("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT", vec![refs(&[unc])]),
        ("GLOBAL_UNIT_ASSIGNED_CONTEXT", vec![refs(&units)]),
        ("REPRESENTATION_CONTEXT", vec![s(&format!("Context #{number}")), s("3D Context with UNIT and UNCERTAINTY")]),
    ])
}

/// The material `m` as the properties of `of` (a part's `PRODUCT_DEFINITION` or a
/// `SHAPE_ASPECT`): its name and its density in grams per cubic centimetre, the unit written once
/// into `unit`. Their representations are in the context `ctx`.
fn material_property(w: &mut Writer, unit: &mut Option<u64>, of: u64, m: &Material, ctx: u64) {
    let unit = *unit.get_or_insert_with(|| {
        let gram =
            w.add_complex(&[("MASS_UNIT", vec![]), ("NAMED_UNIT", vec![Param::Derived]), ("SI_UNIT", vec![Param::Null, Param::Enum("GRAM".into())])]);
        let cm = w.add_complex(&[
            ("LENGTH_UNIT", vec![]),
            ("NAMED_UNIT", vec![Param::Derived]),
            ("SI_UNIT", vec![Param::Enum("CENTI".into()), Param::Enum("METRE".into())]),
        ]);
        let per_gram = w.add_distinct("DERIVED_UNIT_ELEMENT", &[r(gram), Param::Real(1.0)]);
        let per_cm = w.add_distinct("DERIVED_UNIT_ELEMENT", &[r(cm), Param::Real(-3.0)]);
        w.add_distinct("DERIVED_UNIT", &[refs(&[per_gram, per_cm])])
    });
    let named = w.add_distinct("PROPERTY_DEFINITION", &[s("material property"), s("material name"), r(of)]);
    let item = w.add_distinct("DESCRIPTIVE_REPRESENTATION_ITEM", &[s(&m.name), s(&m.name)]);
    let rep = w.add_distinct("REPRESENTATION", &[s("material name"), refs(&[item]), r(ctx)]);
    w.add_distinct("PROPERTY_DEFINITION_REPRESENTATION", &[r(named), r(rep)]);
    let density = w.add_distinct("PROPERTY_DEFINITION", &[s("material property"), s("density"), r(of)]);
    let measure = Param::Typed("POSITIVE_RATIO_MEASURE".into(), vec![Param::Real(m.density)]);
    let item = w.add_distinct("MEASURE_REPRESENTATION_ITEM", &[s("density measure"), measure, r(unit)]);
    let rep = w.add_distinct("REPRESENTATION", &[s("density"), refs(&[item]), r(ctx)]);
    w.add_distinct("PROPERTY_DEFINITION_REPRESENTATION", &[r(density), r(rep)]);
}

/// A product's name as written: `Part` when it is blank.
fn product_name(p: &ExportProduct) -> String {
    if p.name.trim().is_empty() { "Part".to_string() } else { p.name.clone() }
}

/// The deepest assembly written: a product tree with more levels is refused as recursive.
const MAX_LEVELS: usize = 65;

/// Whether the tree under `root` contains a product inside itself, or has more than
/// [`MAX_LEVELS`] levels. Every child must be one of the products.
///
/// A depth-first walk that colours products as it goes (unvisited, on the current path, done)
/// and keeps for each done product its height (the levels from it down, itself included). A
/// product shared by several parents is walked once; reaching it again at a level checks the
/// levels below it from its height. The recursion is at most [`MAX_LEVELS`] deep.
fn recursive(products: &[ExportProduct], root: usize) -> bool {
    walk_tree(products, root).0
}

/// [`recursive`]'s answer and how many times the walk entered a product: at most once per
/// product plus once per child reference.
fn walk_tree(products: &[ExportProduct], root: usize) -> (bool, usize) {
    #[derive(Clone, Copy)]
    enum Mark {
        New,
        OnPath,
        Done(usize),
    }
    /// The height of `p`, entered at `level` (the root at 0); `None` for a cycle or too many levels.
    fn walk(products: &[ExportProduct], marks: &mut [Mark], visits: &mut usize, p: usize, level: usize) -> Option<usize> {
        *visits += 1;
        if level >= MAX_LEVELS {
            return None;
        }
        match marks.get(p).copied()? {
            Mark::OnPath => return None,
            Mark::Done(height) => return (level + height <= MAX_LEVELS).then_some(height),
            Mark::New => {}
        }
        if let Some(m) = marks.get_mut(p) {
            *m = Mark::OnPath;
        }
        let mut below = 0;
        for (c, _, _) in products.get(p).map(|x| x.children.as_slice()).unwrap_or_default() {
            below = below.max(walk(products, marks, visits, *c, level + 1)?);
        }
        if let Some(m) = marks.get_mut(p) {
            *m = Mark::Done(below + 1);
        }
        Some(below + 1)
    }
    let mut visits = 0;
    let bad = walk(products, &mut vec![Mark::New; products.len()], &mut visits, root, 0).is_none();
    (bad, visits)
}

/// A surface colour for an item (STYLED_ITEM chain; the styles are shared), named as its look is
/// (`COLOUR_RGB`'s name, read back on import) when it has a name.
fn style(w: &mut Writer, item: u64, colour: &Colour) -> u64 {
    let Colour { rgb: c, opacity, name } = colour;
    let opacity = *opacity;
    let rgb = w.add("COLOUR_RGB", &[s(name), Param::Real(c[0] as f64), Param::Real(c[1] as f64), Param::Real(c[2] as f64)]);
    let fasc = w.add("FILL_AREA_STYLE_COLOUR", &[s(""), r(rgb)]);
    let fas = w.add("FILL_AREA_STYLE", &[s(""), refs(&[fasc])]);
    let ssfa = w.add("SURFACE_STYLE_FILL_AREA", &[r(fas)]);
    // A see-through look states its transparency (1 = invisible) as a rendering property:
    // `SURFACE_STYLE_TRANSPARENT` belongs to the rendering properties, and readers that follow
    // the schema read it from `SURFACE_STYLE_RENDERING_WITH_PROPERTIES`, not from the side
    // style directly (#33772).
    let sides = if opacity < 1.0 {
        let tr = w.add("SURFACE_STYLE_TRANSPARENT", &[Param::Real((1.0 - opacity as f64).clamp(0.0, 1.0))]);
        let rendering = w.add("SURFACE_STYLE_RENDERING_WITH_PROPERTIES", &[Param::Enum("NORMAL_SHADING".into()), r(rgb), refs(&[tr])]);
        vec![ssfa, rendering]
    } else {
        vec![ssfa]
    };
    let sss = w.add("SURFACE_SIDE_STYLE", &[s(""), refs(&sides)]);
    let ssu = w.add("SURFACE_STYLE_USAGE", &[Param::Enum("BOTH".into()), r(sss)]);
    let psa = w.add("PRESENTATION_STYLE_ASSIGNMENT", &[refs(&[ssu])]);
    w.add_distinct("STYLED_ITEM", &[s("color"), refs(&[psa]), r(item)])
}

/// STEP text for the bodies of one part, named after the file (`Part` when it has no name).
///
/// # Errors
///
/// As [`products`].
pub fn bodies(bodies: Vec<ExportBody<'_>>, header: &Header) -> Result<String> {
    bodies_with_face_ids(bodies, header).map(|written| written.text)
}

/// [`bodies`] with face and edge entity ids under its one product, in input body order.
///
/// # Errors
///
/// As [`products`].
pub fn bodies_with_face_ids(bodies: Vec<ExportBody<'_>>, header: &Header) -> Result<Exported> {
    bodies_with_face_names(bodies, header, |_, _| String::new())
}

/// Write a flat STEP product with names for the supplied record faces and return their entity IDs.
///
/// # Errors
///
/// As [`products`].
pub fn bodies_with_face_names(bodies: Vec<ExportBody<'_>>, header: &Header, face_name: impl Fn(usize, usize) -> String) -> Result<Exported> {
    bodies_keeping_edges(bodies, header, face_name, |_, _| false)
}

/// [`bodies_with_face_names`], with each edge `keep_edge` picks (by body and record edge index)
/// written as an EDGE_CURVE even where it is a whole sphere's seam, for a caller that adds
/// something to the file that refers to it (a dimension, a datum).
///
/// # Errors
///
/// As [`products`].
pub fn bodies_keeping_edges(
    bodies: Vec<ExportBody<'_>>,
    header: &Header,
    face_name: impl Fn(usize, usize) -> String,
    keep_edge: impl Fn(usize, usize) -> bool,
) -> Result<Exported> {
    let name =
        if header.file_name.is_empty() { "Part".to_string() } else { strip_suffix(strip_suffix(&header.file_name, ".step"), ".stp").to_string() };
    let p = ExportProduct { part_number: header.part_number.clone(), revision: header.revision.clone(), name, bodies, children: Vec::new() };
    products_naming(&[p], 0, header, |_, body, face| face_name(body, face), |_, body, edge| keep_edge(body, edge))
}

/// `name` without every trailing `suffix`, compared without regard to ASCII case.
fn strip_suffix<'a>(mut name: &'a str, suffix: &str) -> &'a str {
    while let Some(cut) = name.len().checked_sub(suffix.len())
        && let (Some(head), Some(tail)) = (name.get(..cut), name.get(cut..))
        && tail.eq_ignore_ascii_case(suffix)
    {
        name = head;
    }
    name
}

/// STEP text for solidcore bodies as one part, each named: their records
/// ([`solidcore_ops::Body::to_record`]) written by [`bodies`], with no colours.
///
/// # Errors
///
/// [`ExportError::Record`] where a body's record cannot be made; otherwise as [`products`].
pub fn solidcore_bodies(named: &[(&str, &solidcore_ops::Body)], header: &Header) -> Result<String> {
    let mut records = Vec::new();
    for (name, body) in named {
        let (record, _) = body.to_record().map_err(|e| ExportError::Record { name: (*name).to_string(), reason: e.to_string() })?;
        records.push(record);
    }
    let list = named
        .iter()
        .zip(&records)
        .map(|((name, _), record)| ExportBody {
            name: (*name).to_string(),
            record,
            color: None,
            faces: Vec::new(),
            layer: String::new(),
            material: None,
        })
        .collect();
    bodies(list, header)
}

#[cfg(test)]
#[path = "product_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0016, T1.
