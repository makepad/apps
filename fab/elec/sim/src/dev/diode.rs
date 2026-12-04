//! The junction diode (E3 2.1): series resistance, diffusion and recombination currents, high
//! injection, reverse breakdown, transit time, graded depletion capacitance, temperature.
//!
//! Parameters by their classic names: `is n rs cjo vj m fc tt bv ibv nbv isr nr ikf eg xti`.

use super::junction::{self, exp_lin, pnjlim, vcrit, Depletion};
use crate::circuit::{Diode, ModelCard};
use crate::stamp::{Bank, EvalCx, Stamps, Topology, Unk};

#[derive(Clone, Debug)]
pub struct DiodeModel {
    pub is: f64,
    pub n: f64,
    pub rs: f64,
    pub cjo: f64,
    pub vj: f64,
    pub m: f64,
    pub fc: f64,
    pub tt: f64,
    pub bv: f64,
    pub ibv: f64,
    pub nbv: f64,
    pub isr: f64,
    pub nr: f64,
    pub ikf: f64,
    pub eg: f64,
    pub xti: f64,
    /// Kelvin; `None` takes the circuit's nominal temperature.
    pub tnom: Option<f64>,
}

impl DiodeModel {
    pub fn from_card(m: &ModelCard) -> DiodeModel {
        let n = m.or("n", 1.0);
        DiodeModel {
            is: m.or("is", 1e-14),
            n,
            rs: m.or("rs", 0.0),
            cjo: m.get("cjo").or(m.get("cj0")).unwrap_or(0.0),
            vj: m.get("vj").or(m.get("pb")).unwrap_or(1.0),
            m: m.or("m", 0.5),
            fc: m.or("fc", 0.5),
            tt: m.or("tt", 0.0),
            bv: m.or("bv", f64::INFINITY),
            ibv: m.or("ibv", 1e-3),
            nbv: m.or("nbv", n),
            isr: m.or("isr", 0.0),
            nr: m.or("nr", 2.0),
            ikf: m.or("ikf", f64::INFINITY),
            eg: m.or("eg", 1.11),
            xti: m.or("xti", 3.0),
            tnom: m.get("tnom").map(|t| t + 273.15),
        }
    }
}

/// Terminal I(V) is Goff*V plus a forward ramp of slope Gon-Goff, quadratic
/// across 20 mV. Half of Rs remains between the anode and the charge node.
/// Invert Vjunction = Vterminal - Rs/2 * I to stamp exactly that terminal
/// law without double-counting Rs or losing the junction's charge unknown.
#[derive(Clone, Copy, Debug)]
struct ForwardLine {
    vf: f64,
    gon: f64,
    series: f64,
    low: f64,
    high: f64,
}

impl ForwardLine {
    const OFF: f64 = 1e-9;
    const WIDTH: f64 = 0.020;

    fn new(vf: f64, gon: f64) -> Option<Self> {
        if !vf.is_finite() || !gon.is_finite() || gon <= Self::OFF { return None; }
        let series = 0.5 / gon;
        let lo = vf - 0.5 * Self::WIDTH;
        let hi = vf + 0.5 * Self::WIDTH;
        let low = lo - series * Self::OFF * lo;
        let high = hi - series * (Self::OFF * hi + (gon - Self::OFF) * 0.5 * Self::WIDTH);
        Some(Self { vf, gon, series, low, high })
    }

    fn region(self, v: f64) -> u8 {
        if v <= self.low { 0 } else if v >= self.high { 2 } else { 1 }
    }

    // The voltage bypass window can span much of the 20 mV knee. Only the
    // affine regions retain the same line across it.
    fn same_line(self, v: f64, old: f64) -> bool {
        v == old || (self.region(v) != 1 && self.region(v) == self.region(old))
    }

    fn current(self, v: f64) -> (f64, f64, f64, f64) {
        let a = 1.0 - self.series * Self::OFF;
        let slope = self.gon - Self::OFF;
        let (terminal, ramp, fraction) = if v <= self.low {
            (v / a, 0.0, 0.0)
        } else if v >= self.high {
            let terminal = 2.0 * (v - self.series * slope * self.vf);
            (terminal, terminal - self.vf, 1.0)
        } else {
            let d = v - self.low;
            let z = 2.0 * d / (a + (a * a - 2.0 * self.series * slope * d / Self::WIDTH).sqrt());
            (self.vf - 0.5 * Self::WIDTH + z, 0.5 * z * z / Self::WIDTH, z / Self::WIDTH)
        };
        let injection = slope * ramp;
        let g = Self::OFF + slope * fraction;
        let scale = 1.0 / (1.0 - self.series * g);
        (Self::OFF * terminal + injection, g * scale, injection, slope * fraction * scale)
    }
}

/// Values derived for the circuit temperature and the instance's area.
#[derive(Clone, Debug, Default)]
struct Derived {
    vt: f64,
    is: f64,
    isr: f64,
    ikf: f64,
    ibv: f64,
    gs: f64,
    vcrit: f64,
    forward: Option<ForwardLine>,
    depl: Depletion,
}

/// The junction's last linearisation: voltage used, current, conductance, charge and
/// capacitance (depletion and transit time), the junction's `gmin` they include, and whether they
/// were evaluated at `vd` (a restored state sets `vd` alone).
#[derive(Clone, Copy, Debug, Default)]
struct Last {
    vd: f64,
    id: f64,
    gd: f64,
    q: f64,
    c: f64,
    gmin: f64,
    evaluated: bool,
    pwl: bool,
}

/// A fresh evaluation `settle` made and found off the solve's line, for the confirming load at the
/// same point (`bjt::StagedEval`'s twin): taken when that load's limited junction voltage, `gmin`
/// and piecewise mode are these bit for bit. Every change of the model, its derived values or its
/// forward line drops it.
#[derive(Clone, Copy)]
struct StagedDiode {
    vd: f64,
    gmin: f64,
    pwl: bool,
    out: Last,
}

#[derive(Clone)]
pub struct DiodeBank {
    pub inst: Vec<Diode>,
    model: Vec<DiodeModel>,
    der: Vec<Derived>,
    last: Vec<Last>,
    /// The junction's anode side: an internal node when the model has series resistance.
    ai: Vec<Unk>,
    slots: Vec<u32>,
    /// `Options::bypass`: Fast may keep a resting junction's last evaluation (`EvalCx::bypass`).
    pub bypass: bool,
    /// Evaluations the bypass skipped (`Bank::bypassed`).
    bypassed: u64,
    /// The circuit temperature and its nominal (`temperature`), kelvin.
    temp: f64,
    tnom: f64,
    coarse: bool,
    factor_v: Vec<f64>,
    /// Per instance, the evaluation `settle` refused (`StagedDiode`); neither iteration history nor
    /// state, as it changes no result.
    staged: Vec<Option<StagedDiode>>,
    /// Per instance, the line the last load stamped, kept once `settle` evaluates it afresh
    /// (`refreshed`) and moves `last` past it: what the factored matrix still holds, which Fast's
    /// direct step judges a later point against (`Bank::affine_guard`). Neither iteration history
    /// nor state.
    factor: Vec<Last>,
    refreshed: Vec<bool>,
    /// Moves with every set value or state (`Bank::state_gen`).
    state_gen: u64,
}

const SLOTS: usize = 8;

impl DiodeBank {
    pub fn new(inst: Vec<Diode>, model: Vec<DiodeModel>) -> Self {
        let n = inst.len();
        DiodeBank {
            inst, model, der: vec![Derived::default(); n], last: vec![Last::default(); n], ai: Vec::new(), slots: Vec::new(),
            bypass: false, bypassed: 0, temp: 300.15, tnom: 300.15, coarse: false, factor_v: vec![0.0; n],
            staged: vec![None; n], factor: vec![Last::default(); n], refreshed: vec![false; n], state_gen: 0,
        }
    }

    /// The line instance `i`'s last load stamped (`factor`).
    fn factor_line(&self, i: usize) -> &Last {
        if self.refreshed[i] { &self.factor[i] } else { &self.last[i] }
    }

    /// Instance `i`'s values at the bank's temperature. Its last evaluation was of the old values,
    /// so Fast does not bypass it.
    fn derive(&mut self, i: usize) {
        let (d, m) = (&self.inst[i], &self.model[i]);
        let tn = m.tnom.unwrap_or(self.tnom);
        let vt = junction::vt(self.temp);
        let is = junction::is_at(m.is, self.temp, tn, m.eg, m.xti, m.n) * d.area;
        let isr = junction::is_at(m.isr, self.temp, tn, m.eg, m.xti, m.nr) * d.area;
        let vj = junction::pb_at(m.vj, self.temp, tn);
        let cj0 = junction::cj_at(m.cjo, m.m, self.temp, tn, m.vj, vj) * d.area;
        let gs = if m.rs > 0.0 { d.area / m.rs } else { 0.0 };
        self.der[i] = Derived {
            forward: None,
            vt,
            is,
            isr,
            ikf: m.ikf * d.area,
            ibv: m.ibv * d.area,
            gs,
            vcrit: vcrit(m.n * vt, is),
            depl: Depletion::new(cj0, vj, m.m, m.fc),
        };
        // the last evaluation was of the old temperature's junction: no bypass on it
        self.last[i].evaluated = false;
        self.refreshed[i] = false;
        self.staged[i] = None;
    }

    /// The model's DC current and conductance at junction voltage `vd`, and the diffusion part
    /// (for the transit-time charge).
    fn current(m: &DiodeModel, d: &Derived, vd: f64, gmin: f64) -> (f64, f64, f64, f64) {
        let nvt = m.n * d.vt;
        let (e, de) = exp_lin(vd / nvt);
        let mut idf = d.is * (e - 1.0);
        let mut gdf = d.is * de / nvt;
        if d.ikf.is_finite() && idf > 0.0 {
            // high injection: idf sqrt(ikf / (ikf + idf))
            let s = (d.ikf / (d.ikf + idf)).sqrt();
            let ds = -0.5 * s / (d.ikf + idf);
            gdf = gdf * s + idf * ds * gdf;
            idf *= s;
        }
        let (mut id, mut gd) = (idf, gdf);
        if d.isr > 0.0 {
            let nrvt = m.nr * d.vt;
            let (e, de) = exp_lin(vd / nrvt);
            id += d.isr * (e - 1.0);
            gd += d.isr * de / nrvt;
        }
        if m.bv.is_finite() {
            let nbvt = m.nbv * d.vt;
            let (e, de) = exp_lin(-(m.bv + vd) / nbvt);
            id -= d.ibv * e;
            gd += d.ibv * de / nbvt;
        }
        (id + gmin * vd, gd + gmin, idf, gdf)
    }
    /// The junction voltage limited from `vold` (SPICE's `pnjlim`, and below the breakdown knee
    /// the same limiting mirrored on `-(v + bv)`), and whether the limiter acted.
    fn limited(m: &DiodeModel, dv: &Derived, vx: f64, vold: f64) -> (f64, bool) {
        let nvt = m.n * dv.vt;
        let (mut v, mut lim) = pnjlim(vx, vold, nvt, dv.vcrit);
        if m.bv.is_finite() && v < (-m.bv + 10.0 * m.nbv * dv.vt).min(0.0) {
            // the breakdown knee mirrored: the same limiting on -(v + bv)
            let nbvt = m.nbv * dv.vt;
            let (r, l2) = pnjlim(-(v + m.bv), -(vold + m.bv), nbvt, vcrit(nbvt, dv.ibv));
            v = -(r + m.bv);
            lim |= l2;
        }
        (v, lim)
    }
    /// Current, conductance, charge and capacitance at `vd` (the evaluation a load keeps).
    fn evaluate(m: &DiodeModel, dv: &Derived, vd: f64, gmin: f64, pwl: bool) -> Last {
        let (id, gd, idf, gdf) = if pwl {
            let (i, g, injection, diff) = dv.forward.unwrap().current(vd);
            let (mut id, mut gd) = (i + gmin * vd, g + gmin);
            if m.bv.is_finite() {
                let nv = m.nbv * dv.vt;
                let (e, de) = exp_lin(-(m.bv + vd) / nv);
                id -= dv.ibv * e;
                gd += dv.ibv * de / nv;
            }
            (id, gd, injection, diff)
        } else {
            Self::current(m, dv, vd, gmin)
        };
        let (qj, cj) = dv.depl.at(vd);
        Last { vd, id, gd, q: qj + m.tt * idf, c: cj + m.tt * gdf, gmin, evaluated: true, pwl }
    }
    fn eval_iter(&mut self, x: &[f64], cx: &EvalCx, st: &mut Stamps, insts: impl Iterator<Item = usize>) {
        for i in insts {
            let (d, m, dv) = (&self.inst[i], &self.model[i], &self.der[i]);
            let ai = self.ai[i];
            let vx = x[ai as usize] - x[d.k as usize];
            let last = self.last[i];
            let pwl = self.coarse && cx.reltol >= 1e-2 && dv.forward.is_some();
            let s = &self.slots[i * SLOTS..(i + 1) * SLOTS];
            let gs = if pwl { 2.0 * dv.gs } else { dv.gs };
            // Fast's bypass: the junction moved by less than a tenth of the tolerance since its last
            // evaluation, made at the junction's `gmin` now (a failed step's retry raises it), so
            // that evaluation's stamps stand, its current and charge carried along their slopes (the
            // same stamps, so the matrix does not change)
            if self.bypass && cx.bypass && !cx.init_junctions && last.evaluated && last.pwl == pwl && last.gmin == cx.gmin && cx.near(vx, last.vd, cx.vntol)
                && (!pwl || dv.forward.is_some_and(|line| line.same_line(vx, last.vd))) {
                st.g4(&s[0..4], last.gd);
                st.i2(ai, d.k, last.id + last.gd * (vx - last.vd));
                if last.c != 0.0 || last.q != 0.0 {
                    st.c4(&s[0..4], last.c);
                    st.q2(ai, d.k, last.q + last.c * (vx - last.vd));
                }
                if gs > 0.0 {
                    st.g4(&s[4..8], gs);
                    st.i2(d.a, ai, gs * (x[d.a as usize] - x[ai as usize]));
                }
                self.factor_v[i] = last.vd;
                self.refreshed[i] = false;
                self.bypassed += 1;
                continue;
            }
            let vd = if cx.init_junctions {
                st.not_converged(i);
                if d.off {
                    0.0
                } else {
                    dv.vcrit
                }
            } else if cx.limit && (!pwl || vx < -m.bv + 10.0 * m.nbv * dv.vt) {
                let (v, lim) = Self::limited(m, dv, vx, last.vd);
                if lim {
                    st.not_converged(i);
                }
                v
            } else {
                vx
            };
            // checked after the limiter: a limited junction misses and is evaluated where the
            // limiter put it
            let now = match self.staged[i].take() {
                Some(st) if st.vd.to_bits() == vd.to_bits() && st.gmin.to_bits() == cx.gmin.to_bits() && st.pwl == pwl => st.out,
                _ => Self::evaluate(m, dv, vd, cx.gmin, pwl),
            };
            let Last { id, gd, q, c, .. } = now;
            let pred = last.id + last.gd * (vx - last.vd);
            if (pred - id).abs() > cx.reltol * pred.abs().max(id.abs()) + cx.abstol {
                st.not_converged(i);
            }
            st.g4(&s[0..4], gd);
            st.i2(ai, d.k, id + gd * (vx - vd));
            self.last[i] = now;
            self.factor_v[i] = vd;
            self.refreshed[i] = false;
            if c != 0.0 || q != 0.0 {
                st.c4(&s[0..4], c);
                st.q2(ai, d.k, q + c * (vx - vd));
            }
            if gs > 0.0 {
                st.g4(&s[4..8], gs);
                st.i2(d.a, ai, gs * (x[d.a as usize] - x[ai as usize]));
            }
        }
    }
}

impl Bank for DiodeBank {
    fn terminals(&self) -> usize {
        2
    }
    fn terminal_currents(&self, inst: usize, x: &[f64], xdot: &[f64], cx: &EvalCx, out: &mut [f64]) {
        let (d, m, dv) = (&self.inst[inst], &self.model[inst], &self.der[inst]);
        let pwl = self.coarse && cx.reltol >= 1e-2 && dv.forward.is_some();
        let i = if m.rs > 0.0 {
            (if pwl { 2.0 * dv.gs } else { dv.gs }) * (x[d.a as usize] - x[self.ai[inst] as usize])
        } else {
            let vd = x[d.a as usize] - x[d.k as usize];
            let now = Self::evaluate(m, dv, vd, cx.gmin, pwl);
            now.id + now.c * (xdot[d.a as usize] - xdot[d.k as usize])
        };
        out[..2].copy_from_slice(&[i, -i]);
    }
    fn kind(&self) -> &'static str {
        "D"
    }
    fn len(&self) -> usize {
        self.inst.len()
    }
    fn inst_name(&self, i: usize) -> &str {
        &self.inst[i].name
    }
    fn inst_unks(&self, i: usize, out: &mut Vec<Unk>) {
        let d = &self.inst[i];
        out.extend_from_slice(&[d.a, d.k, self.ai[i]]);
    }
    fn inst_slots(&self, i: usize, out: &mut Vec<u32>) {
        out.extend_from_slice(&self.slots[i * SLOTS..(i + 1) * SLOTS]);
    }
    fn nonlinear(&self) -> bool {
        true
    }
    fn setup(&mut self, topo: &mut Topology) -> Result<(), String> {
        for (d, m) in self.inst.iter().zip(&self.model) {
            let ai = if m.rs > 0.0 { topo.internal(&d.name, "a") } else { d.a };
            self.ai.push(ai);
            let s4 = topo.slot4(ai, d.k);
            let r4 = if m.rs > 0.0 { topo.slot4(d.a, ai) } else { [0; 4] };
            self.slots.extend_from_slice(&s4);
            self.slots.extend_from_slice(&r4);
        }
        Ok(())
    }
    fn slots(&mut self) -> &mut [u32] {
        &mut self.slots
    }
    fn set_res(&mut self, res: f64) {
        self.coarse = res > 0.0;
    }
    fn temperature(&mut self, temp: f64, tnom: f64) {
        (self.temp, self.tnom) = (temp, tnom);
        for i in 0..self.inst.len() {
            self.derive(i);
        }
    }
    /// A live edit of the instance's area or a model value; the series resistance may change but
    /// not appear or vanish (that would add or remove the internal node).
    fn set_param(&mut self, inst: usize, key: &str, v: f64) -> bool {
        if inst >= self.inst.len() || !v.is_finite() {
            return false;
        }
        let m = &mut self.model[inst];
        match key {
            "area" if v > 0.0 => self.inst[inst].area = v,
            "is" if v > 0.0 => m.is = v,
            "n" if v > 0.0 => m.n = v,
            "rs" if v > 0.0 && m.rs > 0.0 => m.rs = v,
            "cjo" | "cj0" if v >= 0.0 => m.cjo = v,
            "vj" | "pb" if v > 0.0 => m.vj = v,
            "m" if v > 0.0 && v < 1.0 => m.m = v,
            "fc" if (0.0..1.0).contains(&v) => m.fc = v,
            "tt" if v >= 0.0 => m.tt = v,
            "bv" if v > 0.0 => m.bv = v,
            "ibv" if v > 0.0 => m.ibv = v,
            "nbv" if v > 0.0 => m.nbv = v,
            "isr" if v >= 0.0 => m.isr = v,
            "nr" if v > 0.0 => m.nr = v,
            "ikf" if v > 0.0 => m.ikf = v,
            "eg" => m.eg = v,
            "xti" => m.xti = v,
            _ => return false,
        }
        self.derive(inst);
        self.state_gen = self.state_gen.wrapping_add(1);
        true
    }
    fn param(&self, inst: usize, key: &str) -> Option<f64> {
        let m = self.model.get(inst)?;
        Some(match key {
            "area" => self.inst[inst].area,
            "is" => m.is,
            "n" => m.n,
            "rs" => m.rs,
            "cjo" | "cj0" => m.cjo,
            "vj" | "pb" => m.vj,
            "m" => m.m,
            "fc" => m.fc,
            "tt" => m.tt,
            "bv" => m.bv,
            "ibv" => m.ibv,
            "nbv" => m.nbv,
            "isr" => m.isr,
            "nr" => m.nr,
            "ikf" => m.ikf,
            "eg" => m.eg,
            "xti" => m.xti,
            _ => return None,
        })
    }
    fn eval(&mut self, x: &[f64], cx: &EvalCx, st: &mut Stamps) {
        self.eval_iter(x, cx, st, 0..self.inst.len());
    }
    fn residual(&mut self, x: &[f64], cx: &EvalCx, _: f64, st: &mut Stamps, insts: &[u32]) -> Option<bool> {
        let mut unchanged = true;
        for &i in insts {
            let i = i as usize;
            let (d, m, dv, old) = (&self.inst[i], &self.model[i], &self.der[i], self.last[i]);
            let pwl = self.coarse && cx.reltol >= 1e-2 && dv.forward.is_some();
            let ai = self.ai[i];
            let v = x[ai as usize] - x[d.k as usize];
            let region = |v: f64| if v < -m.bv { 0 } else if pwl {
                1 + dv.forward.unwrap().region(v)
            } else if v > 0.0 { 3 } else { 1 };
            if !old.evaluated || old.pwl != pwl || old.gmin != cx.gmin || region(v) != region(self.factor_v[i])
                || (!pwl && cx.limit && Self::limited(m, dv, v, old.vd).1) || v < -m.bv { return None; }
            let now = Self::evaluate(m, dv, v, cx.gmin, pwl);
            unchanged &= v == self.factor_v[i] && v == old.vd;
            st.i2(ai, d.k, now.id);
            st.q2(ai, d.k, now.q);
            let gs = if pwl { 2.0 * dv.gs } else { dv.gs };
            st.i2(d.a, ai, gs * (x[d.a as usize] - x[ai as usize]));
        }
        Some(unchanged)
    }
    fn eval_some(&mut self, x: &[f64], cx: &EvalCx, st: &mut Stamps, insts: &[u32]) {
        self.eval_iter(x, cx, st, insts.iter().map(|&i| i as usize));
    }
    fn iter_state(&self, out: &mut Vec<f64>) {
        for last in &self.last {
            out.extend_from_slice(&[last.vd, last.id, last.gd, last.q, last.c, last.gmin, last.evaluated as u8 as f64, last.pwl as u8 as f64]);
        }
    }
    /// Fit the on-line at the first conducting load point. A resistor edit can
    /// move the same LED from 5 mA to 1 mA: its physical forward drop moves
    /// by n*Vt*ln(5). Measure that drop again once at the new operating load.
    /// Only a point above the entire quadratic knee determines the on-line.
    /// Require the junction current to agree with the series-branch current
    /// before fitting, so a capacitive edge cannot set the forward drop.
    fn accept(&mut self, x: &[f64], cx: &EvalCx) {
        // a forward line fitted here changes what a piecewise evaluation gives
        self.staged.fill(None);
        if !self.coarse || cx.reltol < 1e-2 || !cx.tran { return; }
        for (i, (d, dv)) in self.inst.iter().zip(&mut self.der).enumerate() {
            if dv.forward.is_some() || dv.gs <= ForwardLine::OFF || !self.last[i].evaluated || self.last[i].pwl { continue; }
            let va = x[d.a as usize];
            let vk = x[d.k as usize];
            let vi = x[self.ai[i] as usize];
            let current = dv.gs * (va - vi);
            let slope = dv.gs - ForwardLine::OFF;
            let injection = current - ForwardLine::OFF * (va - vk);
            if injection < 0.5 * ForwardLine::WIDTH * slope { continue; }
            let (physical, ..) = Self::current(&self.model[i], dv, vi - vk, 0.0);
            if cx.agrees(physical, current, cx.abstol) {
                let vf = va - vk - injection / slope;
                dv.forward = ForwardLine::new(vf, dv.gs);
                self.last[i].evaluated = false;
                self.refreshed[i] = false;
            }
        }
    }
    fn state(&self, inst: usize) -> Vec<f64> {
        vec![self.last[inst].vd]
    }
    fn set_state(&mut self, inst: usize, s: &[f64]) {
        if let Some(&v) = s.first() {
            self.last[inst].vd = v;
            self.last[inst].evaluated = false;
            self.refreshed[inst] = false;
            self.staged[inst] = None;
            self.state_gen = self.state_gen.wrapping_add(1);
        }
    }
    fn value_edited(&mut self) {
        for (last, dv) in self.last.iter_mut().zip(&mut self.der) {
            last.evaluated = false;
            dv.forward = None;
        }
        self.refreshed.fill(false);
        self.staged.fill(None);
    }
    fn state_gen(&self) -> u64 {
        self.state_gen
    }
    fn bypassed(&self) -> u64 {
        self.bypassed
    }
    fn affine_snapshot_ok(&self, insts: &[u32], cx: &EvalCx) -> bool {
        insts.iter().all(|&i| {
            let i = i as usize;
            let line = self.factor_line(i);
            let pwl = self.coarse && cx.reltol >= 1e-2 && self.der[i].forward.is_some();
            line.evaluated && line.pwl == pwl && line.gmin.to_bits() == cx.gmin.to_bits()
        })
    }
    /// `settle`'s test against the factored line, changing nothing: the junction inside the
    /// bypass band of it, or evaluated afresh where no limiter would move it and agreeing with it
    /// in current and charge within a tenth of Newton's device test (`EvalCx::agrees_closely`).
    fn affine_guard(&self, x: &[f64], insts: &[u32], cx: &EvalCx) -> bool {
        insts.iter().all(|&i| {
            let i = i as usize;
            let (d, m, dv) = (&self.inst[i], &self.model[i], &self.der[i]);
            let line = self.factor_line(i);
            let pwl = self.coarse && cx.reltol >= 1e-2 && dv.forward.is_some();
            if !line.evaluated || line.pwl != pwl || line.gmin.to_bits() != cx.gmin.to_bits() {
                return false;
            }
            let vx = x[self.ai[i] as usize] - x[d.k as usize];
            if cx.near(vx, line.vd, cx.vntol) && (!pwl || dv.forward.is_some_and(|f| f.same_line(vx, line.vd))) {
                return true;
            }
            if cx.limit && (!pwl || vx < -m.bv + 10.0 * m.nbv * dv.vt) && Self::limited(m, dv, vx, line.vd).1 {
                return false;
            }
            let now = Self::evaluate(m, dv, vx, cx.gmin, pwl);
            let step = vx - line.vd;
            cx.agrees_closely(now.id, line.id + line.gd * step, cx.abstol) && cx.agrees_closely(now.q, line.q + line.c * step, cx.chgtol)
        })
    }
    fn settle(&mut self, x: &[f64], cx: &EvalCx) -> bool {
        if !self.bypass || cx.init_junctions {
            return false;
        }
        for i in 0..self.inst.len() {
            let (d, m, dv) = (&self.inst[i], &self.model[i], &self.der[i]);
            let vx = x[self.ai[i] as usize] - x[d.k as usize];
            let last = self.last[i];
            let pwl = self.coarse && cx.reltol >= 1e-2 && dv.forward.is_some();
            if !last.evaluated || last.pwl != pwl {
                return false;
            }
            // grade 1: the next load would bypass it
            if last.gmin == cx.gmin && cx.near(vx, last.vd, cx.vntol)
                && (!pwl || dv.forward.is_some_and(|line| line.same_line(vx, last.vd))) {
                continue;
            }
            // grade 2: evaluated afresh where the limiter would leave it, on the solve's line
            if !cx.settle || (cx.limit && (!pwl || vx < -m.bv + 10.0 * m.nbv * dv.vt) && Self::limited(m, dv, vx, last.vd).1) {
                return false;
            }
            let now = Self::evaluate(m, dv, vx, cx.gmin, pwl);
            let step = vx - last.vd;
            if !cx.agrees(now.id, last.id + last.gd * step, cx.abstol) || !cx.agrees(now.q, last.q + last.c * step, cx.chgtol) {
                // the confirming load evaluates it again at this point, unless the limiter moves it
                self.staged[i] = Some(StagedDiode { vd: vx, gmin: cx.gmin, pwl, out: now });
                return false;
            }
            if !self.refreshed[i] {
                self.factor[i] = last;
                self.refreshed[i] = true;
            }
            self.last[i] = now;
        }
        true
    }
}
