//! Exact STEP geometry in file axes, with lengths and occurrence translations in millimetres.
use crate::{guard, new_kernel, tessellate, Body, BrepError, CancelToken, Modelling, TessOptions};
use makepad_csg_brep::geom::step_matrix::IDENTITY;
use makepad_csg_brep_convert::brep::{to_kernel_body, to_record, Unsupported};
use makepad_csg_brep_ops::step_assembly::placed_bodies;
pub use makepad_csg_brep_ops::step_assembly::PlacedBody as Placement;
use makepad_csg_brep_record::step::product;
use makepad_csg_brep_step::{p21, topology};
pub use makepad_csg_brep_step::topology::Failure as StepItemFailure;
use makepad_csg_brep_step::write::product::{bodies as write_bodies, ExportBody, Header};
use makepad_csg_graph::{TriMesh, PRINT_CHORD};
use makepad_csg_math::{dvec3, Mat4d};
use std::collections::HashMap;

pub struct StepImport {
    /// Messages from the exchange translator, including geometry it could only partially read.
    pub warnings: Vec<String>,
    pub bodies: Vec<(Body, Placement)>,
    pub failures: Vec<StepItemFailure>,
}

pub struct StepMesh {
    pub mesh: TriMesh,
    pub failures: Vec<StepItemFailure>,
}

struct ParseProgress<'a>(&'a CancelToken);
impl p21::Progress for ParseProgress<'_> {
    fn cancelled(&self) -> bool { self.0.is_cancelled() }
    fn progress(&self, _: &'static str, _: usize, _: usize) {}
}

/// Read an exchange on the model worker. Each body has its own placement, including repeated parts.
pub fn import_step(text: &str, cancel: &CancelToken) -> Result<StepImport, BrepError> {
    cancel.check()?;
    if !crate::engine::on_worker() {
        return crate::engine::step_bodies(text, cancel);
    }
    let parsed = p21::parse_with(text, Some(&ParseProgress(cancel)));
    cancel.check()?;
    let ex = parsed.map_err(|e| BrepError::Input(e.to_string()))?;
    let token = guard::current_token().ok_or_else(|| BrepError::Internal("STEP worker has no cancellation token".into()))?;
    let decoded = topology::read_solids_until(&ex, None, &token);
    cancel.check()?;
    let assembly = product::read(&ex).and_then(|p| placed_bodies(&p)).map_err(BrepError::Input)?;
    let mut placements = HashMap::<u64, Vec<Placement>>::new();
    for occurrence in assembly {
        for entity in topology::items(&ex, occurrence.entity) {
            placements.entry(entity).or_default().push(Placement { entity, ..occurrence });
        }
    }
    let mut kernel = new_kernel(Modelling::Exact);
    let mut out = StepImport { bodies: Vec::new(), failures: decoded.failures, warnings: Vec::new() };
    for solid in decoded.solids {
        cancel.check()?;
        let item = solid.item;
        let body = match to_kernel_body(&mut kernel, &solid.brep, false) {
            Ok(body) => body,
            Err(e) => {
                cancel.check()?;
                out.failures.push(StepItemFailure { item, message: e.to_string() });
                continue;
            }
        };
        let mut copies = placements.remove(&item).unwrap_or_default();
        // A bare solid, outside the product structure, is already in the file frame.
        let last = copies.pop().unwrap_or(Placement { entity: item, transform: IDENTITY });
        for placement in copies {
            cancel.check()?;
            out.bodies.push((body.clone_standing_for_self_keeping_definitions()?, placement));
        }
        out.bodies.push((body, last));
    }
    cancel.check()?;
    Ok(out)
}

/// Write one STEP part on the model worker. Bodies are written in their current coordinates
/// (millimetres), with no placements. Apply any occurrence placements before calling.
pub fn export_step(mut bodies: Vec<(String, Body)>, file_name: &str, cancel: &CancelToken) -> Result<String, BrepError> {
    cancel.check()?;
    if !crate::engine::on_worker() {
        return crate::engine::step_text(bodies, file_name, cancel);
    }
    write_step(&mut bodies, file_name, cancel)
}

pub(crate) fn write_step(bodies: &mut [(String, Body)], file_name: &str, cancel: &CancelToken) -> Result<String, BrepError> {
    if bodies.is_empty() {
        return Err(BrepError::Input("nothing to export".into()));
    }
    let mut kernel = new_kernel(Modelling::Exact);
    let mut records = Vec::with_capacity(bodies.len());
    for (name, body) in bodies {
        cancel.check()?;
        let (record, _) = to_record(&mut kernel, body).map_err(|error| match error {
            Unsupported::Kernel(e) => match BrepError::from(e) {
                BrepError::Kernel(reason) => BrepError::Kernel(format!("{name}: {reason}")),
                BrepError::Internal(reason) => BrepError::Internal(format!("{name}: {reason}")),
                other => other,
            },
            Unsupported::Invalid(reason) | Unsupported::NotYet(reason) => BrepError::Input(format!("{name}: {reason}")),
        })?;
        if record.faces.is_empty() {
            return Err(BrepError::Input(format!("{name}: body has no faces to export")));
        }
        records.push((name.as_str(), record));
    }
    cancel.check()?;
    let bodies = records.iter().map(|(name, record)| ExportBody {
        name: (*name).into(), record, color: None, faces: Vec::new(), layer: String::new(),
    }).collect();
    let header = Header {
        file_name: file_name.into(), preprocessor_version: "Makepad Fab".into(),
        originating_system: "Makepad Fab".into(), ..Default::default()
    };
    let text = write_bodies(bodies, &header).map_err(|e| BrepError::Input(e.to_string()))?;
    cancel.check()?;
    Ok(text)
}

impl StepImport {
    pub(crate) fn mesh(mut self, cancel: &CancelToken) -> Result<StepMesh, BrepError> {
        let options = TessOptions { chord: PRINT_CHORD, ..TessOptions::default() };
        let kernel = new_kernel(Modelling::Exact);
        let mut mesh = TriMesh::new();
        // import_step groups the occurrences of one entity. Cut its triangles only once.
        for group in self.bodies.chunk_by_mut(|a, b| a.1.entity == b.1.entity) {
            cancel.check()?;
            let (body, placement) = &mut group[0];
            let part = match tessellate(&kernel, body, &options) {
                Ok(part) => part.mesh,
                Err(error) => {
                    cancel.check()?;
                    self.failures.push(StepItemFailure { item: placement.entity, message: error.to_string() });
                    continue;
                }
            };
            for (_, occurrence) in group {
                cancel.check()?;
                append_placed(&mut mesh, &part, occurrence)?;
            }
        }
        Ok(StepMesh { mesh, failures: self.failures })
    }
}

fn append_placed(out: &mut TriMesh, part: &TriMesh, occurrence: &Placement) -> Result<(), BrepError> {
    let offset = u32::try_from(out.vertices.len()).map_err(|_| BrepError::Input("STEP mesh exceeds the index range".into()))?;
    if part.vertices.len() > (u32::MAX - offset) as usize {
        return Err(BrepError::Input("STEP mesh exceeds the index range".into()));
    }
    // STEP's row-vector matrix has the same memory order as the column-major Mat4d.
    let rows = occurrence.transform;
    let matrix = Mat4d { v: std::array::from_fn(|i| rows[i / 4][i % 4]) };
    let [x, y, z, _] = rows.map(|v| dvec3(v[0], v[1], v[2]));
    let mirrored = x.cross(y).dot(z) < 0.0;
    let corners = if mirrored { [0, 2, 1] } else { [0, 1, 2] };
    let sign = if mirrored { -1.0 } else { 1.0 };
    let (nx, ny, nz) = (y.cross(z) * sign, z.cross(x) * sign, x.cross(y) * sign);
    out.vertices.extend(part.vertices.iter().map(|&p| matrix.transform_point(p)));
    let normals = part.exact_normals();
    for (i, tri) in part.triangles.iter().enumerate() {
        out.triangles.push(corners.map(|j| offset + tri[j]));
        for j in corners {
            let n = normals.map_or_else(|| part.triangle_normal(i), |all| all[3 * i + j]);
            out.corner_normals.push((nx * n.x + ny * n.y + nz * n.z).normalize());
        }
    }
    Ok(())
}
