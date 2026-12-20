//! Word arithmetic stays in u64, including while editing decimal digits.
//! The floating-point fields share the raw pattern, never a numeric cast.
use makepad_widgets::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum WordSize {
    #[default]
    Qword, Dword, Word, Byte,
}

impl WordSize {
    const ALL: [Self; 4] = [Self::Qword,Self::Dword,Self::Word,Self::Byte];

    fn bits(self) -> u32 {
        match self { Self::Qword => 64, Self::Dword => 32, Self::Word => 16, Self::Byte => 8 }
    }

    fn mask(self) -> u64 { u64::MAX >> (64 - self.bits()) }
}

#[derive(Clone, Copy, Debug, Default)]
struct Word {
    value: u64,
    width: WordSize,
    signed: bool,
}

#[derive(Clone, Copy, Debug)]
enum Logic { And, Or, Xor }

impl Word {
    fn signed(self) -> i64 {
        let shift = 64 - self.width.bits();
        ((self.value << shift) as i64) >> shift
    }

    fn set(&mut self, value: u64) {
        self.value = value & self.width.mask();
    }

    fn read(self, radix: u32) -> String {
        match radix {
            16 => format!("{:X}", self.value),
            8 => format!("{:o}", self.value),
            2 => format!("{:b}", self.value),
            _ if self.signed => self.signed().to_string(),
            _ => self.value.to_string(),
        }
    }

    fn parse(self, text: &str, radix: u32) -> Option<u64> {
        let s = text.trim();
        let mask = self.width.mask();
        if radix == 10 && self.signed {
            let n = s.parse::<i64>().ok()?;
            let max = (mask >> 1) as i64;
            return (-max-1..=max).contains(&n).then_some((n as u64) & mask);
        }
        u64::from_str_radix(s,radix).ok().filter(|n| *n <= mask)
    }

    fn shift(&mut self, right: bool, rotate: bool) {
        let high = self.width.bits() - 1;
        let x = self.value;
        self.set(match (right,rotate) {
            (false,false) => x << 1,
            (true,false) if self.signed => (self.signed() >> 1) as u64,
            (true,false) => x >> 1,
            (false,true) => (x << 1) | (x >> high),
            (true,true) => (x >> 1) | (x << high),
        });
    }

    fn combine(&mut self, op: Logic, rhs: u64) {
        let x = self.value;
        self.set(match op { Logic::And => x & rhs, Logic::Or => x | rhs, Logic::Xor => x ^ rhs });
    }

    fn float(self, single: bool) -> String {
        if single { f32::from_bits(self.value as u32).to_string() }
        else { f64::from_bits(self.value).to_string() }
    }

    fn float_bits(s: &str, single: bool) -> Option<u64> {
        Some(if single { s.parse::<f32>().ok()?.to_bits() as u64 }
            else { s.parse::<f64>().ok()?.to_bits() })
    }
}

// Unit, multiplicative scale and origin in the category's base unit.
type Unit = (&'static str, f64, f64);
const UNITS: &[&[Unit]] = &[
    &[("m",1.,0.),("ft",0.3048,0.),("in",0.0254,0.),("cm",0.01,0.),("km",1000.,0.),("mi",1609.344,0.)],
    &[("kg",1.,0.),("lb",0.45359237,0.),("g",0.001,0.),("oz",0.028349523125,0.)],
    &[("°C",1.,0.),("°F",5./9.,-160./9.),("K",1.,-273.15)],
    &[("degrees",std::f64::consts::PI/180.,0.),("radians",1.,0.),("turns",std::f64::consts::TAU,0.)],
    &[("bytes",1.,0.),("bits",0.125,0.),("kB",1000.,0.),("KiB",1024.,0.),("MiB",1048576.,0.),("GiB",1073741824.,0.)],
    &[("km/h",1./3.6,0.),("mph",0.44704,0.),("m/s",1.,0.),("knots",1852./3600.,0.)],
    &[("J",1.,0.),("kWh",3.6e6,0.),("kcal",4184.,0.),("eV",1.602176634e-19,0.)],
];

const CONSTANTS: &[(&str, &str, &str)] = &[
    ("c · Light speed", "299792458", "m/s"),
    ("h · Planck", "6.62607015e-34", "J·s"),
    ("G · Gravitation", "6.67430e-11", "m³/(kg·s²)"),
    ("kB · Boltzmann", "1.380649e-23", "J/K"),
    ("NA · Avogadro", "6.02214076e23", "1/mol"),
    ("e · Charge", "1.602176634e-19", "C"),
    ("φ · Golden ratio", "1.618033988749895", ""),
];

fn convert(value: f64, from: Unit, to: Unit) -> f64 {
    (value * from.1 + from.2 - to.2) / to.1
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let Tag = CalcLabLabel{width: 64 align: Align{x: 0.5 y: 0.5}}
    let Readout = View{width: Fill height: 38 flow: Right spacing: 8 align: Align{y: 0.5}}
    let Radix = CalcLabButton{width: 64}
    let Section = GlassPanel{
        width: Fill height: Fit flow: Down spacing: 6 padding: 10
        draw_bg +: {corner_radius: 18.0 fallback_color: theme.color_bg_container}
    }
    mod.widgets.CalcUnits = set_type_default() do #(CalcUnits::register_widget(vm)){
        width: Fill height: Fit flow: Down spacing: 8
        Section{
            CalcLabRow{
                unit_type := DropDown{width: 132 labels: ["Length" "Mass" "Temperature" "Angle" "Data" "Speed" "Energy"]}
                unit_swap := CalcLabButton{text: "Swap"}
                unit_copy := CalcLabButton{text: "Copy result"}
            }
            Readout{
                unit_source := CalcLabInput{text: "1"}
                unit_from := DropDown{width: 106 labels: ["m"]}
            }
            Readout{
                unit_result := CalcLabInput{is_read_only: true}
                unit_to := DropDown{width: 106 labels: ["ft"]}
            }
        }
        Section{
            CalcLabRow{
                constant_pick := DropDown{width: 166 labels: ["c · Light speed"]}
                constant_copy := CalcLabButton{text: "Copy"}
            }
            CalcLabRow{constant_value := CalcLabLabel{}}
        }
    }

    mod.widgets.CalcProgrammer = set_type_default() do #(CalcProgrammer::register_widget(vm)){
        width: Fill height: Fill flow: Down
        bit_on: theme.color_makepad bit_off: theme.color_inset bit_text: theme.color_text
        bit_bright: theme.color_w bit_muted: mix(theme.color_text,theme.color_bg_app,0.6)
        draw_bit_text +: {text_style: theme.font_bold{font_size: 10.5}}
        ScrollYView{
            width: Fill height: Fill flow: Down spacing: 8
            CalcLabRow{
                word_width := DropDown{width: 132 height: 34 labels: ["QWORD · 64" "DWORD · 32" "WORD · 16" "BYTE · 8"]}
                word_sign := CalcLabButton{text: "Unsigned"}
                word_clear := CalcLabButton{text: "Clear"}
                word_units := CalcLabButton{text: "Units & constants"}
            }
            Section{
                Readout{hex_key := Radix{text: "HEX"} hex := CalcLabInput{}}
                Readout{dec_key := Radix{text: "DEC"} dec := CalcLabInput{}}
                Readout{oct_key := Radix{text: "OCT"} oct := CalcLabInput{}}
                Readout{bin_key := Radix{text: "BIN"} bin := CalcLabInput{}}
                CalcLabRow{
                    op_and := CalcLabButton{text: "AND"}
                    op_or := CalcLabButton{text: "OR"}
                    op_xor := CalcLabButton{text: "XOR"}
                    op_eq := CalcLabButton{text: "="}
                    op_not := CalcLabButton{text: "NOT"}
                    op_shl := CalcLabButton{text: "SHL"}
                    op_shr := CalcLabButton{text: "SHR"}
                    op_rol := CalcLabButton{text: "ROL"}
                    op_ror := CalcLabButton{text: "ROR"}
                    op_neg := CalcLabButton{text: "2’s comp"}
                    op_swap := CalcLabButton{text: "Byte swap"}
                }
                word_hint := CalcLabLabel{width: Fill}
            }
            bit_grid := TurtleStep{width: Fill height: 144 clip_x: true clip_y: true}
            Section{
                CalcLabRow{CalcLabLabel{text: "IEEE 754"} ascii := CalcLabLabel{}}
                Readout{Tag{text: "f32"} single := CalcLabInput{}}
                Readout{Tag{text: "f64"} double := CalcLabInput{}}
            }
            prog_units := mod.widgets.CalcUnits{visible: false}
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcUnits {
    #[deref] view: View,
    #[rust] ready: bool,
    #[rust] group: usize,
}

impl CalcUnits {
    pub fn set_source(&mut self, cx: &mut Cx, text: &str) {
        self.text_input(cx, ids!(unit_source)).set_text(cx,text);
        self.update(cx);
    }

    fn select_group(&mut self, cx: &mut Cx, group: usize) {
        self.group = group;
        for (i,key) in [ids!(unit_from),ids!(unit_to)].into_iter().enumerate() {
            let picker = self.drop_down(cx,key);
            picker.set_labels(cx,UNITS[group].iter().map(|u| u.0.to_string()).collect());
            picker.set_selected_item(cx,i);
        }
    }

    fn update(&self, cx: &mut Cx) {
        let units = UNITS[self.group];
        let from = self.drop_down(cx,ids!(unit_from)).selected_item();
        let to = self.drop_down(cx,ids!(unit_to)).selected_item();
        let n = self.text_input(cx,ids!(unit_source)).text().parse::<f64>().ok()
            .map(|x| convert(x, units[from], units[to])).filter(|x| x.is_finite());
        let result = n.map(|v| crate::engine::format_number(v).replace(',', "")).unwrap_or_else(|| "—".into());
        self.text_input(cx,ids!(unit_result)).set_text(cx,&result);
        let (_,v,unit) = CONSTANTS[self.drop_down(cx,ids!(constant_pick)).selected_item()];
        self.label(cx,ids!(constant_value)).set_text(cx,&format!("{v}  {unit}"));
    }
}

impl Widget for CalcUnits {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx,event,scope);
        let Event::Actions(actions) = event else { return };
        let from = self.drop_down(cx,ids!(unit_from));
        let to = self.drop_down(cx,ids!(unit_to));
        if let Some(i) = self.drop_down(cx,ids!(unit_type)).selected(actions) {
            self.select_group(cx,i);
        } else if self.button(cx,ids!(unit_swap)).clicked(actions) {
            let i = from.selected_item();
            from.set_selected_item(cx,to.selected_item());
            to.set_selected_item(cx,i);
        } else if self.button(cx,ids!(constant_copy)).clicked(actions) {
            cx.copy_to_clipboard(CONSTANTS[self.drop_down(cx,ids!(constant_pick)).selected_item()].1);
            return;
        } else if self.button(cx,ids!(unit_copy)).clicked(actions) {
            cx.copy_to_clipboard(&self.text_input(cx,ids!(unit_result)).text());
            return;
        } else if from.selected(actions).is_none() && to.selected(actions).is_none()
            && self.drop_down(cx,ids!(constant_pick)).selected(actions).is_none()
            && self.text_input(cx,ids!(unit_source)).changed(actions).is_none() {
            return;
        }
        self.update(cx);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.ready {
            self.ready = true;
            self.select_group(cx,0);
            self.drop_down(cx,ids!(constant_pick)).set_labels(cx,CONSTANTS.iter().map(|v| v.0.to_string()).collect());
            self.update(cx);
        }
        self.view.draw_walk(cx,scope,walk)
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcProgrammer {
    #[deref] view: View,
    #[live] draw_bit: DrawColor,
    #[live] draw_bit_text: DrawText,
    #[live] bit_on: Vec4f,
    #[live] bit_off: Vec4f,
    #[live] bit_text: Vec4f,
    #[live] bit_bright: Vec4f,
    #[live] bit_muted: Vec4f,
    #[rust] word: Word,
    #[rust] ready: bool,
    #[rust] pending: Option<(u64,Logic)>,
    #[rust] radix: usize,
}

impl CalcProgrammer {
    fn fields() -> [(&'static [LiveId], &'static [LiveId], u32); 4] {
        [(ids!(hex),ids!(hex_key),16),(ids!(dec),ids!(dec_key),10),
         (ids!(oct),ids!(oct_key),8),(ids!(bin),ids!(bin_key),2)]
    }

    fn refresh(&mut self, cx: &mut Cx, editing: Option<usize>) {
        for (i,(field,_,radix)) in Self::fields().into_iter().enumerate() {
            if editing != Some(i) { self.text_input(cx,field).set_text(cx,&self.word.read(radix)); }
        }
        for (i,id) in [ids!(single),ids!(double)].into_iter().enumerate() {
            if editing != Some(i+4) { self.text_input(cx,id).set_text(cx,&self.word.float(i==0)); }
        }
        let ch = self.word.value as u8;
        let glyph = if ch.is_ascii_graphic() { ch as char } else { '·' };
        self.label(cx,ids!(ascii)).set_text(cx,&format!("  /  ASCII  {glyph}  ({ch})"));
        self.button(cx,ids!(word_sign)).set_text(cx,if self.word.signed { "Signed" } else { "Unsigned" });
        let hint = if let Some((n,op)) = self.pending {
            let lhs = Word { value: n, ..self.word }.read(Self::fields()[self.radix].2);
            format!("{lhs}  {op:?}   ·   Enter a second value and press =")
        } else {
            "Click a bit to flip it. Most significant bit first.".into()
        };
        self.label(cx,ids!(word_hint)).set_text(cx,&hint);
        self.view.redraw(cx);
    }

    fn actions(&mut self, cx: &mut Cx, actions: &Actions) {
        for (i,(id,key,radix)) in Self::fields().into_iter().enumerate() {
            let field = self.text_input(cx,id);
            if self.button(cx,key).clicked(actions) {
                self.radix = i;
                field.set_key_focus(cx);
                return;
            }
            if let Some(text) = field.changed(actions) {
                self.radix = i;
                if let Some(value) = self.word.parse(&text,radix) {
                    self.word.set(value);
                    self.refresh(cx,Some(i));
                } else {
                    self.label(cx,ids!(word_hint)).set_text(cx,"Enter a value that fits the selected base and width.");
                }
                return;
            }
        }
        for (i,id) in [ids!(single),ids!(double)].into_iter().enumerate() {
            if let Some(text) = self.text_input(cx,id).changed(actions) {
                if let Some(bits) = Word::float_bits(&text,i==0) {
                    self.pending = None;
                    self.word.width = WordSize::ALL[1-i];
                    self.drop_down(cx,ids!(word_width)).set_selected_item(cx,1-i);
                    self.word.set(bits);
                    self.refresh(cx,Some(i+4));
                } else {
                    self.label(cx,ids!(word_hint)).set_text(cx,"Enter a floating-point number.");
                }
                return;
            }
        }
        let clicked = |id: &[LiveId]| self.view.button(cx,id).clicked(actions);
        let x = self.word.value;
        if let Some(i) = self.drop_down(cx,ids!(word_width)).selected(actions) {
            self.pending = None;
            self.word.width = WordSize::ALL[i];
            self.word.set(x);
        } else if clicked(ids!(word_sign)) {
            self.word.signed = !self.word.signed;
        } else if clicked(ids!(word_units)) {
            let drawer = self.widget(cx,ids!(prog_units));
            drawer.set_visible(cx,!drawer.visible());
        } else if clicked(ids!(word_clear)) {
            self.word.set(0);
            self.pending = None;
        } else if clicked(ids!(op_not)) {
            self.word.set(!x);
        } else if clicked(ids!(op_swap)) {
            self.word.set(x.swap_bytes() >> (64-self.word.width.bits()));
        } else if clicked(ids!(op_neg)) {
            self.word.set(x.wrapping_neg());
        } else if clicked(ids!(op_eq)) {
            if let Some((lhs,op)) = self.pending.take() { self.word.combine(op,lhs); }
        } else if let Some((_,op)) = [(ids!(op_and),Logic::And),(ids!(op_or),Logic::Or),(ids!(op_xor),Logic::Xor)]
            .into_iter().find(|(id,_)| clicked(*id)) {
            self.pending = Some((x,op));
            self.word.set(0);
            self.refresh(cx,None);
            let input = self.text_input(cx,Self::fields()[self.radix].0);
            input.set_text(cx,"");
            input.set_key_focus(cx);
            return;
        } else if let Some(i) = [ids!(op_shl),ids!(op_shr),ids!(op_rol),ids!(op_ror)].into_iter().position(|id| clicked(id)) {
            self.word.shift(i%2==1,i>=2);
        } else { return; }
        self.refresh(cx,None);
    }

    fn bit_rect(rect: Rect, bit: u32) -> Rect {
        let cols = if rect.size.x >= 640.0 { 32 } else { 16 };
        let w = rect.size.x/cols as f64;
        let h = rect.size.y/(64/cols) as f64;
        let i = 63-bit;
        let gap = if i%4 == 3 { 5. } else { 1. };
        Rect {
            pos: rect.pos+dvec2((i%cols) as f64*w,(i/cols) as f64*h+1.),
            size: dvec2((w-gap).max(1.),h-3.),
        }
    }

    fn draw_grid(&mut self, cx: &mut Cx2d) {
        let rect = cx.turtle().rect();
        for bit in 0..64 {
            self.draw_bit.color = if self.word.value & (1<<bit) != 0 { self.bit_on } else { self.bit_off };
            self.draw_bit.draw_abs(cx,Self::bit_rect(rect,bit));
        }
        for bit in 0..64 {
            let cell = Self::bit_rect(rect,bit);
            let on = self.word.value & (1<<bit) != 0;
            let active = bit < self.word.width.bits();
            self.draw_bit_text.color = if !active { self.bit_muted } else if on { self.bit_bright } else { self.bit_text };
            let pos = cell.pos + cell.size*0.5;
            self.draw_bit_text.draw_abs(cx,pos-dvec2(4.,7.), if !active { "·" } else if on { "1" } else { "0" });
            if cell.size.y > 48. && bit%4 == 0 {
                let s = bit.to_string();
                self.draw_bit_text.draw_abs(cx,pos+dvec2(-3.5*s.len() as f64,10.),&s);
            }
        }
    }
}

impl Widget for CalcProgrammer {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if !self.view.visible || !self.ready { return; }
        let area = self.widget(cx,ids!(bit_grid)).area();
        match event.hits(cx,area) {
            Hit::FingerUp(e) if e.was_tap() && e.is_over => {
                let rect = area.rect(cx);
                if let Some(bit) = (0..self.word.width.bits()).find(|bit| Self::bit_rect(rect,*bit).contains(e.abs)) {
                    self.word.value ^= 1 << bit;
                    self.refresh(cx,None);
                }
            }
            Hit::FingerHoverIn(_) => cx.set_cursor(MouseCursor::Hand),
            _ => {}
        }
        self.view.handle_event(cx,event,scope);
        if let Event::Actions(actions) = event { self.actions(cx,actions); }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.ready {
            self.ready = true;
            self.radix = 1;
            self.refresh(cx,None);
        }
        while let Some(step) = self.view.draw_walk(cx,scope,walk).step() {
            if step.borrow::<TurtleStep>().is_some() { self.draw_grid(cx); }
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_word_operations_and_sign_extension() {
        for width in WordSize::ALL {
            let mut word = Word { width, signed: true, value: 0 };
            word.set(u64::MAX);
            assert_eq!(word.read(10),"-1");
            assert_eq!(word.parse("-1",10),Some(width.mask()));
            word.signed = false;
            for radix in [2,8,10,16] {
                assert_eq!(word.parse(&word.read(radix),radix),Some(width.mask()));
            }
            word.set(1);
            word.shift(true,true);
            assert_eq!(word.value,1 << (width.bits()-1));
            word.signed = true;
            assert_eq!(word.parse(&word.read(10),10),Some(word.value));
            word.shift(false,true);
            assert_eq!(word.value,1);
            word.combine(Logic::Xor,width.mask());
            word.shift(true,false);
            assert_eq!(word.signed(),-1);
        }
    }

    #[test]
    fn float_pattern_round_trip_and_units() {
        for single in [true,false] {
            for s in ["1.25","-0","-42.5","inf"] {
                let value = Word::float_bits(s,single).unwrap();
                assert_eq!(Word { value,..Default::default() }.float(single),s);
            }
        }
        assert_eq!(Word::float_bits("1",true),Some(0x3f800000));
        assert_eq!(Word::float_bits("1",false),Some(0x3ff0000000000000));
        assert_eq!(convert(32.,UNITS[2][1],UNITS[2][0]),0.);
        assert!((convert(1.,UNITS[5][1],UNITS[5][0])-1.609344).abs() < 1e-10);
    }
}
