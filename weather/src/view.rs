//! The forecast surface: the DSL for both resident faces — the full
//! forecast and the compact home-widget tile the host switches to with
//! `HostedViewMode` over `Event::Custom` (the same message a standalone
//! window and a module's isolate both receive; the `HostedView` child
//! below reads it and swaps faces on its own — nothing here parses it) —
//! the clock tick and the sample forecast.
//!
//! The full face is the sky with the city and temperature leading, then
//! the hourly strip, the ten-day list, the detail cards and the footer,
//! all in one scroller; a glass button opens the locations sheet. The city
//! is chosen from a short, named list (never inferred from the machine's
//! location) and persisted to whatever storage a host gives this instance.
//! The built-in provider supplies a local sample forecast. All surfaces
//! use the same provider snapshot and its source badge.

use crate::daily::ForecastDays;
use crate::hourly::{GlyphIcon, HourlyStrip};
use crate::model::{
    compass, describe, hhmm_of, local_hhmm, search_cities, temp, utc_now, uv_text, City, CityId, Forecast,
    ForecastCache, ForecastProvider, SkyInputs, MAX_CITIES, WeatherState,
};
use crate::parts::{PageDots, SolarArc};
use crate::settings::{Edit, Notice, Settings};
use crate::sky::SkyView;
use makepad_widgets::makepad_platform::storage::{StorageHandle, StorageResponse};
use makepad_widgets::*;

/// The hero fades out and the compact header pins in over this scroll band.
const HEADER_PIN_START: f64 = 120.0;
const HEADER_PIN_END: f64 = 180.0;
/// The sky drifts for this long after an interaction or a data change,
/// then rests (the no-repaint-at-rest law).
const SKY_ANIM_TAIL: f64 = 1.2;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    // Inter 300 for the temperatures: the theme's family with its latin
    // member re-weighted, every fallback member kept.
    let Light = theme.font_regular{
        font_family +: {latin := FontMember{res: crate_resource("makepad_widgets:resources/Inter.ttf") weight: 300.0 asc: 0.0 desc: 0.0}}
    }
    let SkyText = Label{padding: 0 draw_text +: {
        color: theme.color_text_on_accent
        text_style: theme.font_regular{font_size: 12.75}
    }}
    let SkyDim = SkyText{draw_text.color: #ffffffe0}
    let SkyBold = SkyText{draw_text.text_style: theme.font_bold{font_size: 9.75}}
    let SourcePill = RoundedView{
        width: Fit height: 22 padding: Inset{left: 9 right: 9} align: Align{x: 0.5 y: 0.5}
        draw_bg +: {color: #102b48ce border_radius: 11.0 border_size: 0}
        source_text := SkyBold{text: "Unavailable" draw_text.color: #ffffff}
    }

    // One glass profile for every panel over the sky (the glass lane owns
    // the material underneath; these are the design's numbers).
    let ForecastPanel = GaussRoundedView{
        width: Fill height: Fit flow: Down padding: 16
        draw_bg +: {
            corner_radius: 12.0
            blur_level: 2.0 lensing_effect: 1.0
            lensing_strength: 1.5 lensing_width: 6.0
            tint_color: #102b48 tint_alpha: 0.20 surface_alpha: 1.0
            border_alpha: 0.10 border_width: 0.5 specular_strength: 0.0
        }
    }
    let Hairline = View{width: Fill height: 0.5 show_bg: true draw_bg.color: #ffffff1f}
    let DetailCard = ForecastPanel{
        width: Fill height: 179 flow: Down spacing: 0
        head := View{width: Fill height: 20 flow: Right spacing: 6 align: Align{y: 0.5}
            icon := Icon{width: 14 height: 14 icon_walk: Walk{width: 14 height: 14}}
            title := SkyBold{draw_text.color: #ffffffcc}
        }
        value := SkyText{margin: Inset{top: 8} draw_text.text_style: theme.font_regular{font_size: 24}}
        note := SkyText{width: Fill max_lines: 3 margin: Inset{top: 6} draw_text.text_style: theme.font_regular{font_size: 11.25}}
    }
    // The sheet's own glass, not a flat theme panel: the same frosted
    // profile as the forecast panels over the sky, so the city names stay
    // readable no matter what the current city's sky art looks like behind
    // them.
    let Sheet = ForecastPanel{
        height: Fill padding: Inset{bottom: 20}
        draw_bg +: {corner_radius: 14.0}
    }
    let SheetRow = View{
        width: Fill height: 64 flow: Right align: Align{y: 0.5} padding: Inset{left: 20 right: 20}
        cursor: MouseCursor.Hand
        // A View grabs key focus on press by default (view.rs's
        // `grab_key_focus`); left off here so picking a city does not
        // steal it from WeatherView's own arrow-key city switching.
        grab_key_focus: false
        View{width: Fill height: Fit flow: Down spacing: 2
            city := SkyText{width: Fill max_lines: 1 draw_text.text_style: theme.font_bold{font_size: 12.75}}
            country := SkyDim{width: Fill max_lines: 1 draw_text.text_style.font_size: 9.75}
        }
        check := SkyText{text: "✓" visible: false draw_text.color: theme.color_focus draw_text.text_style: theme.font_bold{font_size: 15}}
        // Hidden while `search` has text (those rows are results, not the
        // person's own list); a plain View, not SkyDim, since it needs its
        // own tap target.
        remove := View{width: 32 height: 32 margin: Inset{left: 4} align: Align{x: 0.5 y: 0.5}
            cursor: MouseCursor.Hand grab_key_focus: false
            SkyDim{text: "×" draw_text.text_style: theme.font_bold{font_size: 17}}
        }
    }

    mod.widgets.WeatherLocationsBase = #(WeatherLocations::register_widget(vm))
    mod.widgets.WeatherLocations = set_type_default() do mod.widgets.WeatherLocationsBase{
        width: Fill height: Fill
        rows_scroll := PortalList{width: Fill height: Fill contain_scroll: true
            Location := SheetRow{}
        }
    }

    mod.widgets.WeatherViewBase = #(WeatherView::register_widget(vm))
    mod.widgets.WeatherView = set_type_default() do mod.widgets.WeatherViewBase{
        width: Fill height: Fill
        app_view := HostedView{
            full: View{width: Fill height: Fill flow: Overlay
                sky_full := SkyView{width: Fill height: Fill draw_sky +: {border_radius: 0.0 feather: 96.0}}
                forecast_scroll := ScrollYView{width: Fill height: Fill flow: Down
                    // The phone gets no desktop scroll bar: the handle is
                    // painted only when the scroller is wide (its clip rect
                    // is the room the face got); scrolling itself stays.
                    scroll_bars +: {scroll_bar_y +: {draw_bg +: {
                        pixel: fn() {
                            let wide = step(600.0, self.draw_clip.z - self.draw_clip.x)
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(1.0, self.rect_size.y * self.norm_scroll, self.size, self.rect_size.y * self.norm_handle, self.border_radius)
                            sdf.fill_keep(mix(self.color, mix(self.color_hover, self.color_drag, self.drag), self.hover))
                            sdf.stroke(mix(self.border_color, mix(self.border_color_hover, self.border_color_drag, self.drag), self.hover), self.border_size)
                            return sdf.result * wide
                        }
                    }}}
                    hero := View{width: Fill height: Fit flow: Down
                        padding: Inset{top: 52 left: 16 right: 16 bottom: 20}
                        align: Align{x: 0.5}
                        hero_city := SkyText{draw_text.text_style.font_size: 21}
                        hero_temp := SkyText{draw_text.text_style: Light{font_size: 75}}
                        // Portrait stacks the condition over H/L; the short
                        // landscape face puts them on one line.
                        hero_line := View{width: Fit height: Fit flow: Down spacing: 6 margin: Inset{top: 6} align: Align{x: 0.5 y: 0.5}
                            hero_cond := SkyText{draw_text.text_style: theme.font_bold{font_size: 15}}
                            hero_hilo := SkyText{}
                        }
                    }
                    // The bottom 80: the 64 pt control bar plus a gap, so
                    // the last card clears it.
                    panels := View{width: Fill height: Fit flow: Down spacing: 12
                        padding: Inset{left: 16 right: 16 bottom: 80}
                        hourly := ForecastPanel{
                            summary := SkyText{width: Fill max_lines: 2 draw_text.text_style: theme.font_regular{font_size: 11.25}}
                            Hairline{margin: Inset{top: 8}}
                            hours := HourlyStrip{margin: Inset{top: 12}}
                        }
                        daily := ForecastPanel{
                            heading := SkyBold{text: "10-DAY FORECAST" draw_text.color: #ffffffcc}
                            days := ForecastDays{margin: Inset{top: 8}}
                        }
                        details := View{width: Fill height: Fit flow: Down spacing: 12
                            View{width: Fill height: Fit flow: Right spacing: 12
                                uv_card := DetailCard{head.title.text: "UV INDEX" head.icon.draw_icon.svg: crate_resource("self:resources/icons/uv.svg")
                                    uv_bar := View{width: Fill height: 4 margin: Inset{top: 10} show_bg: true
                                        draw_bg +: {
                                            level: uniform(0.0)
                                            pixel: fn(){
                                                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                                                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, 1.0)
                                                let c = mix(mix(vec4(0.36, 0.78, 0.45, 1.0), vec4(0.95, 0.83, 0.32, 1.0), smoothstep(0.0, 0.5, self.pos.x)), vec4(0.93, 0.35, 0.35, 1.0), smoothstep(0.5, 1.0, self.pos.x))
                                                sdf.fill(mix(vec4(1.0, 1.0, 1.0, 0.18), c, step(self.pos.x, self.level)))
                                                return sdf.result
                                            }
                                        }
                                    }
                                }
                                sun_card := DetailCard{head.title.text: "SUNRISE" head.icon.draw_icon.svg: crate_resource("self:resources/icons/sunrise.svg")
                                    arc := SolarArc{width: 80 height: 36 margin: Inset{top: 6}}
                                }
                            }
                            View{width: Fill height: Fit flow: Right spacing: 12
                                wind_card := DetailCard{head.title.text: "WIND" head.icon.draw_icon.svg: crate_resource("self:resources/icons/wind.svg")
                                    arrow := IconRotated{width: 32 height: 32 icon_walk: Walk{width: 32 height: 32} margin: Inset{top: 6}
                                        draw_icon +: {svg: crate_resource("self:resources/icons/arrow.svg")}}
                                }
                                humidity_card := DetailCard{head.title.text: "HUMIDITY" head.icon.draw_icon.svg: crate_resource("self:resources/icons/humidity.svg")}
                            }
                            View{width: Fill height: Fit flow: Right spacing: 12
                                precip_card := DetailCard{head.title.text: "PRECIPITATION" head.icon.draw_icon.svg: crate_resource("self:resources/icons/precip.svg")}
                                feels_card := DetailCard{head.title.text: "FEELS LIKE" head.icon.draw_icon.svg: crate_resource("self:resources/icons/feels.svg")}
                            }
                        }
                        footer := SkyDim{width: Fill draw_text.text_style.font_size: 9}
                    }
                }
                // The compact header pins in once the hero has scrolled away:
                // a glass layer, so it composites above the glass panels.
                header := glass.Layer{visible: false width: Fill height: 116 flow: Overlay
                    scrim := View{width: Fill height: Fill show_bg: true
                        draw_bg +: {
                            color: #102b48
                            pin: uniform(0.0)
                            pixel: fn(){
                                // Keep scrolling numbers out of the pinned temperature line.
                                let opacity = self.pin * (1.0 - smoothstep(0.73, 1.0, self.pos.y))
                                return vec4(self.color.rgb, 1.0) * opacity
                            }
                        }
                    }
                    View{width: Fill height: 92 flow: Down align: Align{x: 0.5} padding: Inset{top: 46}
                        header_city := SkyText{draw_text.text_style: theme.font_bold{font_size: 12.75}}
                        header_line := SkyText{draw_text.text_style.font_size: 9.75}
                    }
                }
                // The controls sit on a 64 pt bar of the sky's own dark
                // tone, not loose over the forecast rows. A glass layer, so it
                // composites above the glass panels it overlaps.
                chrome := glass.Layer{width: Fill height: Fill flow: Down
                    // Shared by hero and pinned header, including the entire fade.
                    View{width: Fill height: 46 align: Align{x: 0.5 y: 0.5} padding: Inset{top: 10}
                        full_source := SourcePill{}
                    }
                    View{width: Fill height: Fill}
                    // Symmetric: a 48 pt spacer mirrors the locations
                    // button, so the dots sit on the true centre.
                    bar := View{width: Fill height: 64 flow: Right align: Align{y: 0.5}
                        padding: Inset{left: 16 right: 16} show_bg: true
                        draw_bg +: {
                            color: #0d1f33
                            pixel: fn(){
                                let hairline = 1.0 - step(0.5, self.pos.y * self.rect_size.y)
                                return mix(vec4(self.color.rgb * 0.9, 0.9), vec4(0.14, 0.14, 0.14, 0.14), hairline)
                            }
                        }
                        View{width: 48 height: 48}
                        // Fill, not Fit: the dots stay small and centred
                        // (PageDots centres in whatever turtle rect it
                        // gets), but the swipe-to-change-city gesture
                        // (WeatherView::handle_event) gets this whole
                        // column as its hit area, not just the 6 pt dots.
                        View{width: Fill height: Fill align: Align{x: 0.5 y: 0.5}
                            dots := PageDots{width: Fill height: Fill}
                            notice := View{visible: false width: Fill height: 44 cursor: MouseCursor.Hand align: Align{x: 0.5 y: 0.5}
                                notice_label := SkyBold{}
                            }
                        }
                        View{width: Fit height: Fit
                            locations := View{width: 48 height: 48 align: Align{x: 0.5 y: 0.5}
                                cursor: MouseCursor.Hand show_bg: true grab_key_focus: false
                                draw_bg +: {
                                    pixel: fn(){
                                        let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                                        sdf.circle(24.0, 24.0, 24.0)
                                        sdf.fill(vec4(1.0, 1.0, 1.0, 0.14))
                                        return sdf.result
                                    }
                                }
                                Icon{icon_walk: Walk{width: 24 height: 24}
                                    draw_icon +: {svg: crate_resource("self:resources/icons/locations.svg") color: #ffffff}
                                }
                            }
                        }
                    }
                }
                // Declared after `header`/`chrome`, so its own glass registers
                // its overlay later than theirs (draw_list_2d.rs's
                // `overlay_seq`) and always paints above the pinned header,
                // scrolled or not.
                View{width: Fill height: Fill flow: Right align: Align{x: 0.0 y: 0.0}
                    padding: Inset{top: 14 left: 14}
                    glass.LensChip{
                        local_time_label := SkyText{text: "--:--" draw_text.text_style: theme.font_bold{font_size: 12.75}}
                    }
                }
                View{width: Fill height: Fill flow: Right align: Align{x: 1.0 y: 0.0}
                    padding: Inset{top: 14 right: 14}
                    unit_toggle := View{width: Fit height: Fit cursor: MouseCursor.Hand grab_key_focus: false
                        glass.LensChip{
                            unit_label := SkyText{text: "°C" draw_text.text_style: theme.font_bold{font_size: 12.75}}
                        }
                    }
                }
                // A plain View draws in the pass's normal body, always
                // beneath `header` and `chrome` above: both are glass.Layer,
                // which lifts its content into the pass's overlay z-order
                // (draw_list_2d.rs, begin_overlay_reuse) regardless of DSL
                // order. Without this inner glass.Layer the sheet painted
                // behind the chrome bar instead of over it.
                sheet_layer := View{visible: false width: Fill height: Fill flow: Overlay
                    glass.Layer{width: Fill height: Fill
                        scrim_sheet := View{width: Fill height: Fill show_bg: true draw_bg.color: #00000066 cursor: MouseCursor.Default grab_key_focus: false}
                        sheet_frame := View{width: Fill height: Fill flow: Down
                            sheet := Sheet{
                                View{width: Fill height: 56 flow: Overlay
                                    View{width: Fill height: Fill align: Align{x: 0.5 y: 0.5}
                                        SkyText{text: "Locations" draw_text.text_style: theme.font_bold{font_size: 16.5}}
                                    }
                                    // Tapping the scrim behind the sheet
                                    // also closes it, but that has no
                                    // visible affordance of its own — this
                                    // does.
                                    View{width: Fill height: Fill flow: Right align: Align{x: 1.0 y: 0.5} padding: Inset{right: 12}
                                        close_sheet := View{width: 40 height: 40 align: Align{x: 0.5 y: 0.5}
                                            cursor: MouseCursor.Hand grab_key_focus: false
                                            SkyDim{text: "×" draw_text.text_style: theme.font_bold{font_size: 22}}
                                        }
                                    }
                                }
                                View{width: Fill height: Fit padding: Inset{left: 16 right: 16 bottom: 4}
                                    search := glass.SearchField{width: Fill empty_text: "Search for a city"}
                                }
                                search_status := SkyDim{
                                    width: Fill height: Fit visible: false
                                    margin: Inset{left: 20 right: 20 top: 4 bottom: 4}
                                }
                                location_list := WeatherLocations{}
                            }
                        }
                    }
                }
            }
            tile: View{width: Fill height: Fill flow: Overlay
                sky_tile := SkyView{width: Fill height: Fill draw_sky +: {border_radius: 0.0 feather: 64.0}}
                tile_text := View{width: Fill height: Fill flow: Down
                    padding: Inset{left: 12 right: 12 top: 8}
                    tile_source := SourcePill{height: 20 padding: Inset{left: 7 right: 7}
                        source_text.draw_text.text_style.font_size: 8.25
                    }
                    tile_city := SkyText{width: Fill max_lines: 1 margin: Inset{top: 2} draw_text.text_style: theme.font_bold{font_size: 12}}
                    tile_temp := SkyText{margin: Inset{top: 2} draw_text.text_style: Light{font_size: 39}}
                    condition := View{width: Fill height: 24 margin: Inset{top: 2} flow: Right spacing: 6 align: Align{y: 0.5}
                        condition_icon := GlyphIcon{width: 24 height: 24}
                        tile_cond := SkyText{width: Fill max_lines: 1 draw_text.color: #ffffffe0 draw_text.text_style.font_size: 9.75}
                    }
                    tile_hilo := SkyText{margin: Inset{top: 6} draw_text.color: #ffffffe0 draw_text.text_style: theme.font_bold{font_size: 9.75}}
                }
            }
        }
    }
}

/// The glass layer completes its own draw. Supply PortalList's visible
/// rows here, inside that layer, while its draw step is still active.
#[derive(Script, ScriptHook, Widget)]
pub struct WeatherLocations {
    #[deref]
    view: View,
    #[rust]
    rows: Vec<City>,
    #[rust]
    searching: bool,
    #[rust]
    selected: Option<CityId>,
}

impl WeatherLocations {
    fn draw_locations(&self, cx: &mut Cx2d, list: &mut PortalList) {
        let rows = &self.rows;
        list.set_item_range(cx, 0, rows.len());
        while let Some(i) = list.next_visible_item(cx) {
            let Some(city) = rows.get(i) else { continue };
            let row = list.item(cx, i, live_id!(Location));
            row.label(cx, ids!(city)).set_text(cx, city.name);
            if self.searching {
                row.label(cx, ids!(country)).set_text(cx, &format!("{} · {:.2}°, {:.2}°", city.country, city.lat, city.lon));
            } else {
                row.label(cx, ids!(country)).set_text(cx, city.country);
            }
            row.widget(cx, ids!(check)).set_visible(cx, Some(city.id()) == self.selected);
            row.widget(cx, ids!(remove)).set_visible(cx, !self.searching && rows.len() > 1);
            row.draw_all(cx, &mut Scope::empty());
        }
    }
}

impl Widget for WeatherLocations {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = step.as_portal_list().borrow_mut() {
                self.draw_locations(cx, &mut list);
            }
        }
        DrawStep::done()
    }
}

/// The forecast, the city choice and the sky art: one widget with two
/// resident faces (`app_view`, a `HostedView`). Owns everything the
/// standalone window's `App` used to own, so a module host gets the same
/// weather a window does.
#[derive(Script, ScriptHook, Widget)]
pub struct WeatherView {
    #[deref]
    view: View,
    /// Set once, on the first event or draw: a window seats this widget
    /// before its `Startup` event, a module host after `create` mints it.
    #[rust]
    started: bool,
    #[rust]
    settings: Settings,
    #[rust]
    cache: ForecastCache,
    /// A slow tick that keeps the city's clock and the "Now" hour current.
    #[rust]
    tick: Option<Timer>,
    #[rust]
    last_size: Vec2d,
    /// The instance's storage jail (module) or its own namespace
    /// (standalone): the chosen city persists there instead of only for
    /// the session. Set before the first event by the module's `create`
    /// or the standalone window's startup.
    #[rust]
    storage: Option<StorageHandle>,
    /// The sky's drift clock and the NextFrame chain that advances it —
    /// only for a short tail after an interaction or a data change.
    #[rust]
    sky_frame: NextFrame,
    #[rust]
    sky_time: f64,
    #[rust]
    sky_last: f64,
    #[rust]
    sky_until: f64,
    /// The last pin fraction applied to the hero and header.
    #[rust]
    header_fraction: f64,
    #[rust]
    sheet_open: bool,
    /// A dev override of the sky's inputs (the standalone's `--sky` flag),
    /// so every condition can be looked at without waiting for weather.
    #[rust]
    sky_override: Option<SkyInputs>,
    /// A drag in flight over the page dots: where it started, so release
    /// can measure how far the finger travelled.
    #[rust]
    swipe_start: Option<f64>,
}

impl WeatherView {
    /// A host handed this instance its storage: the chosen city loads
    /// from and saves to it from now on.
    pub fn set_storage(&mut self, cx: &mut Cx, storage: StorageHandle) {
        self.settings.load(cx, &storage);
        self.storage = Some(storage);
    }

    pub fn set_provider(&mut self, cx: &mut Cx, provider: Box<dyn ForecastProvider>) {
        self.cache = ForecastCache::new(provider);
        self.refresh_forecast(cx);
    }

    /// The host calls this when a live provider's revision changes.
    pub fn refresh_forecast(&mut self, cx: &mut Cx) {
        let now = utc_now();
        if self.cache.refresh(&self.settings.state, now) {
            self.render(cx, now);
        }
    }

    /// Force the sky's inputs regardless of the forecast (dev only).
    pub fn set_sky_override(&mut self, cx: &mut Cx, inputs: Option<SkyInputs>) {
        self.sky_override = inputs;
        let now = utc_now();
        self.cache.refresh(&self.settings.state, now);
        self.render(cx, now);
    }

    /// The text zone the sky keeps its art out of: one box around this
    /// frame's text (the ink, not the rows), so the sky follows the labels
    /// wherever the face puts them; the glass panels are a soft zone. A
    /// change redraws once more.
    fn sync_zones(&mut self, cx: &mut Cx2d) {
        // The ink bounds of a drawn widget; an undrawn one (no text yet, a
        // hidden row) adds nothing. A label's area is its glyph run, whose
        // rect is the first glyph's, so its box is that glyph's origin plus
        // the measured run (the zone's feather absorbs the slack); anything
        // else answers with its own rect.
        let ink = |view: &View, cx: &mut Cx2d, id: &[LiveId]| -> Option<Rect> {
            let widget = view.widget(cx, id);
            let area = widget.area();
            if !area.is_valid(cx) {
                return None;
            }
            let mut r = area.rect(cx);
            if let Some(label) = widget.borrow::<Label>() {
                let text = label.text();
                let run = label.draw_text.prepare_single_line_run(cx, &text)?;
                r.pos.y -= 2.0;
                r.size = dvec2(run.width_in_lpxs as f64, (run.ascender_in_lpxs - run.descender_in_lpxs) as f64);
            }
            (r.size.x > 0.0 && r.size.y > 0.0).then_some(r)
        };
        let union = |rects: &[Option<Rect>]| -> Rect {
            let mut out: Option<Rect> = None;
            for r in rects.iter().flatten() {
                out = Some(match out {
                    None => *r,
                    Some(u) => {
                        let p = dvec2(u.pos.x.min(r.pos.x), u.pos.y.min(r.pos.y));
                        let q = dvec2((u.pos.x + u.size.x).max(r.pos.x + r.size.x), (u.pos.y + u.size.y).max(r.pos.y + r.size.y));
                        Rect { pos: p, size: q - p }
                    }
                });
            }
            out.unwrap_or_default()
        };
        match self.face(cx) {
            HostedViewMode::Tile => {
                // The city and temperature are large type in a box that
                // leaves the top-right corner to the art; the condition and
                // H/L rows are small type in a full-width band to the
                // bottom, so their scrim reads as a vignette, not a box.
                let large = union(&[ink(&self.view, cx, ids!(tile_city)), ink(&self.view, cx, ids!(tile_temp))]);
                let rows = union(&[
                    ink(&self.view, cx, ids!(condition_icon)),
                    ink(&self.view, cx, ids!(tile_cond)),
                    ink(&self.view, cx, ids!(tile_hilo)),
                ]);
                let sky_rect = self.view.widget(cx, ids!(sky_tile)).area().rect(cx);
                let band = Rect { pos: dvec2(sky_rect.pos.x, rows.pos.y), size: dvec2(sky_rect.size.x, sky_rect.pos.y + sky_rect.size.y - rows.pos.y) };
                let small = if rows.size.y > 0.0 { band } else { Rect::default() };
                if let Some(mut sky) = self.view.widget(cx, ids!(sky_tile)).borrow_mut::<SkyView>() {
                    sky.set_zones(cx, &[large], &[small], &[]);
                }
            }
            HostedViewMode::Full => {
                let hero = union(&[
                    ink(&self.view, cx, ids!(hero_city)),
                    ink(&self.view, cx, ids!(hero_temp)),
                    ink(&self.view, cx, ids!(hero_cond)),
                    ink(&self.view, cx, ids!(hero_hilo)),
                ]);
                let footer = ink(&self.view, cx, ids!(footer)).unwrap_or_default();
                let panels = ink(&self.view, cx, ids!(panels)).unwrap_or_default();
                if let Some(mut sky) = self.view.widget(cx, ids!(sky_full)).borrow_mut::<SkyView>() {
                    sky.set_zones(cx, &[hero], &[footer], &[panels]);
                }
            }
        }
    }

    /// The face the host asked for (`HostedViewMode`, read off the
    /// embedded `HostedView`).
    pub fn face(&self, cx: &Cx) -> HostedViewMode {
        self.view.widget(cx, ids!(app_view)).borrow::<HostedView>().map(|h| h.mode()).unwrap_or_default()
    }

    pub fn ai_summary(&self) -> &str {
        &self.cache.summary
    }

    /// The snapshot the assistant's read tools answer from.
    pub(crate) fn ai_data(&mut self) -> (&WeatherState, &ForecastCache) {
        // A call can arrive before the first event or draw.
        self.cache.refresh(&self.settings.state, utc_now());
        (&self.settings.state, &self.cache)
    }

    /// Select a city the way the Locations sheet does.
    pub(crate) fn ai_select_city(&mut self, cx: &mut Cx, city: City) -> bool {
        self.ensure_started(cx);
        self.edit(cx, Edit::Select(city))
    }

    /// The timer stops; nothing this widget owns outlives its isolate.
    pub fn shutdown(&mut self, cx: &mut Cx) {
        if let Some(t) = self.tick.take() {
            cx.stop_timer(t);
        }
    }

    fn sync_settings(&mut self, cx: &mut Cx) {
        if let Some(storage) = &self.storage {
            self.settings.save(cx, storage);
        }
        let notice = self.settings.notice;
        self.view.widget(cx, ids!(notice)).set_visible(cx, notice.is_some());
        self.view.widget(cx, ids!(dots)).set_visible(cx, notice.is_none());
        if let Some(notice) = notice {
            self.view.label(cx, ids!(notice_label)).set_text(cx, notice.label());
        }
        if let Some(mut dots) = self.view.widget(cx, ids!(dots)).borrow_mut::<PageDots>() {
            dots.set(cx, self.settings.state.cities.len(), self.settings.state.city);
        }
        if self.sheet_open {
            let text = self.view.text_input(cx, ids!(search)).text();
            self.bind_locations(cx, &text);
        }
        self.refresh_forecast(cx);
        self.view.redraw(cx);
    }

    fn edit(&mut self, cx: &mut Cx, edit: Edit) -> bool {
        if !self.settings.edit(edit) {
            self.update_search_status(cx, &format!("You can save {MAX_CITIES} cities. Remove one to add another."));
            return false;
        }
        self.sync_settings(cx);
        self.wake_sky(cx);
        true
    }

    fn step_city(&mut self, cx: &mut Cx, delta: i32) {
        let state = &self.settings.state;
        let next = (state.city as i32 + delta).rem_euclid(state.cities.len() as i32) as usize;
        self.edit(cx, Edit::Select(state.cities[next]));
    }

    fn bind_locations(&mut self, cx: &mut Cx, text: &str) {
        let searching = !text.trim().is_empty();
        let rows = if searching { search_cities(text) } else { self.settings.state.cities.clone() };
        self.update_search_status(cx, if rows.is_empty() { "No matching city" } else { "" });
        if let Some(mut list) = self.view.widget(cx, ids!(location_list)).borrow_mut::<WeatherLocations>() {
            list.rows = rows;
            list.searching = searching;
            list.selected = Some(self.settings.state.city().id());
            list.redraw(cx);
        }
    }

    fn update_search_status(&mut self, cx: &mut Cx, text: &str) {
        self.view.widget(cx, ids!(search_status)).set_visible(cx, !text.is_empty());
        if !text.is_empty() {
            self.view.label(cx, ids!(search_status)).set_text(cx, text);
        }
    }

    /// The search runs over the built-in city catalogue on every keystroke:
    /// no request, no wait.
    fn on_search_changed(&mut self, cx: &mut Cx, text: String) {
        let list = self.view.portal_list(cx, ids!(rows_scroll));
        list.stop_scrolling();
        list.set_first_id_and_scroll(0, 0.0);
        self.bind_locations(cx, &text);
    }

    fn on_storage(&mut self, cx: &mut Cx, responses: &[StorageResponse]) {
        let mut changed = false;
        for response in responses {
            changed |= self.settings.receive(response);
        }
        if changed {
            self.sync_settings(cx);
        }
    }

    fn set_sheet(&mut self, cx: &mut Cx, open: bool) {
        self.sheet_open = open;
        self.view.widget(cx, ids!(sheet_layer)).set_visible(cx, open);
        if open {
            self.view.text_input(cx, ids!(search)).set_text(cx, "");
            self.on_search_changed(cx, String::new());
        } else {
            // The search field may have taken key focus while the sheet was
            // up; hand it back so the arrow keys keep switching cities.
            if self.face(cx) == HostedViewMode::Full {
                cx.set_key_focus(self.view.area());
            }
        }
        self.view.redraw(cx);
    }

    fn wake_sky(&mut self, cx: &mut Cx) {
        if self.face(cx) != HostedViewMode::Full {
            return;
        }
        self.sky_until = Cx::monotonic_now() + SKY_ANIM_TAIL;
        self.sky_last = 0.0;
        self.sky_frame = cx.new_next_frame();
    }

    /// The one-line summary over the hourly strip: what the next hours
    /// bring, and the wind when it gusts.
    fn summary_text(forecast: &Forecast, cells: &[crate::model::HourCell]) -> String {
        let mut change: Option<String> = None;
        let Some(now_code) = forecast.code() else { return "Current conditions unavailable.".into() };
        for cell in cells.iter().skip(1) {
            if let crate::model::HourCell::Hour { label, code: Some(code), .. } = cell {
                if crate::model::sky_kind(*code) != crate::model::sky_kind(now_code) {
                    change = Some(format!("{} expected around {}:00.", describe(*code), label));
                    break;
                }
            }
        }
        let mut text = change.unwrap_or_else(|| format!("{} conditions will continue for the next hours.", describe(now_code)));
        if let Some(g) = forecast.current.wind_gusts_10m.filter(|g| *g >= 30.0) {
            text.push_str(&format!(" Wind gusts up to {} km/h.", g.round() as i64));
        }
        text
    }

    fn set_card(&mut self, cx: &mut Cx, card: &[LiveId], value: &str, note: &str) {
        let card = self.view.widget(cx, card);
        card.label(cx, ids!(value)).set_text(cx, value);
        card.label(cx, ids!(note)).set_text(cx, note);
    }

    /// Push the model into every label of both faces.
    fn render(&mut self, cx: &mut Cx, now: i64) {
        let city = *self.settings.state.city();
        for id in [ids!(full_source), ids!(tile_source)] {
            self.view.widget(cx, id).label(cx, ids!(source_text)).set_text(cx, &self.cache.badge);
        }
        self.view.label(cx, ids!(hero_city)).set_text(cx, city.name);
        self.view.label(cx, ids!(tile_city)).set_text(cx, city.name);
        self.view.label(cx, ids!(header_city)).set_text(cx, city.name);
        self.view.label(cx, ids!(unit_label)).set_text(cx, self.settings.state.unit.label());
        let forecast = self.cache.forecast.clone();
        let cur = &forecast.current;
        let code = forecast.code();
        let (hi, lo) = forecast.today_high_low();
        self.view.label(cx, ids!(local_time_label)).set_text(cx, &local_hhmm(&city, now));
        let temp_text = temp(cur.temperature_2m, self.settings.state.unit);
        let cond = forecast.condition();
        let hilo = format!("H:{}  L:{}", temp(hi, self.settings.state.unit), temp(lo, self.settings.state.unit));
        self.view.label(cx, ids!(hero_temp)).set_text(cx, &temp_text);
        let tile_temp = format!("{}{}", temp_text.trim_end_matches('°'), self.settings.state.unit.label());
        self.view.label(cx, ids!(tile_temp)).set_text(cx, &tile_temp);
        self.view.label(cx, ids!(hero_cond)).set_text(cx, cond);
        self.view.label(cx, ids!(tile_cond)).set_text(cx, cond);
        self.view.label(cx, ids!(hero_hilo)).set_text(cx, &hilo);
        self.view.label(cx, ids!(tile_hilo)).set_text(cx, &hilo);
        self.view.label(cx, ids!(header_line)).set_text(cx, &format!("{} · {}", temp_text, cond));
        let cells = forecast.hour_cells();
        self.view.label(cx, ids!(summary)).set_text(cx, &Self::summary_text(&forecast, &cells));
        self.view.widget(cx, ids!(condition_icon)).set_visible(cx, code.is_some());
        if let Some(mut icon) = self.view.widget(cx, ids!(condition_icon)).borrow_mut::<GlyphIcon>() {
            icon.set_glyph(cx, code.and_then(|c| crate::model::glyph(c, forecast.is_day())));
        }

        if let Some(mut hours) = self.view.widget(cx, ids!(hours)).borrow_mut::<HourlyStrip>() {
            hours.set_cells(cx, city.id(), cells, self.settings.state.unit);
        }
        let days = forecast.days();


        // The detail cards.
        let uv = forecast.current_uv();
        let (uv_value, uv_word) = uv_text(uv);
        let uv_note = match (uv, days.first().and_then(|d| d.uv_max)) {
            (Some(_), Some(max)) => format!("{uv_word}. Peaks at {} today.", max.round() as i64),
            (Some(_), None) => uv_word.to_string(),
            _ => "Unavailable".into(),
        };
        self.set_card(cx, ids!(uv_card), &uv_value, &uv_note);
        let uv_bar = self.view.view(cx, ids!(uv_bar));
        uv_bar.set_visible(cx, uv.is_some());
        let level = (uv.unwrap_or(0.0) / 11.0).clamp(0.0, 1.0) as f32;
        uv_bar.set_uniform(cx, live_id!(level), &[level]);

        let today = days.first();
        let (rise, set) = today.map(|d| (d.sunrise.clone(), d.sunset.clone())).unwrap_or((None, None));
        self.view.widget(cx, ids!(arc)).set_visible(cx, rise.is_some() && set.is_some());
        match (&rise, &set) {
            (Some(r), Some(s)) => {
                self.set_card(cx, ids!(sun_card), &hhmm_of(r), &format!("Sunset {}", hhmm_of(s)));
                let phase = cur.time.as_deref().map(|now| crate::model::solar_phase(now, Some(r), Some(s), forecast.is_day())).unwrap_or(1.0);
                let t = day_fraction(cur.time.as_deref(), r, s).unwrap_or(if phase > 0.5 { 0.5 } else { -1.0 });
                if let Some(mut arc) = self.view.widget(cx, ids!(arc)).borrow_mut::<SolarArc>() {
                    arc.set_progress(cx, t as f32);
                }
            }
            _ => self.set_card(cx, ids!(sun_card), "—", "Unavailable"),
        }

        self.view.widget(cx, ids!(arrow)).set_visible(cx, cur.wind_speed_10m.is_some() && cur.wind_direction_10m.is_some());
        match cur.wind_speed_10m {
            Some(w) => {
                let dir = cur.wind_direction_10m;
                let note = match (dir, cur.wind_gusts_10m) {
                    (Some(d), Some(g)) => format!("From the {}. Gusts {} km/h.", compass(d), g.round() as i64),
                    (Some(d), None) => format!("From the {}.", compass(d)),
                    _ => "".into(),
                };
                self.set_card(cx, ids!(wind_card), &format!("{} km/h", w.round() as i64), &note);
                let mut arrow = self.view.widget(cx, ids!(arrow));
                // The arrow points where the wind blows TO: the reported
                // direction is where it comes from.
                let angle = (dir.unwrap_or(0.0) + 180.0).to_radians() as f32;
                script_apply_eval!(cx, arrow, { draw_icon.rotation_angle: #(angle) });
            }
            None => self.set_card(cx, ids!(wind_card), "—", "Unavailable"),
        }
        match cur.relative_humidity_2m {
            Some(h) => self.set_card(cx, ids!(humidity_card), &format!("{}%", h.round() as i64), if h >= 70.0 { "Humid." } else if h <= 30.0 { "Dry air." } else { "Comfortable." }),
            None => self.set_card(cx, ids!(humidity_card), "—", "Unavailable"),
        }
        match today.and_then(|d| d.precip_sum) {
            Some(sum) => {
                let chance = today.and_then(|d| d.precip_chance).map(|c| format!(" {}% chance.", c.round() as i64)).unwrap_or_default();
                self.set_card(cx, ids!(precip_card), &format!("{:.1} mm", sum), &format!("Forecast today.{chance}"));
            }
            None => self.set_card(cx, ids!(precip_card), "—", "Unavailable"),
        }
        match cur.apparent_temperature {
            Some(a) => {
                let note = match cur.temperature_2m {
                    Some(t) if a < t - 1.5 => "Wind makes it feel cooler.",
                    Some(t) if a > t + 1.5 => "Humidity makes it feel warmer.",
                    _ => "Similar to the actual temperature.",
                };
                self.set_card(cx, ids!(feels_card), &temp(Some(a), self.settings.state.unit), note);
            }
            None => self.set_card(cx, ids!(feels_card), "—", "Unavailable"),
        }
        if let Some(mut list) = self.view.widget(cx, ids!(days)).borrow_mut::<ForecastDays>() {
            list.set_days(cx, days, cur.temperature_2m, self.settings.state.unit);
        }
        self.view.label(cx, ids!(footer)).set_text(cx, self.cache.footer());

        let inputs = self.sky_override.unwrap_or_else(|| forecast.sky_inputs());
        for id in [ids!(sky_full), ids!(sky_tile)] {
            if let Some(mut sky) = self.view.widget(cx, id).borrow_mut::<SkyView>() {
                sky.set_conditions(cx, inputs);
            }
        }
        self.view.redraw(cx);
    }

    /// The faces follow the room they are given: the tile's breathing
    /// room and its landscape/medium variants, the full face's landscape.
    fn apply_sizing(&mut self, cx: &mut Cx, size: Vec2d) {
        let compact = size.y < 140.0;
        if let Some(mut text) = self.view.view(cx, ids!(tile_text)).borrow_mut() {
            text.layout.padding.top = if compact { 4.0 } else { 8.0 };
            text.layout.padding.left = if size.x < 160.0 { 6.0 } else { 12.0 };
            text.layout.padding.right = text.layout.padding.left;
        }
        let temp_size = if size.y < 90.0 { 16.5 } else if compact { 21.0 } else if size.y < 176.0 || size.x < 176.0 { 27.0 } else { 36.0 };
        let mut temperature = self.view.widget(cx, ids!(tile_temp));
        script_apply_eval!(cx, temperature, { draw_text.text_style.font_size: #(temp_size) });
        let mut hilo = self.view.widget(cx, ids!(tile_hilo));
        script_apply_eval!(cx, hilo, { margin.top: 2.0 });
        self.view.widget(cx, ids!(condition)).set_visible(cx, !compact);
        self.view.widget(cx, ids!(tile_hilo)).set_visible(cx, size.y >= 104.0);

        // Place the sheet before the list calculates its viewport and clip.
        if let Some(mut frame) = self.view.view(cx, ids!(sheet_frame)).borrow_mut() {
            frame.layout.padding.top = (size.y - 538.0).max(0.0);
        }
        // Keep the city below the fixed source, time and unit controls.
        let landscape_full = size.x >= 650.0 && size.y < 500.0;
        let (city_size, temp_full, cond_size, top, bottom) = if landscape_full {
            (16.5, 36.0, 10.5, 46.0, 8.0)
        } else {
            (21.0, 75.0, 15.0, 52.0, 20.0)
        };
        if let Some(mut hero) = self.view.view(cx, ids!(hero)).borrow_mut() {
            hero.layout.padding.top = top;
            hero.layout.padding.bottom = bottom;
        }
        if let Some(mut line) = self.view.view(cx, ids!(hero_line)).borrow_mut() {
            line.layout.flow = if landscape_full { Flow::right() } else { Flow::Down };
            line.layout.spacing = if landscape_full { 8.0 } else { 6.0 };
        }
        let line_top = if landscape_full { 2.0 } else { 6.0 };
        let hilo_full = if landscape_full { 10.5 } else { 12.75 };
        let mut hero_city = self.view.widget(cx, ids!(hero_city));
        script_apply_eval!(cx, hero_city, { draw_text.text_style.font_size: #(city_size) });
        let mut hero_temp = self.view.widget(cx, ids!(hero_temp));
        script_apply_eval!(cx, hero_temp, { draw_text.text_style.font_size: #(temp_full) });
        let mut hero_line = self.view.widget(cx, ids!(hero_line));
        script_apply_eval!(cx, hero_line, { margin.top: #(line_top) });
        let mut hero_cond = self.view.widget(cx, ids!(hero_cond));
        script_apply_eval!(cx, hero_cond, { draw_text.text_style.font_size: #(cond_size) });
        let mut hero_hilo = self.view.widget(cx, ids!(hero_hilo));
        script_apply_eval!(cx, hero_hilo, { draw_text.text_style.font_size: #(hilo_full) });
    }

    /// The compact header pins in as the hero scrolls out.
    fn sync_header(&mut self, cx: &mut Cx) {
        let hero_area = self.view.widget(cx, ids!(hero)).area();
        let hero_h = if hero_area.is_valid(cx) { hero_area.rect(cx).size.y } else { HEADER_PIN_END };
        let Some(extent) = self.view.view(cx, ids!(forecast_scroll)).scroll_extent() else { return };
        let scrolled = extent.pos.y;
        let end = HEADER_PIN_END.min(hero_h.max(HEADER_PIN_END - HEADER_PIN_START));
        let start = end - (HEADER_PIN_END - HEADER_PIN_START);
        let t = ((scrolled - start) / (end - start)).clamp(0.0, 1.0);
        if t == self.header_fraction {
            return;
        }
        let shown = t > 0.0;
        self.header_fraction = t;
        self.view.widget(cx, ids!(header)).set_visible(cx, shown);
        if shown {
            let alpha = t as f32;
            self.view.view(cx, ids!(header.scrim)).set_uniform(cx, live_id!(pin), &[alpha]);
            let c = vec4(1.0, 1.0, 1.0, alpha);
            for id in [ids!(header_city), ids!(header_line)] {
                self.view.label(cx, id).set_text_color(cx, c);
            }
        }
        // The hero fades as the header arrives, never both at full ink.
        // Each label on its own: the condition and H/L sit one level down,
        // in `hero_line`.
        let hero_alpha = (1.0 - t) as f32;
        let c = vec4(1.0, 1.0, 1.0, hero_alpha);
        for id in [ids!(hero_city), ids!(hero_temp), ids!(hero_cond), ids!(hero_hilo)] {
            self.view.label(cx, id).set_text_color(cx, c);
        }
    }

    /// Start on the first event or draw, whichever comes first: a window
    /// seats this view before its `Startup` event, a module host after
    /// `create` mints it — either way before anything else reaches it.
    fn ensure_started(&mut self, cx: &mut Cx) {
        if self.started {
            return;
        }
        self.started = true;
        self.tick = Some(cx.start_timeout((60 - utc_now().rem_euclid(60)) as f64));
        self.sync_settings(cx);
    }
}

/// Where `now` sits between sunrise (0) and sunset (1); none outside.
fn day_fraction(now: Option<&str>, sunrise: &str, sunset: &str) -> Option<f64> {
    let minute = |s: &str| -> Option<f64> {
        let t = s.split('T').nth(1)?;
        let mut p = t.split(':');
        Some(p.next()?.parse::<f64>().ok()? * 60.0 + p.next()?.get(0..2)?.parse::<f64>().ok()?)
    };
    let (n, r, s) = (minute(now?)?, minute(sunrise)?, minute(sunset)?);
    if s <= r || n < r || n > s {
        return None;
    }
    Some((n - r) / (s - r))
}

impl Widget for WeatherView {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.ensure_started(cx);
        if let Event::Storage(responses) = event {
            self.on_storage(cx, responses);
        }
        if self.tick.as_ref().is_some_and(|t| t.is_event(event).is_some()) || matches!(event, Event::Resume) {
            if let Some(timer) = self.tick.take() {
                cx.stop_timer(timer);
            }
            self.tick = Some(cx.start_timeout((60 - utc_now().rem_euclid(60)) as f64));
            self.refresh_forecast(cx);
        }
        if let Some(frame) = self.sky_frame.is_event(event) {
            if self.sky_last > 0.0 {
                self.sky_time += (frame.time - self.sky_last).clamp(0.0, 0.05);
            }
            self.sky_last = frame.time;
            if let Some(mut sky) = self.view.widget(cx, ids!(sky_full)).borrow_mut::<SkyView>() {
                sky.set_time(cx, self.sky_time);
            }
            if Cx::monotonic_now() < self.sky_until && self.face(cx) == HostedViewMode::Full {
                self.sky_frame = cx.new_next_frame();
            }
        }
        if matches!(event, Event::MouseDown(_) | Event::TouchUpdate(_) | Event::Scroll(_)) {
            self.wake_sky(cx);
        }
        if let Event::BackPressed { .. } = event {
            if self.sheet_open && event.back_pressed() {
                self.set_sheet(cx, false);
                return;
            }
        }
        if let Event::KeyDown(ke) = event {
            if !self.sheet_open && cx.key_focus() == self.view.area() {
                match ke.key_code {
                    KeyCode::ArrowLeft => self.step_city(cx, -1),
                    KeyCode::ArrowRight => self.step_city(cx, 1),
                    _ => {}
                }
            }
        }
        // A swipe across the page dots: the same city change a tap in the
        // Locations sheet makes, just gestured from the dots' own small
        // area instead — raw finger tracking, since a plain tap-action
        // query (as the buttons below use) only ever sees the release, not
        // how far it travelled from the press.
        let dots_area = if self.sheet_open || self.settings.notice.is_some() || self.face(cx) != HostedViewMode::Full {
            Area::Empty
        } else {
            self.view.widget(cx, ids!(dots)).area()
        };
        match event.hits(cx, dots_area) {
            Hit::FingerDown(e) if e.is_primary_hit() => {
                self.swipe_start = Some(e.abs.x);
            }
            Hit::FingerUp(e) => {
                if let Some(start) = self.swipe_start.take() {
                    let dx = e.abs.x - start;
                    if !e.cancelled && dx.abs() > 24.0 {
                        self.step_city(cx, if dx < 0.0 { 1 } else { -1 });
                    }
                }
            }
            _ => {}
        }
        if let Event::Actions(actions) = event {
            let tapped = |id: &[LiveId]| self.view.view(cx, id).finger_up(actions).is_some_and(|fe| fe.is_over && !fe.cancelled);
            if !self.sheet_open {
                if tapped(ids!(locations)) {
                    self.set_sheet(cx, true);
                } else if tapped(ids!(unit_toggle)) {
                    self.edit(cx, Edit::Unit(self.settings.state.unit.toggle()));
                } else if tapped(ids!(notice)) {
                    match self.settings.notice.take() {
                        Some(Notice::LoadFailed) => {
                            if let Some(storage) = &self.storage {
                                self.settings.load(cx, storage);
                            }
                        }
                        Some(Notice::Conflict) => self.set_sheet(cx, true),
                        _ => {}
                    }
                    self.sync_settings(cx);
                }
            } else if tapped(ids!(close_sheet)) || self.view.view(cx, ids!(scrim_sheet)).finger_down(actions).is_some() {
                self.set_sheet(cx, false);
            } else if let Some(text) = self.view.text_input(cx, ids!(search)).changed(actions) {
                self.on_search_changed(cx, text);
            } else {
                let list = self.view.portal_list(cx, ids!(rows_scroll));
                for (i, row) in list.items_with_actions(actions) {
                    let locations = self.view.widget(cx, ids!(location_list));
                    let Some((city, searching)) = locations.borrow::<WeatherLocations>()
                        .and_then(|list| list.rows.get(i).map(|city| (*city, list.searching))) else { continue };
                    if !searching && row.view(cx, ids!(remove)).finger_up(actions).is_some_and(|e| e.is_over && !e.cancelled) {
                        self.edit(cx, Edit::Remove(city.id()));
                        break;
                    }
                    if row.view(cx, &[]).finger_up(actions).is_some_and(|e| e.is_over && !e.cancelled) {
                        if self.edit(cx, Edit::Select(city)) {
                            self.set_sheet(cx, false);
                        }
                        break;
                    }
                }
            }
        }
        self.view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.ensure_started(cx);
        let size = cx.turtle().rect().size;
        if size.x >= 1.0 && (size.x - self.last_size.x).abs() + (size.y - self.last_size.y).abs() > 0.5 {
            self.last_size = size;
            self.apply_sizing(cx, size);
        }
        if self.face(cx) == HostedViewMode::Full {
            self.sync_header(cx);
        }
        let step = self.view.draw_walk(cx, scope, walk);
        if step.is_done() {
            self.sync_zones(cx);
            if cx.key_focus().is_empty() && self.face(cx) == HostedViewMode::Full {
                cx.set_key_focus(self.view.area());
            }
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_app_module::AppModule;

    #[test]
    fn location_rows_fit_the_sheet_and_keep_their_labels_inside_the_clip() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::WEATHER_MODULE.register(vm);
            let value = script_eval!(vm, { use mod.widgets.* WeatherView{} });
            WidgetRef::script_from_value(vm, value)
        });
        root.borrow_mut::<WeatherView>().unwrap().set_sheet(&mut cx, true);
        let size = dvec2(360.0, 720.0);
        let pass = DrawPass::new(&mut cx);
        pass.set_size(&mut cx, size);
        let overlay = cx.with_vm(|vm| Overlay::script_new(vm));
        let mut list = DrawList2d::new(&mut cx);
        let event = DrawEvent::default();
        {
            let mut draw = CxDraw::new(&mut cx, &event);
            let mut cx2d = Cx2d::new(&mut draw);
            cx2d.begin_pass(&pass, None);
            list.begin_always(&mut cx2d);
            overlay.begin(&mut cx2d);
            cx2d.begin_root_turtle(size, Layout::flow_overlay());
            root.draw_all(&mut cx2d, &mut Scope::empty());
            cx2d.end_pass_sized_turtle();
            overlay.end(&mut cx2d);
            list.end(&mut cx2d);
            cx2d.end_pass(&pass);
        }
        let rows = root.portal_list(&cx, ids!(rows_scroll));
        let (_, tokyo) = rows.get_item(3).unwrap();
        assert_eq!(tokyo.label(&cx, ids!(country)).text(), "Japan");
        let country = tokyo.widget(&cx, ids!(country)).area();
        let list_rect = root.widget(&cx, ids!(rows_scroll)).area().clipped_rect(&cx);
        assert!(list_rect.pos.y + list_rect.size.y >= size.y - 21.0, "{list_rect:?}");
        assert!(country.rect(&cx).size.y > 0.0);
        assert_eq!(country.clipped_rect(&cx).size.y, country.rect(&cx).size.y);
    }
}
