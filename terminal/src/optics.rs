use super::*;
use crate::term::Screen;

impl MpTerm {
    pub(super) fn configure(&mut self, cinema: Cinema, active: bool) {
        if self.cinema.preset != cinema.preset && !self.host_palette {
            let p = cinema.preset.colors();
            if let Some(session) = self.session.as_mut() {
                let t = &mut session.terminal;
                t.set_theme(&p.ansi, p.ansi[7], p.ansi[0]);
                t.cursor_color = Some(p.accent);
            }
        }
        self.cinema = cinema;
        self.effects.inactive = !active;
    }

    pub(super) fn mark_color(&self, mark: Mark, alpha: f32) -> Vec4f {
        let p = self.cinema.preset.colors();
        Self::rgb_to_vec4(match mark {
            Mark::Plain => p.accent,
            Mark::Success => p.ansi[2],
            Mark::Warning => p.ansi[3],
            Mark::Error => p.ansi[1],
        }, alpha)
    }

    pub(super) fn scroll_fraction(&self) -> f64 {
        if self.scifi_mode { self.view_offset as f64 - self.effects.scroll.position } else { 0.0 }
    }

    pub(super) fn jump(&mut self, abs: u64) {
        if let Some(session) = self.session.as_ref() {
            let screen = session.terminal.screen();
            let index = screen.virtual_of_absolute(abs).unwrap_or(0);
            self.effects.target = screen.scrollback.len().saturating_sub(index.saturating_sub(1)) as f64;
        }
    }

    pub(super) fn advance(&mut self, now: f64, screen: &Screen, focused: bool) -> bool {
        if !self.scifi_mode { return false; }
        let fx = &mut self.effects;
        let last = fx.last_draw.replace(now);
        // A new gesture after a long idle gets its first frame, too.
        let dt = (now - last.unwrap_or(now)).clamp(0.0, 0.04);
        let animate = self.cinema.intensity() > 0.0 && !fx.suspended;
        let mut moving = false;
        let max = screen.scrollback.len() as f64;
        fx.target = fx.target.clamp(0.0, max);
        if animate && self.cinema.enabled(Layer::Scroll) && !self.selecting {
            moving |= fx.scroll.advance(fx.target, dt, 31.0);
            fx.scroll.position = fx.scroll.position.clamp(0.0, max);
        } else {
            fx.scroll.snap(fx.target);
        }
        let offset = fx.scroll.position.ceil() as usize;
        if self.view_offset != offset { fx.link = None; }
        self.view_offset = offset;
        let (x, y) = (screen.cursor.x.min(screen.cols - 1) as f64, screen.cursor.y as f64);
        if last.is_none() || !animate || !focused || !self.cinema.enabled(Layer::Trail) {
            fx.x.snap(x);
            fx.y.snap(y);
        } else {
            moving |= fx.x.advance(x, dt, 59.0);
            moving |= fx.y.advance(y, dt, 59.0);
        }
        moving
    }

    pub(super) fn draw_comet(&mut self, cx: &mut Cx2d, pos: Vec2d, now: f64) {
        let cell = dvec2(self.cell_w, self.cell_h);
        let head = pos + cell * 0.5;
        let tail = dvec2(-self.effects.x.velocity * cell.x, -self.effects.y.velocity * cell.y);
        let tail = tail * (0.024f64.min(160.0 / tail.length().max(1.0)));
        let radius = cell + dvec2(12.0, 12.0);
        let offset = dvec2(tail.x.min(0.0), tail.y.min(0.0)) - radius;
        self.comet.head = (-offset).into();
        self.comet.tail = tail.into();
        self.comet.cell = cell.into();
        self.comet.flash = decay(self.effects.key, now, 0.17);
        self.comet.ink = self.mark_color(Mark::Plain, self.cinema.intensity());
        self.comet.draw_abs(cx, Rect {
            pos: head + offset, size: radius * 2.0 + dvec2(tail.x.abs(), tail.y.abs()),
        });
    }

    pub(super) fn draw_phosphor(&mut self, cx: &mut Cx2d, screen: &Screen, top: usize,
        origin_y: f64, now: f64, glyphs: &[GlyphDraw]) {
        let power = self.cinema.intensity();
        let padding = self.inner_padding();
        let left = self.rect.pos.x + padding.x;
        let (w, h) = (self.cell_w, self.cell_h);
        let first = screen.absolute_of_virtual(top);
        let last = first + screen.rows as u64;
        self.phosphor.new_draw_call(cx);
        if power > 0.0 && self.cinema.enabled(Layer::Glow) {
            for g in glyphs {
                if g.bold || g.highlight || matches!(g.ch, '─'..='╿' | '⠁'..='⣿' | '$' | '❯' | '➜' | 'λ' | '#') {
                    let mut color = g.color;
                    color.w *= power * 0.12;
                    self.phosphor.paint(cx, Rect {
                        pos: dvec2(g.x - 4.0, g.y - 3.0),
                        size: dvec2(w*g.columns as f64 + 8.0, h + 6.0),
                    }, color, 0.0, 0.0);
                }
            }
        }
        for abs in first..=last {
            let stat = self.effects.history.line(abs);
            let y = origin_y + (abs-first) as f64 * h;
            let heat = decay(stat.changed, now, 0.20);
            if stat.mark != Mark::Plain {
                let ink = self.mark_color(stat.mark, 0.85);
                self.phosphor.paint(cx, Rect { pos: dvec2(left-6.0,y+2.0), size: dvec2(2.0,h-4.0) }, ink, 4.0, 0.0);
                if power > 0.0 {
                    self.phosphor.paint(cx, Rect { pos: dvec2(left-11.0,y), size: dvec2(12.0,h) },
                        self.mark_color(stat.mark, 0.27*power), 0.0, 0.0);
                }
            }
            if power > 0.0 && self.cinema.enabled(Layer::Ignition) && heat > 0.0 {
                let x = left + stat.first as f64*w;
                let width = (stat.end.saturating_sub(stat.first) as f64*w).max(w);
                let ink = self.mark_color(stat.mark, power*heat*0.21);
                self.phosphor.paint(cx, Rect { pos: dvec2(x-5.0,y-3.0), size: dvec2(width+10.0,h+6.0) }, ink, 0.0, 0.0);
                self.phosphor.paint(cx, Rect { pos: dvec2(x,y), size: dvec2(width,h) },
                    self.mark_color(stat.mark, power*heat*0.72), 1.0, 1.0-heat);
            }
        }
        let search = &self.effects.history.search;
        let start = search.hits.partition_point(|s| s.last < first);
        for i in start..search.hits.len() {
            let s = search.hits[i];
            if s.row > last { break; }
            let ink = if i == search.current { self.mark_color(Mark::Warning, 1.0) }
                else { self.mark_color(Mark::Plain, 0.72) };
            for row in first.max(s.row)..=last.min(s.last) {
                let (a, b) = s.columns(row, screen.cols);
                self.phosphor.paint(cx, Rect {
                    pos: dvec2(left + a as f64*w - 1.0, origin_y + (row-first) as f64*h),
                    size: dvec2((b - a) as f64*w + 2.0, h),
                }, ink, 2.0, 0.0);
            }
        }
        if let Some((s, _)) = &self.effects.link {
            for row in first.max(s.row)..=last.min(s.last) {
                let (a, b) = s.columns(row, screen.cols);
                self.phosphor.paint(cx, Rect {
                    pos: dvec2(left + a as f64*w, origin_y + (row-first+1) as f64*h - 1.0),
                    size: dvec2((b - a) as f64*w, 1.0),
                }, self.mark_color(Mark::Plain, 0.95), 4.0, 0.0);
            }
        }
        let sweep = decay(self.effects.submit, now, 0.26);
        if power > 0.0 && sweep > 0.0 && self.cinema.enabled(Layer::Ignition) {
            self.phosphor.paint(cx, Rect {
                pos: dvec2(left, self.rect.pos.y + self.effects.source.y - h*0.5),
                size: dvec2(screen.cols as f64*w, h),
            }, self.mark_color(Mark::Plain, power*sweep.sqrt()), 1.0, 1.0-sweep);
        }
    }

    pub(super) fn draw_lens(&mut self, cx: &mut Cx2d, screen: &Screen, now: f64) {
        let power = self.cinema.intensity();
        if power > 0.0 {
            self.lens.pitch = cx.current_dpi_factor() as f32;
            self.lens.scan = self.cinema.enabled(Layer::Scanlines) as u8 as f32;
            self.lens.ink = self.mark_color(if decay(self.effects.pulse, now, 0.4) > 0.0 {
                self.effects.mark
            } else { Mark::Plain }, power);
            self.lens.center = self.effects.source.into();
            self.lens.ring = if self.cinema.enabled(Layer::Shockwaves) {
                1.0 - decay(self.effects.wave, now, 0.48)
            } else { 1.0 };
            self.lens.draw_abs(cx, self.rect);
        }
        if self.cinema.enabled(Layer::Rail) {
            let h = (self.rect.size.y - 16.0).max(1.0);
            let pos = self.rect.pos + dvec2(self.rect.size.x - 12.0, 8.0);
            self.effects.history.aggregate(h as usize);
            let bins = &self.effects.history.bins;
            let pitch = h / bins.len().max(1) as f64;
            self.rail.new_draw_call(cx);
            for (i, bin) in bins.iter().enumerate() {
                self.rail.ink = self.mark_color(bin.mark, if bin.mark == Mark::Plain { 0.55 } else { 1.0 });
                self.rail.density = bin.density;
                self.rail.beacon = (bin.mark != Mark::Plain || bin.command) as u8 as f32;
                self.rail.draw_abs(cx, Rect {
                    pos: pos + dvec2(0.0, i as f64*pitch), size: dvec2(9.0, pitch),
                });
            }
            let height = (h * screen.rows as f64 / screen.total_rows() as f64).max(5.0).min(h);
            let offset = self.effects.scroll.position / screen.scrollback.len().max(1) as f64;
            self.phosphor.new_draw_call(cx);
            self.phosphor.paint(cx, Rect {
                pos: pos + dvec2(-1.0, (h-height)*(1.0-offset)), size: dvec2(11.0, height),
            }, self.mark_color(Mark::Plain, if self.effects.scrubbing { 0.95 } else { 0.52 }), 2.0, 0.0);
        }
    }
}
