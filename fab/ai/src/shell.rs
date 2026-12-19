//! `fab.shell`: an exact part hollowed, open at its picked faces, by one number, the wall. The
//! view's Shell drags it at a handle on the face picked last; the AI gives it. Both write the same
//! edit: the part's body becomes `m.brep.shell(body, wall, {open: [faces]})` right after what it
//! was (`Edit::After`, the part keeping its name), and once that is written, its thickness. A
//! part whose body is a shell already has that shell's thickness set instead, from where it is. The plan is read
//! from the picks and the committed program; nothing is built for it.
use crate::picks::{Kind, Named, Pick};
use crate::round::{mm_arg, object_target, site_or_param, unit, written, Plan};
use crate::hoist::Own;
use crate::{Reply, Session};
use fab_model::params::{Kind as PKind, Template, Writes, AT_VALUE};
use makepad_model_script::lang::edit;

/// The tool's name, for the AI and for the view's own shells.
pub const TOOL: &str = "shell";

/// What a pick must be for a shell.
const NOTHING: &str = "pick the faces to leave open first (E): faces of one exact part";

/// The thinnest and thickest wall.
const LEAST: f64 = 0.1;
const MOST: f64 = 50.0;

impl Session {
    /// The shell of the faces among picks `ids` (none: all of them), open at them.
    /// Also supports whole-part targets (`object:<id>`) and non-exact (mesh/field) solids via `m.shell`.
    pub fn shell_plan(&mut self, ids: &[String]) -> Result<Plan, String> {
        if let Some(obj) = object_target(ids) {
            return self.shell_whole_object(obj);
        }
        let picks = self.chosen_picks(ids)?;
        let faces: Vec<&Pick> = picks.iter().filter(|p| p.kind == Kind::Face).collect();
        if let Some(&last) = faces.last() {
            let object = last.object.clone();
            if faces.iter().any(|p| p.object != object) {
                return Err("the picked faces are on different parts: shell one part at a time".into());
            }
            if let Some(b) = self.exact_topology(&last.on)? {
                return self.shell_exact(&faces, last, b);
            }
        }
        if let Some(last) = picks.last() {
            if self.exact_topology(&last.on)?.is_none() {
                return self.shell_non_exact(last);
            }
        }
        Err(NOTHING.into())
    }

    fn shell_whole_object(&mut self, obj: &str) -> Result<Plan, String> {
        let c = self.compiled.clone().ok_or("nothing is built yet")?;
        let params = self.params()?;
        let (inst, k) = c.part(obj).ok_or_else(|| format!("no solid '{obj}'"))?;
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to shell it", solid.id));
        }
        let exact = self.exact_topology(obj)?;
        let (lo, hi) = exact
            .as_ref()
            .map(|b| (b.measure.min, b.measure.max))
            .or_else(|| self.locate(obj).ok().and_then(|l| l.bounds))
            .unwrap_or(([-10.0; 3], [10.0; 3]));
        let thinnest = (0..3).map(|i| hi[i] - lo[i]).fold(f64::INFINITY, f64::min);
        let least = if exact.is_some() { LEAST } else { 0.2 };
        let most = (thinnest / 2.0 - 0.1).min(MOST);
        if most < least {
            return Err(format!("`{obj}` is {thinnest:.1} mm at its thinnest: too thin to shell"));
        }
        let sid = solid.id.clone();
        let file = inst.script.file.clone();
        let at = [(lo[0] + hi[0]) * 0.5, hi[1], (lo[2] + hi[2]) * 0.5];
        let dir = [0.0, 1.0, 0.0];
        if matches!(solid.proto, "BrepShell" | "Shell") {
            let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
            let call = edit::part_call(program, solid)?;
            let syn = &program.names.syntax;
            let fields = edit::call_fields(syn, &call, proto);
            let node = fields.iter().find(|(f, _)| f == "thickness").and_then(|(_, n)| syn.node(n.loc()));
            let (writes, base) = site_or_param(&params, inst, &sid, "thickness", node)?.ok_or_else(|| format!("`{sid}`'s thickness is not written in its call"))?;
            return Ok(Plan {
                object: obj.to_string(),
                label: "Shell".into(),
                says: format!("`{sid}` is a shell already: its wall"),
                template: Template { file, kind: PKind::Length, writes },
                then: None,
                value: base,
                min: least,
                max: most,
                step: 0.1,
                at,
                dir,
                picks: Vec::new(),
            });
        }
        let call = if exact.is_some() { "m.brep.shell" } else { "m.shell" };
        let template = Template {
            file: file.clone(),
            kind: PKind::Length,
            writes: Writes::After { solid: sid.clone(), code: format!("{call}({sid}, {AT_VALUE}, {{open: @top}})") },
        };
        let then = Template { file, kind: PKind::Length, writes: Writes::Set { site: format!("{sid}.thickness") } };
        Ok(Plan {
            object: obj.to_string(),
            label: "Shell".into(),
            says: format!("hollows `{sid}`, open at the top: `{sid}` becomes its shell"),
            template,
            then: Some(then),
            value: 0.0,
            min: least,
            max: most,
            step: 0.1,
            at,
            dir,
            picks: Vec::new(),
        })
    }

    fn shell_non_exact(&mut self, last: &Pick) -> Result<Plan, String> {
        let params = self.params()?;
        let (inst, k) = self.build_on(&[last])?;
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to shell it", solid.id));
        }
        let sid = solid.id.clone();
        let file = inst.script.file.clone();
        let (lo, hi) = self.locate(&last.on).ok().and_then(|l| l.bounds).unwrap_or(([-10.0; 3], [10.0; 3]));
        let thinnest = (0..3).map(|i| hi[i] - lo[i]).fold(f64::INFINITY, f64::min);
        let most = (thinnest / 2.0 - 0.1).min(MOST);
        if most < 0.2 {
            return Err(format!("`{}` is {thinnest:.1} mm at its thinnest: too thin to shell", last.on));
        }
        let (at, dir) = match last.at {
            Some((q, n)) => (q, unit(n).unwrap_or([0.0, 1.0, 0.0])),
            None => ([(lo[0] + hi[0]) * 0.5, hi[1], (lo[2] + hi[2]) * 0.5], [0.0, 1.0, 0.0]),
        };
        if solid.proto == "Shell" {
            let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
            let call = edit::part_call(program, solid)?;
            let syn = &program.names.syntax;
            let fields = edit::call_fields(syn, &call, proto);
            let node = fields.iter().find(|(f, _)| f == "thickness").and_then(|(_, n)| syn.node(n.loc()));
            let (writes, base) = site_or_param(&params, inst, &sid, "thickness", node)?.ok_or_else(|| format!("`{sid}`'s thickness is not written in its call"))?;
            return Ok(Plan {
                object: last.object.clone(),
                label: "Shell".into(),
                says: format!("`{sid}` is a shell already: its wall"),
                template: Template { file, kind: PKind::Length, writes },
                then: None,
                value: base,
                min: 0.2,
                max: most,
                step: 0.1,
                at,
                dir,
                picks: vec![last.id.clone()],
            });
        }
        let open = if dir[1] < -0.5 { "@bottom" } else { "@top" };
        let template = Template {
            file: file.clone(),
            kind: PKind::Length,
            writes: Writes::After { solid: sid.clone(), code: format!("m.shell({sid}, {AT_VALUE}, {{open: {open}}})") },
        };
        let then = Template { file, kind: PKind::Length, writes: Writes::Set { site: format!("{sid}.thickness") } };
        Ok(Plan {
            object: last.object.clone(),
            label: "Shell".into(),
            says: format!("hollows `{sid}`, open at {open}: `{sid}` becomes its shell"),
            template,
            then: Some(then),
            value: 0.0,
            min: 0.2,
            max: most,
            step: 0.1,
            at,
            dir,
            picks: vec![last.id.clone()],
        })
    }

    fn shell_exact(&mut self, faces: &[&Pick], last: &Pick, b: std::sync::Arc<fab_model::eval::ExactBody>) -> Result<Plan, String> {
        let object = last.object.clone();
        let params = self.params()?;
        let (inst, k) = self.build_on(faces)?;
        // a wall past half the part's thinnest extent leaves nothing inside (its inner faces would
        // cross), so the drag stops short of that; a box's is exact, any other part's an upper bound
        let thinnest = (0..3).map(|i| b.measure.max[i] - b.measure.min[i]).fold(f64::INFINITY, f64::min);
        let most = (thinnest / 2.0 - 0.1).min(MOST);
        if most < LEAST {
            return Err(format!("`{}` is {thinnest:.1} mm at its thinnest: too thin to shell", last.on));
        }
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to shell it", solid.id));
        }
        let sid = solid.id.clone();
        let (at, dir) = match last.at {
            Some((q, n)) => (q, unit(n).unwrap_or([0.0, 1.0, 0.0])),
            None => (std::array::from_fn(|i| (b.measure.min[i] + b.measure.max[i]) / 2.0), [0.0, 1.0, 0.0]),
        };
        let file = inst.script.file.clone();
        let plan = |template: Template, then: Option<Template>, says: String, value: f64| Plan {
            object: object.clone(),
            label: "Shell".into(),
            says,
            template,
            then,
            value,
            min: LEAST,
            max: most,
            step: 0.1,
            at,
            dir,
            picks: faces.iter().map(|p| p.id.clone()).collect(),
        };
        // a shell already: its wall
        if solid.proto == "BrepShell" {
            let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
            let call = edit::part_call(program, solid)?;
            let syn = &program.names.syntax;
            let fields = edit::call_fields(syn, &call, proto);
            let node = fields.iter().find(|(f, _)| f == "thickness").and_then(|(_, n)| syn.node(n.loc()));
            let (writes, base) = site_or_param(&params, inst, &sid, "thickness", node)?.ok_or_else(|| format!("`{sid}`'s thickness is not written in its call"))?;
            let template = Template { file, kind: PKind::Length, writes };
            return Ok(plan(template, None, format!("`{sid}` is a shell already: its wall"), base));
        }
        // (each by its copy's own name, where the body holds the part twice)
        let mut own = Own::new(program, b);
        let names: Vec<String> = faces
            .iter()
            .map(|p| match &p.named {
                Some(Named::Face(name)) => own.face(name, p.at.map(|(q, _)| q)).map(|(_, name)| name),
                _ => Err(format!("pick {} has no name a script can write", p.id)),
            })
            .collect::<Result<_, _>>()?;
        let open = if names.len() == 1 { names[0].clone() } else { format!("[{}]", names.join(" ")) };
        let count = names.len();
        let says = format!("hollows `{sid}`, open at {count} face{}: `{sid}` becomes its shell", if count == 1 { "" } else { "s" });
        let template = Template { file: file.clone(), kind: PKind::Length, writes: own.writes(Writes::After { solid: sid.clone(), code: format!("m.brep.shell({sid}, {AT_VALUE}, {{open: {open}}})") }) };
        let then = Template { file, kind: PKind::Length, writes: Writes::Set { site: format!("{sid}.thickness") } };
        Ok(plan(template, Some(then), says, 0.0))
    }

    /// The AI's shell: the picked faces (`picks`, default all) left open, walls `thickness` mm,
    /// committed as one undo step; without `thickness`, what it would write.
    pub(crate) fn shell_tool(&mut self, args: &makepad_model::json::Value) -> Reply {
        use crate::out::{arr, n, obj, s};
        let ids = crate::round::pick_ids(args);
        let plan = match self.shell_plan(&ids) {
            Ok(plan) => plan,
            Err(e) => return Reply::err(e),
        };
        let Some(t) = args.get("thickness").and_then(mm_arg) else {
            let writes = written(&plan.template, "<thickness>");
            return Reply::ok(obj(vec![("label", s(&plan.label)), ("says", s(&plan.says)), ("object", s(&plan.object)), ("min", n(plan.min)), ("max", n(plan.max)), ("writes", s(writes)), ("picks", arr(plan.picks.iter().map(s)))]));
        };
        if !(plan.min..=plan.max).contains(&t) {
            return Reply::err(format!("shell takes {:.1} to {:.1} mm here", plan.min, plan.max));
        }
        self.commit(TOOL, plan.template.changes(t))
    }
}
