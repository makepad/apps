# Makepad DSO

Makepad DSO displays enabled inputs on a Rigol DHO924S or a Mac. The scope view draws calibrated samples on a ten-by-eight graticule. The DC meter shows the instrument's sample-average voltage. The Rust plot preserves the minimum and maximum sample within each screen pixel. Samples stay in Rust memory while Splash owns the layout, interaction and instrument controls.

To change your scope with an AI coding agent, start with [SCOPE-AGENTS.md](SCOPE-AGENTS.md). For AI control over Ethernet, pairing, and live Splash examples, see the [instrument agent guide](tools/rigol-agent-guide.md). The [installed API reference](src/bin/dsoctl/api.txt) lists the instrument methods and their arguments.

## Run and connect

Build the three binaries from the paired Makepad workspace.

```sh
cargo build --release -p makepad-dso --bins
```

To install a self-contained Mac app with the widget fonts and icons, run `cargo makepad desktop bundle --install="$HOME/Applications" -p makepad-dso`. Drag the window by its title or the space beside it. A custom Splash panel can assign `caption_handle` to its draggable header area.

On macOS, opening Makepad DSO discovers the scope over Bonjour (`_scpi-raw._tcp`) and connects directly. The Rigol uses its local acquisition service on port 5555. To set a desktop address explicitly use `--connect host:port` or `MAKEPAD_DSO_ADDR`. For a macOS app bundle, run `python3 tools/configure-macos-bundle.py "/path/to/Makepad DSO.app"` before signing. Direct mode can control the instrument while its ordinary OOS UI is running. On macOS, allow local network access or forward the SCPI connection through SSH.

```sh
ssh -N -L 127.0.0.1:15555:127.0.0.1:5555 root@scope-host
# In a second terminal
target/release/makepad-dso --connect 127.0.0.1:15555
```

The DHO924S supports standalone boot, release updates over SSH and rollback. [Internal installation and recovery](RIGOL.md)

For USB development sessions, the SDK image contains the native build and the Makepad resources. With the USB inserted, run the following from an OOS root shell. Startup saves the current channel, timebase and trigger settings, starts the OOS hardware acquisition service, then gives the DSI display and front-panel input to Makepad. Its log is at `/tmp/makepad-dso-ui.log`.

```sh
cd /mnt/usb/makepad-rigol-sdk
sh mount-sdk.sh
sh rigol-session.sh start
```

From another shell, `sh /mnt/usb/makepad-rigol-sdk/rigol-session.sh stop` returns the screen to the original OOS supervisor. The DSO renderer uses the Makepad Linux direct backend with GBM, EGL and GLES on KMS. The FocalTech touchscreen feeds Makepad through Linux evdev.

The launcher uses the Free Run acquisition companion at `/opt/oos-free-run/oos-ui` inside the mounted SDK when the executable is present. Free Run continuously acquires the analog waveform without waiting for an edge. If the companion is absent, the launcher uses the instrument’s installed `/bin/oos-ui`. Standard OOS supports Auto, Normal and Single sweeps. A Free Run request against that service reports that the setting is unavailable and leaves the confirmed sweep visible. The acquisition log is `/tmp/makepad-dso-acquire.log` on OOS.

The companion's corresponding GPL source is in `/opt/oos-free-run/source.tar.gz` on the SDK. To build it from upstream OOS v0.1.14, apply the Free Run acquisition changes (GPL, not distributed in this repository) to the OOS checkout, then run `cargo build --locked --release --target aarch64-unknown-linux-musl` in its `ui` directory.

The persistent USB SDK includes Rust and Cargo at `/opt/rust/bin`, source at `/src/makepad` and the native release cache at `/build`. To rebuild the Rust binaries from OOS, run

```sh
chroot /tmp/makepad-rigol-sdk /bin/sh -c '
  export PATH=/opt/rust/bin:/usr/bin:/bin CARGO_TARGET_DIR=/build
  cd /src/makepad && cargo build --release --offline -j2 -p makepad-dso --bins
'
```

Splash edits take effect immediately when sent to the running app through `eval`.

The real 3D modes draw the front sweep at full screen resolution. The Rigol retains 32 sweeps. The Mac retains 64 and uses up to 1024 horizontal bins per sweep on wide Retina displays. Each bin retains its measured extrema and their sample times. `DsoPlot{history_bins: 0}` selects detail automatically for the display.

## Front panel

| Physical control | Action in the supplied layout |
| --- | --- |
| Upper Intensity knob (multipurpose 1) | Turn two detents to change the last selected channel’s view. Press to open or close Settings |
| CH1–CH4 | Select a visible channel or enable a hidden one. Press the focused channel key again to turn it off |
| Two different CH keys together | Enable both and merge their panes. Press the same pair again to separate the second channel |
| Horizontal Menu | Open or close instrument settings |
| Horizontal Scale | Set time/div on the 1–2–5 sequence. Clockwise zooms in |
| Vertical Scale | Set volts/div on the selected channel. Clockwise zooms in |
| Horizontal Position | Adjust acquisition delay. Press to zero |
| Vertical Position | Adjust channel offset. Press to zero |
| Trigger Menu | Open the trigger controls and Ethernet address in Settings |
| Trigger Slope | Cycle rising, falling, and either edge |
| Trigger Level | Adjust the edge level. Press to center it between the measured waveform minimum and maximum when its channel is the analog trigger source |
| Run/Stop, Single, Force | Control the acquisition |
| Measure | Switch between the waveform and the DC meter |

The channel LEDs follow the instrument enable mask, and the Run/Stop indicator follows acquisition state. The UART dispatcher exposes further named buttons to custom Splash layouts. Assign a callback to `mod.dso.panel` to customize a key. Call `mod.dso.default_panel(code, delta)` to use the supplied behavior. A knob delivers +1 clockwise, −1 counterclockwise, and 0 on a push. Keys deliver 1 on press and a separate `"release"` event.

## Desktop bench

In a window at least 1050 points wide the scope shows a bench: a toolbar, the channels and protocols on the left, the controls of one subject on the right, and a dock below with the protocol log, statistics, display emulator and bench scripts. Nothing covers the signals. The built-in 7-inch screen and narrower windows keep the touch pages. **UI mode** in **System → Appearance & theme**, **UI Layout Mode** in the bench's System tab, or `mod.dso.ui_mode("desktop")` chooses either layout for any screen, and the choice is kept. Changing it leaves the acquisition, connection, channels, trigger, protocols and theme as they are.

The Scope, Mixed-Signal, Spectrum and Quad workspaces each keep their own views. Scroll zooms the time axis, Shift and scroll changes the volts/div, and a drag moves the picture along either axis. The trigger tag and the cursors drag too.

| Key | Action |
| --- | --- |
| Space | Run or stop |
| S | Single |
| C | Cursors |
| L, I, B | Show or hide the channel list, the controls and the dock |
| 1–4 | Select a channel |
| Esc | Leave the maximized view |

Screen sync pauses while the bench is up, because the other screen shows the touch layout. The acquisition mode is shown but cannot be changed: the instrument gives no readback for it.

## Splash control

To edit any input independently use `mod.dso.channel_volts_div(3, 0.5)`, `mod.dso.channel_offset(3, 0.0)` and `mod.dso.channel_coupling(3, "DC")`. These also work on disabled inputs. Read back the settings from `mod.dso.status().channels.ch3`.

Use the same API from the default UI, a replacement layout or an AI session. The local `dsoctl` accepts one expression or a full Splash file on stdin. On the scope, SSH runs it inside the active internal runtime. The live SCPI connection exposes the scope’s Ethernet IPv4 address as `mod.dso.status().ethernet_ip`, including through an SSH tunnel. Standalone DSO1/DSO2 recordings omit interface addresses.

```sh
ssh -T root@scope-host 'dso-boot eval' <<'SPLASH'
mod.dso.channel(1)
mod.dso.coupling("DC")
mod.dso.volts_div(0.5)
mod.dso.time_div(0.00001)
mod.dso.view("meter")
SPLASH

ssh -T root@scope-host 'dso-boot eval' < my-panel.splash
```

| Method | Argument or result |
| --- | --- |
| `status()` | Confirmed channel, enable mask, coupling, run/trigger state, DC volts, limits, sample count, time calibration, hardware rate and transfer rate |
| `channel(1..4)`, `channel_enabled(number, bool)` | Select or enable a physical input |
| `volts_div(volts)`, `offset(volts)`, `coupling(mode)` | Configure the selected input. Modes are `"DC"`, `"AC"` and `"GND"` |
| `time_div(seconds)`, `delay(seconds)` | Configure the horizontal axis |
| `trigger_sweep(mode)` | Select `"free"`, `"auto"`, `"normal"` or `"single"`. Free Run requires the USB SDK’s extended acquisition service |
| `trigger_source(1..4)` | Select the physical analog input that supplies the trigger edge. The waveform channel is selected separately with `channel()` |
| `trigger_slope(edge)` | Select `"rising"`, `"falling"` or `"either"`, corresponding to SCPI `POS`, `NEG` and `RFAL` |
| `trigger_level(volts)`, `running(bool)` | Set the edge threshold, start acquisition or stop it |
| `single()`, `force()` | Arm a single acquisition or issue an immediate force trigger |
| `trigger_menu(bool)` | Open the trigger controls and Ethernet address in Settings. Opening them also reveals the drawer |
| `focus(bool)` | Hide the controls for full-screen viewing with `true` (default) or open the drawer with `false`. Read `status().focus` for the current state |
| `view("waveform")`, `view("meter")` | Switch the local layout |
| `focus_channel(n)` | Select an already-enabled pane for measurements and the Intensity dial |
| `toggle_channel(n)` | Toggle input 1–4 from its current hardware state |
| `channel_layout(layout)` | Select Overlay, or a Multiview layout with `"rows"`, `"columns"`, or `"grid"` |
| `usb_device_open(bool, device)`, `usb_device_status()` | Turn the USB channel on or off. Its pane shares the screen with the traces by the channel layout and is the device on the rear USB port: `"piano"`, `"keyboard"`, `"touchpad"`, `"gamepad"`, `"serial"`, `"media"`, `"composite"`, `"audio"` or `"passthrough"`. Settings has the same switch beside **LA** |
| `usb_audio_status()` | What the USB pane's Audio view shows and plays: the focused stream's `sample_rate`, `peak_dbfs`, `rms_dbfs` (a full-scale sine reads −3.01), `hz` and `thd` as a ratio, and the state of the monitor on GEN OUT and a front USB DAC |
| `channel_render_mode(n, mode)` | Choose any waveform/FFT mode or `"meter"` for an individual channel. Read its view, calibration, and measurements with `status().channels.ch1` through `ch4` |
| `render_mode(mode)` | Select a local waveform or spectrum mode on the active channel. `"trace"` draws a single 2D sweep. `"phosphor"` shows yellow-to-green 2D persistence. `"waterfall"` and `"surface"` (default) draw 3D from calibrated samples. `"spectrum"` (alias `"fft"`) displays their frequency spectrum in dBV RMS. `"spectrum_scroll"` (alias `"fft_scroll"`) displays the horizontal FFT history. The drawer labels it **FFT Scroll**. `"spectrum_flyout"` (alias `"fft_flyout"`) opens **FFT Flyout**, a perspective view of successive calibrated spectra. Read `status().render_mode` for the selection |
| `waterfall_depth(value)` | Adjust perspective depth in all five 3D modes. Finite values are clamped to 0.2–1.0, starting at 0.65. **Depth − / +** adjusts this by 0.1. Read `status().waterfall_depth` for the effective value |
| `waterfall(bool)` | Select the real-data Waterfall with `true` or 2D Trace with `false`. The `status().waterfall` flag is true in Waterfall, Surface, and FFT Flyout |
| `persistence(bool)`, `glow(bool)` | Select Phosphor with `true`, or Trace with `false`. Each captured sweep fades toward green with a 450 ms intensity half-life. Set `phosphor_tail_color` on `DsoPlot` to change the aged hue. `status().persistence` and `status().glow` are true only in Phosphor mode |
| `trace_color(color)`, `layout(widget)` | Restyle the trace or replace the live panel |

On the Rigol and Mac the waveform opens edge to edge. Tap a pane to focus its channel for the dials. Set the on-grid readouts under **System → Numbers**. Double-tap anywhere, also on a meter, the logic lines or a USB device, to open Settings, which take the whole screen. Swipe left or right within a pane to move through its channel's swipe set. Release past a quarter-pane width to commit. Close Settings with **✕**, **Escape** or Horizontal Menu. On Mac, drag the empty area beside the traffic lights to move the window.

The **Views** tab of Settings shows the live scope above the timebase, the pane layout and Run, Stop and Single. A CH tab has the channel's ten views and its input. Tap a view to show it. The round key beside it puts it in the swipe set or takes it out, and its number is the view's place. **← Earlier** and **Later →** move the view shown. The sets are kept across restarts.

Rows, Columns and Grid arrange the panes. Channels share a pane only after a deliberate merge, from the CH keys, Settings or `mod.dso.merge_channels(1, 2)`. Tap a channel label in a shared waveform, or its own FFT/meter band, to select it. Use `mod.dso.unmerge_channel(2)` to give it a separate pane. Each DC voltmeter collects a rolling two-minute history of calibrated sample-average readings. Pauses and unavailable measurements leave gaps. `mod.dso.overlays_visible(false)` shows just the graphs and their grids.

**FFT Scroll** puts frequency on the vertical axis, from DC at the bottom to Nyquist at the top. Each newly displayed spectrum adds one column on the right. Older columns move left. Color gives the level in dBV RMS, using the scale shown on the plot. One dial step clockwise from Spectrum opens this view.

**FFT Flyout** follows FFT Scroll on the Intensity dial. The newest spectrum sits in front, with frequency running from DC on the left to Nyquist on the right. Height and color show dBV RMS. Older spectra recede in depth. Open the channel's **View tools** and use **3D depth − / +** to adjust the separation of successive spectra, or call `mod.dso.waterfall_depth(0.65)`. The 3D views share this setting.

In a channel’s **View tools**, **FFT trace** cycles through **Live**, **Power average**, and **Max hold**. The warm trace always follows the latest spectrum. The teal trace shows the comparison, with its sweep count printed on the plot. Spectrogram displays the two profiles along its right edge, with frequency aligned to the image and dBV increasing to the right.

Power average computes the arithmetic mean of squared RMS volts independently in each FFT bin, then converts back to dBV. Max hold keeps the strongest measured level in each bin. They share the distinct timed sweeps collected since **Clear**. Live and non-FFT views pause collection. Reopening a comparison includes the currently displayed sweep once. Changing the source or acquisition axes resets the comparison. Clearing a stopped acquisition leaves it empty until a fresh sweep arrives.

Use `mod.dso.channel_fft_comparison(1, "average")` or `"max_hold"` or `"live"` for CH1, and `mod.dso.clear_fft_comparison(1)` to start again. The channel object at `mod.dso.status().channels.ch1` exposes `fft_comparison`, `fft_comparison_sweeps`, `fft_comparison_peak_hz` and `fft_comparison_peak_dbv`. Peak readbacks give the strongest bin of the selected comparison.

The FFT runs on calibrated waveform samples in every render mode. `mod.dso.status()` returns the strongest bin’s center frequency (`spectrum_peak_hz`) and level relative to 1 V RMS (`spectrum_peak_dbv`). The peak search includes DC and Nyquist. The unpadded record spacing (`spectrum_resolution_hz`) is the waveform sample rate divided by the number of samples actually analyzed. The displayed FFT bin spacing (`spectrum_bin_spacing_hz`) uses the padded transform length. `spectrum_nyquist_hz` is half the waveform sample rate. Read `spectrum_input_points` and `spectrum_fft_points` for the acquired and padded lengths. `spectrum_result_id` advances only when a transform completes. The spectrum fields are nil when no FFT result is available. A spectrum with no detected peak has nil peak fields.

A successful setting call queues the command. Read `status()` after the next acquisition for the effective instrument values. Clipping, AC/ground coupling, or an unavailable sample average makes `dc_volts` nil. Display-point mean and RMS remain separate measurements. The UI reports transport reads/s and instrument frame rate separately. Repeated reads can return the same trigger capture.

For a rising-edge single capture on CH1, first set the edge conditions, then arm the instrument.

```splash
mod.dso.trigger_source(1)
mod.dso.trigger_slope("rising")
mod.dso.trigger_level(0.5)
mod.dso.single()
```

`status().trigger_sweep` and `trigger_slope` use the same lowercase names as their setters. `trigger_source` returns the OOS source identifier as a string. Analog sources are `"CHAN1"` through `"CHAN4"`. A digital or stored-reference trigger selected through OOS appears as `"D0"` through `"D15"` or `"R1"` through `"R10"`. The menu and Splash source setter select the four analog channels. `trigger_status` reports `"Stopped"`, `"Triggered"`, `"Auto"` or `"Waiting"`. `trigger_level` is in volts. These settings are available from live instrument readback even when the selected waveform channel is off. A missing readback is nil. `trigger_menu` reports local menu visibility.

For a custom panel, start with [instrument.splash](src/instrument.splash). The `plot := DsoPlot{}` widget renders the native trace. `mod.dso.instrument_styles` holds the shared text, key and row styles ([source](src/instrument_styles.splash)). Named labels such as `dc_digits` receive live text updates. Loading a new tree preserves the acquisition and the current instrument settings.

## Remote waveforms

Use the live viewer against SCPI, or consume the identical calibrated frames published by the running Makepad app over SSH. Each binary frame contains physical channel, sample spacing and origin, gain and offset, measurements, sequence and instrument hardware counter. Slow subscribers can skip frames. The [stream format and sample reader](STREAM.md) describe the binary record.

```sh
ssh -T root@scope-host 'dso-boot stream --extended' | target/release/makepad-dso --stream-stdin
# To record the same frames
ssh -T root@scope-host 'dso-boot stream' > capture.dso
```

The `--extended` option includes the confirmed trigger configuration for the viewer. The recording example uses the default DSO1 format for existing readers. Stream viewers follow the physical scope’s selected input. Use SSH eval to control the source or supply an already forwarded Unix control socket with `--control-socket path`. With `--stream-socket path`, the viewer reconnects when its local source returns.

### In a browser

A running DSO serves its own panel as a web app: at `https://rigol.local/` on the instrument, which announces that name over mDNS, and at `https://<address>:8443/` on a desktop. Plain `http://` addresses (port 80, 8080 on a desktop) lead there. The certificate is the machine's own, so a browser asks once whether to go on; the answer holds until the address or name changes, or for a year. The secure page is what lets browsers use WebGPU and worker threads, and Safari run it at full speed. `/cert.der` on the plain address is the certificate, for a system that is to trust it. The address is in the startup log and, with a QR code, under System › Remote. While the name cannot be announced, as when another program holds the mDNS port, the page shows the numeric address instead. `--web-tls-port N` or `MAKEPAD_DSO_WEB_TLS_PORT` chooses another HTTPS port, and 0 serves the page over plain HTTP instead. `--web-port N` or `MAKEPAD_DSO_WEB_PORT` chooses the plain port, and 0 for it alone turns both off. Anyone who can reach that port sees the waveforms and can change the settings, as with the LAN stream. A DSO that only views another one's stream serves nothing: open the page of the one attached to the instrument.

From another network, tap **Show Link** on the same page and scan the code. The link admits one browser, which then talks to the instrument directly over an encrypted WebRTC connection. A link nobody used ends after ten minutes. **End Link** ends it at once.

A DSO run from a source checkout builds the web app when a browser first asks for it, and again after an edit. An instrument serves the one its release contains:

```sh
dso-web-client --out web-clients
dho900-img pack … --web-client web-clients
```

The acquisition service owns the FPGA, ADC and calibration data. This app talks to the installed OOS process over its published SCPI interface and decodes the documented front-panel UART frames. The OOS source references for this integration are the [v0.1.14 command set](https://github.com/dekajoule/oos/blob/v0.1.14/docs/scpi.md) and [DHO front-panel protocol](https://github.com/dekajoule/oos/blob/v0.1.14/docs/protocols/frontpanel.md).


### X–Y and math

Open an analog input tab in Settings and tap **X–Y · Math**. X and Y default to CH1 and CH2. The two selectors in **View tools** edit only the open tab's plot. Selecting the opposite input swaps the axes. Enable each required physical input with its own switch.

Each graticule uses the selected X and Y inputs’ volts/div and offsets. A line joins consecutive paired voltages from the same acquired record. The viewer accepts matching sample counts, time increments and origins. On supported OOS companions it requests a bounded page of raw samples when the normal display record contains only independent minima and maxima. The panel reports unavailable data while waiting for a usable pair. A streamed viewer can request this metadata and raw data with `dso-stream --phase` or `--phase-logic`.

Use `mod.dso.phase_inputs(3, 1, 2)` and `mod.dso.channel_render_mode(3, "xy")` to configure the CH3 pane from Splash. Its readback is `status().channels.ch3.phase_x` and `.phase_y`. The scrolling FFT picker is named **Spectrogram**. It accepts `spectrogram`, `spectrum_scroll` and `fft_scroll` as mode inputs.


**Math trace** in **View tools** shows `A op B` over time in the same pane, where A and B are the X and Y inputs: `A − B`, `A + B`, `A × B`, `A / B`, `|A − B|`, `dA/dt` or `∫A dt`. **B delay** shifts B in steps down to parts of a sample, and **Zero** takes the shift out. The scale and readings carry the unit of the result. From Splash: `mod.dso.math(1, "sub", 2e-7)`.

### Prefilters and probe types

The **prefilter** card in **View tools** cleans one channel's records before they are drawn and measured: a 50 or 60 Hz notch, low-pass, high-pass, band-pass, boxcar or median, with its corner or length. The filter in use is named in the channel's label and beside **Analog input**. It never changes the instrument, and bus decoding, the recorder and the RAW tools keep the unfiltered samples.

**Probe → More** has the other voltage ratios, current probes and differential probes. A current probe makes its channel read in amperes. Filters, math and probe types belong to the screen they are set on; the instrument and other viewers keep their own.

### Bus measurements and displays

**LA → Bus decode** shows a captured record as **Events**, **Measurements** or **Display Emu**. The measurements are the clock or bit rate, pulse widths, load, frames, acknowledges and errors. **Auto-Detect** in **Display Emu** names the display the traffic is for, and **Apply** draws its screen: SSD1306, SH1106, ST7789, ST7735, ILI9341, HD44780, MAX7219, APA102 and WS2812. An OLED or TFT on SPI needs its D/C line as an input. **Live** follows each new acquisition.

### Analog input settings

In Settings, open a CH tab and choose the probe ratio and bandwidth. The tab may remain off while you configure it. Each row displays the instrument's confirmed setting. Tapping the tab that is already open, or its switch, turns the input on or off. A tap on another tab only opens it. For automated controls, `mod.dso.channel_probe(3, 10)` selects a 10× probe on CH3 and `mod.dso.channel_bandwidth(3, "20M")` selects its 20 MHz input filter. Read back `status().channels.ch3.probe_ratio` and `.bandwidth`. Use a local stream socket, `dso-stream --settings` or `dso-stream --all` for remote readbacks.

**Where is voltage measured?** Match the 1× or 10× setting to the physical probe switch. The reported V/div and offset use volts at the probe tip. A 10× probe presents one tenth of the tip voltage at the scope connector. For example, 100 mV at the connector represents 1 V at the tip.

**What does bandwidth change?** 20 MHz selects an analog low-pass filter. Full selects the input's full bandwidth and reads back as `OFF` on OOS. Auto allows OOS to choose its filter from the sample rate. An externally selected filter such as 100 MHz appears by its measured setting in the label.


### Frequency, period and positive duty

Open a channel tab in Settings and tap **Measurements**. The three large readings belong to that input. Tap **← CH1** at the top left, or the channel's tab, to return to its controls. The page also shows DC voltage, peak-to-peak voltage, the measured time span, and the number of complete cycles.

The readings use the current acquisition's calibrated display samples, or a time-indexed RAW page when OOS displays min/max envelopes. The analysis uses up to 32,768 contiguous points, measures interpolated 50% crossings with 30%/70% hysteresis, and requires at least two consistent rising–falling–rising cycles. Positive duty is the fraction of those complete periods above the midpoint. A dash indicates a clipped, insufficiently resolved, nonperiodic or unavailable signal. OOS computes its own scalar measurements asynchronously and may retain a previous RAW result. Measuring this record keeps the three readings synchronized with the displayed acquisition. [OOS measurement worker](https://github.com/dekajoule/oos/blob/v0.1.14/ui/src/ui/records.rs)

In Splash, read `status().channels.ch1.frequency_hz`, `.period_seconds` and `.positive_duty_percent`. The same channel object supplies `.timing_source` (`timed_display` or `timed_raw`), `.timing_aperture_seconds` (first-to-last sample), and `.timing_cycles`. These fields are nil when timing is unavailable. Remote viewers receive the underlying calibrated samples over a negotiated local socket or through `dso-stream --analysis`.

### Moving between Settings pages

Swipe left inside the Settings body to visit Views, CH1, CH2, CH3, CH4, LA, USB, Trigger and System. A page below a tab has one key back, always at the top left. Swipe right to go back. The header stays fixed and its tabs remain tappable. Vertical drags scroll the current page. A horizontal swipe that begins on a setting cancels its button press and leaves the acquisition and mode dial unchanged. The first and last pages stop at their edges. Restore defaults displays a separate confirmation body with Cancel and Restore.
