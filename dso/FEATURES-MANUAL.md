# DHO924S manual feature inventory

The review notes and screenshots named in this file are internal records and are not part of this repository.

This inventory follows the **Rigol DHO900 User Guide, UGA37103-1110**, for vendor software 00.01.03. The guide uses the four-channel DHO924S for its examples. The DHO924S and DHO924 are 250 MHz models. The DHO914S and DHO914 are 125 MHz models. The two S models include the generator and Bode functions. Each chapter link opens the first relevant PDF page. Page numbers in the text are the printed numbers. [Official guide][guide] · [Rigol DHO900 downloads][product]

**Existing** means a user-facing Makepad operation or readout has a source path in the inspected working tree. **Partial** identifies exactly which part exists. **Open** means no matching Makepad operation was found. **Accessory** means the measurement additionally requires external equipment. **Host-dependent** identifies operations supplied by the host OS, vendor software or network. **Physical** covers fixed instrument capabilities and instructions. Status reflects source inspection, with no implied measurement of bandwidth, accuracy or update rate. The source baseline was a tree with working-tree changes on 22 November 2026.

The [bench checklist](MANUAL-TODO.md) gives the implementation workers individually named acceptance boxes, including all 41 automatic measurements, with separate physical and accessory checks.

The acquisition and UI entry points are [hardware commands and calibrated records](src/capture.rs), [per-input options](src/input_options.rs), [native scripting and panel actions](src/splash_api.rs), [app state](src/main.rs), [settings](src/instrument.splash) and [physical key decoder](src/panel.rs). The grade applies to a feature through Makepad. Vendor firmware, a raw SCPI command, a similar-looking visualization or a physical connector alone does not establish that grade.

## 1–4. Safety, product, model conventions and first use

| Guide | Status | What to track |
|---|---|---|
| [§§1.1–1.7, pp. 1–7][c1] | Physical | Electrical and grounding precautions, safety markings, measurement categories, cooling clearances, indoor operating and storage environments, cleaning, end-of-life and recycling. The operator uses the manufacturer's limits for the probe and instrument. |
| [Ch. 2, p. 8][c2] | Physical / Partial | The product summary includes 12-bit conversion, up to 1.25 GSa/s, 50 Mpts, up to one million waveforms/s in UltraAcquire, 200 µV/div–10 V/div sensitivity, 256 intensity levels and a 7-inch 1024 × 600 touchscreen. Makepad reads calibrated data, ADC rate and distinct hardware frame counters. Maximum capture specifications belong to their specified acquisition modes. |
| [Ch. 3, pp. 9–10][c3] | Reference | Model matrix, supported guide software, key/menu/connector notation and knob labels. Distinguish the two multipurpose knobs from timebase, position, trigger and vertical knobs when checking physical control behavior. |
| [§§4.1–4.3.7, pp. 11–18][c4] | Physical / Accessory | Inspect package, unit and accessories, check dimensions, fit legs, connect power and protective ground, power on, choose language, attach passive analog or optional digital probe, verify the compensation output, and adjust the probe using the square-wave shape. Language selection remains open in Makepad. |
| [§4.4.1, pp. 19–24][front] | Partial | Physical surface includes touch lock, power, Measure, Cursor, channel keys, two multifunction knobs, run/stop, single, autoset, clear, default, quick, trigger mode/menu/slope/force/level, horizontal scale/position/menu, navigate/play/step, vertical scale/position, Math, Ref and LA. Makepad handles channel selection and grouping, scale/position, edge controls, run, single, autoset, clear, confirmed default, PNG capture, touch lock, settings, presets, digital view and retained records. Vendor function menu and configurable flex-knob priorities are separate work. [Panel mapping](src/splash_api.rs) |
| [§§4.4.1–4.4.3, pp. 19–29][front] | Physical / Host-dependent / Partial | Analog BNCs, probe-compensation signal/ground, front USB host and logic connector. Rear AUX OUT, AFG OUT (S), LAN, USB device, HDMI, power, ground and lock points, and 100 × 100 mm mounting holes. App shows actual traces, run/trigger state, channel scales, timebase and controls. Stock notification area, complete toolbar, measurement/result sidebar and OS functions have individual entries below. |
| [§§4.5.1–4.8, pp. 29–37][gestures] | Partial / Physical | Tap and drag have native actions including focus, scrolling and pane-preset swipes. Track two-finger horizontal/vertical scaling, stock numeric keypad with exponent/unit confirmation, English/Chinese text keyboard, direct external text input and context help separately. Security cable and lock slot are physical. |

## 5–7. Inputs, timebase and acquisition

| Guide | Status | What to track |
|---|---|---|
| [§§5.1–5.4, pp. 38–42][c5] | Existing / Partial | CH1–CH4 enable, disable, focus, calibrated V/div, offset including zero, and DC/AC/ground coupling have typed controls and readback. The guide also specifies fine versus coarse scaling, knob presses and pinch scaling. UI and physical knob equivalence varies by action. |
| [§§5.5–5.8, pp. 42–46][vopt] | Existing / Partial / Physical | Per-channel bandwidth selection and readback include full and 20 MHz. Probe attenuation has a numeric control, readback and shortcuts. The passive probe switch must match the scale and the input impedance is fixed at 1 MΩ. The guide specifies passive-probe ratios from 0.001× to 50,000×. Channel inversion remains open. [Input options](src/input_options.rs) |
| [§§5.9–5.12, pp. 46–48][vunit] | Open | Amplitude units V, A, W or U and corresponding downstream units, bias calibration/zero separate from visual offset, channel deskew, enable/disable a label, preset names, and custom label editing. The acquisition path explicitly checks voltage units. |
| [§§6.1–6.3, pp. 49–52][c6] | Existing / Partial | Main time/div, signed horizontal position and reset are implemented. Full memory pins the complete calibrated RAW aperture from the direct companion. Dragging the main waveform follows the finger and the overview jumps across the acquisition. A streaming viewer inspects its received page. The local 4× display shortcut also remains available. A hardware delayed sweep with simultaneously displayed main/zoom timebases and independent range and position remains open. |
| [§7.1, pp. 53–55][c7] | Partial | Regular acquisitions are displayed. Explicit normal, average (power-of-two count 2–65,536) and peak-detect acquisition selection is open. Vendor UltraAcquire fills trigger segments, sets frame limit/timeout and presents adjacent, overlay, waterfall, perspective or mosaic views. Makepad's stack and surface display observed records. They provide no hardware segment-count or dead-time guarantee. |
| [§§7.2–7.4, pp. 55–58][sampling] | Partial / Physical | Real-time sampling, run/stop, actual ADC rate, exported sample spacing and record length are available. Manual rate ceilings are 1.25 GSa/s with one analog input, 625 MSa/s with two and 312.5 MSa/s with three or four. Open controls include auto/fixed memory. Maximum depth is 50/25/10 Mpts for one/two/three-to-four inputs. Averaging lowers those maxima to 10/1/1 Mpts. Display transfer length and acquisition memory depth are different quantities. |
| [§§7.5–7.7, pp. 58–61][xy] | Partial | Track left/center/right/trigger/user horizontal expansion reference, user-defined position, and automatic/off slow roll. The Phase pane has independent X/Y sources and can use positively identified chronological samples or aligned RAW pages. Open items include external Z blanking and dedicated X–Y cursors. The guide describes reading phase with the Lissajous intercept method. [Phase renderer](src/phase_plot.rs) |

## 8. Trigger system

| Guide | Status | What to track |
|---|---|---|
| [§§8.1–8.3, pp. 62–64][c8] | Existing / Partial / Accessory | CH1–CH4 source, numeric level, Auto, Normal, Single and Force exist. The 50% action needs the trigger-source waveform and uses its measured min/max midpoint. The companion also supports Free Run. Trigger readback can describe a digital source. Selecting D0–D15 as the trigger source from Makepad remains open and the digital inputs need the PLA2216. |
| [§§8.4–8.6, pp. 65–66][trigcommon] | Existing / reference signal pending | Trigger → Signal path selects DC, AC, HF reject or LF reject for Edge, sets hardware comparator noise rejection, and adjusts holdoff through ten seconds. Each control shows instrument-reported values on the panel and desktop. Native control review |
| [§8.7.1, pp. 67–68][edge] | Existing | Source, threshold and rising/falling/either edge, slope key and readback. [Trigger commands](src/capture.rs) |
| [§§8.7.2–8.7.3, pp. 68–73][pulse] | Partial | Pulse polarity, width conditions and limits have touch/Splash controls and readback. Panel review.  Pulse width by positive/negative polarity and width comparison or interval. Slope by direction and transition time between two thresholds, including independent or coupled level adjustments. Slope uses two ordered voltage rails and a lower/upper time interval. Threshold and interval review. |
| [§§8.7.4–8.7.6, pp. 74–81][video] | Partial | Family selection and instrument readback are available. Panel review.  Video standard NTSC, PAL or SECAM, polarity and line/field synchronization. Pattern over eligible inputs with low, high, don't-care and a qualifying edge. Duration combines the logic pattern with a time comparison/window. Video has PAL/NTSC, all lines, selected line, odd/even field and all fields. Pattern and duration expose four analog states and calibrated thresholds. The DHO read back the programmed values. Pattern edge placement and duration qualification need a known signal. Multi-input review. SECAM and selectable video polarity are pending. Hardware and fixture readback. |
| [§§8.7.7–8.7.9, pp. 82–88][timeout] | Partial | Timeout duration and runt thresholds, polarity and qualification are adjustable. Physical qualification needs a reference signal. Panel review.  Timeout after a chosen edge and idle duration. Runt pulse by polarity, two rails and width qualification. Window crossing by rising/falling/either, entry, exit or timed condition, and upper/lower levels. Window entry, exit, inside-duration limits and both voltage rails have controls. Readback and fixture review. |
| [§§8.7.10–8.7.12, pp. 89–96][delaytrig] | Partial | Family selection and instrument readback are available. Panel review.  Delay between selected A/B sources and edges with a timing condition. Setup, hold, or both relative to data state and clock edge. Nth edge after an idle period with direction, idle time and count. Delay offers A/B sources, levels and edges. Setup/hold offers data and clock sources, separate levels, a clock edge and both times. The DHO returned CH3 falling, 50 µs setup and 20 µs hold. Signal placement remains open. Multi-input review. Nth edge has a confirmed edge count and idle interval. Review. |
| [§§8.7.13–8.7.15, pp. 96–105][serialtrig] | Open | RS232 start, framing/parity error or data match, polarity, baud, bits, stop and parity. I²C start/restart/stop/missing ACK, address, data or both, address width and read/write. SPI clock/data and CS or timeout framing, sampling edge, bit count and data pattern. Each input's threshold matters when sourced from analog. |
| [§§8.7.16–8.7.17, pp. 106–111][cantrig] | Open | CAN high/low, TX/RX or differential signal, baud and sample point. Match frame start/end, remote ID, overload, ID, data, ID+data or stuffing/ACK/check/format/other frame errors. LIN version, baud, sample position and conditions for sync, identifier, data, ID+data, sleep/wakeup or error. |
| [§8.8, p. 112][aux] | Open / Physical | Select trigger output on the rear AUX connector and observe pulse rate externally. The same connector can carry pass/fail output (§17.4). |

## 9–11. Math, measurements, DVM and counter

| Guide | Status | What to track |
|---|---|---|
| [§§9.1–9.2, pp. 113–121][c9] | Open | Four independent math slots, A/B source assignment, add/subtract/multiply/divide, integral with input offset, derivative with smoothing, square root, Lg, natural logarithm, exponential, absolute value and AX+B. The English guide describes Lg as a base-10 exponential on p. 117. Confirm its actual transfer function before implementing the operator. Track enable, scale/offset, auto-fit, invert, range main/zoom, expansion about ground/center, labels and grid. |
| [§9.3, pp. 121–126][fft] | Partial | Per-input Hann FFT, single-sided sinusoidal dBV RMS calibration, peak frequency/level, resolution, bin spacing and Nyquist, plus spectrum and history renderers. Up to three separated peaks, their measured list and a per-channel marker switch exist for positively timed RAW or chronological display samples. Legacy/unknown and min/max display sources are identified at the plot, with no certified peak list. Manual options include span/center or start/end, vertical scale/offset, logarithmic dBm/dBV or linear Vrms, rectangular, Blackman–Harris, Hann, Hamming, flat-top and triangular windows, auto-fit, grid, grade and labels. Peak search specifies 1–15 peaks, threshold, excursion, ordering by amplitude/frequency and CSV export. Count, threshold, excursion, sorting, export and selectable windows remain open. [Peak selection](src/spectrum_peaks.rs) [Numerical worker](src/spectrum.rs) · [Spectrum display](src/spectrum_plot.rs) |
| [§§9.4–9.5, pp. 126–133][mathlogic] | Open | Boolean AND, OR, XOR and NOT on thresholded channels, source configuration, individual thresholds, sensitivity, logic size/offset. Digital filtering with low-pass, high-pass, band-pass or band-stop, source and cutoff/corner frequencies, and settings for the result trace. |
| [§10.1, pp. 134–135][c10] | Partial | Auto requests a real hardware autoset. Track the vendor's post-autoset two-period, multi-period, rise and fall views and restore-previous action. Autoset configuration options are in §24.5. |
| [§§10.2.1(1)–10.2.1(3), pp. 135–140][measuretime] | Partial | Frequency, period and positive duty have a timed-sample implementation verified at 8 kHz, 125 µs and 25% duty. DC, unknown timing and display envelopes suppress the result. Open measurements include rise/fall time, positive/negative width, negative duty, and time of min/max. Counts include positive/negative pulses and rising/falling edges. Delay and phase each have four combinations of rising/falling edge across source A/B. |
| [§§10.2.1(4)–10.2.1(5), pp. 140–142][measurevolts] | Partial | Min, max, peak-to-peak (max minus min), sample mean and RMS exist for an exported voltage record. The channel settings sheet shows peak-to-peak. Additional items include top/base, amplitude, three threshold voltages, overshoot, preshoot, cycle RMS, AC RMS with DC removed, rising/falling slew rate, area and cycle area. Min/max of display bins, a cycle estimate and hardware DC mean have different meanings. [Frame fields and decoding](src/capture.rs) · [Peak-to-peak display](src/main.rs) |
| [§§10.2.2–10.2.4, pp. 142–148][measureset] | Open | Add up to 14 named results (the guide defines 41 measurement parameters) or all measurements per source, classify by parameter type, choose A/B where appropriate, show/hide results and remove one/all. Per-channel percentage gates and rolling current/extrema/mean/population deviation/count/reset are implemented. Fixture results. Track result histogram, indicator cursors, per-source upper/mid/lower percentages or absolute thresholds, main/zoom gate, auto or manual top/base estimation with histogram or extrema, and statistics with current/extrema/mean/deviation/count and reset. |
| [§§10.3–10.3.3, pp. 148–156][cursors] | Partial | Manual horizontal/vertical cursor pairs with differences and reciprocal time exist. Track linked motion preserving separation, source-specific tracking, independent A/B sources, coordinate and readout units for time, math and FFT, X/Y amplitudes on a phase graph, and removal. [Cursor drawing and readout](src/cursor_plot.rs) |
| [§§11.1–11.1.2, pp. 157–159][c11] | Partial | Per-channel DC meter, coupling-aware instrument DC value and retained trend. Manual adds AC RMS and AC+DC RMS DVM selections, displayed three-second extrema, upper/lower limits, in/out alarms, beeper, and result removal. An RMS value in the regular frame summary has its own acquisition aperture. [Meter history](src/meter_history.rs) · [Meter pane](src/meter_plot.rs) |
| [§§11.2–11.2.3, pp. 159–161][counter] | Open / Accessory for digital sources | Hardware counter frequency, period and edge totalizer, analog/digital source, 3–6 readout resolution, gate-time tradeoff, statistics enable/reset, clear count and remove. The FFT's strongest bin is a spectral measurement. |

## 12–18. Digital inputs, analysis, generation and decoding

| Guide | Status | What to track |
|---|---|---|
| [§§12.1–12.3, pp. 162–164][c12] | Existing / Accessory | LA master enable, D0–D15 individual enable, separate thresholds for D0–D7 and D8–D15, probe presence when reported by the companion, and timestamped bit lanes. The base DHO924S includes the digital inputs. The PLA2216 is a separate probe and is required to measure external logic. Both direct and negotiated stream paths carry real digital samples. [Acquisition](src/logic_capture.rs) · [Stream](src/logic_stream.rs) · [Renderer](src/logic_plot.rs) |
| [§§12.4–12.7, pp. 164–165][digitaldisplay] | Open / Accessory | Small/medium/large lane size, ascending/descending or user ordering, logic probe calibration, per-line label on/off, preset names and custom strings. |
| [§§13.1–13.8, pp. 166–170][c13] | Implemented (software RAW) | Gate CH1–CH4 in calibrated time and voltage, switch 64 bins between time and voltage, size the display, pause, clear or accumulate distinct observed pages. Results include hits, peak count, extrema, span, mean, population deviation, modal bin, bin width and the exact single-record median. Accumulated medians report the median bin. The enlarged display can fit the gate in time and volts while retaining the recorded calibration. Waveform distribution review |
| [§§14.1.1–14.1.6, pp. 171–175][c14] | Partial / Physical, S models | System and Splash control output, frequency, Vpp, offset, square/pulse duty and ramp symmetry, with instrument readback. The physical output remained off. Initial phase, arbitrary waveform import and loopback are pending. Generator review. Generator enable/output, sine/square/ramp/noise/DC/arbitrary waveforms. Controls depend on shape and include frequency, amplitude, DC offset, initial phase, square-wave duty and ramp symmetry. Track built-in and user arbitrary sources, 8,192-point CSV load, amplitude/frequency header checks and waveform selection. AFG is an output connector. |
| [§§14.2.1–14.2.3, pp. 175–179][modulation] | Open / Physical, S models | AM depth, FM frequency deviation and PM phase deviation. Each has modulation rate, enable and a modulation shape (sine, square, triangle, rising/falling ramp or noise). |
| [§§15.1.1–15.1.8, pp. 180–184][c15] | Partial / Physical, S models | Independent excitation and response inputs produce record-identified gain and phase from stable sine tones. Automatic drive and the physical filter remain open. Fixture review. Bode uses AFG excitation and two measured analog channels at device input/output. Enable, run/stop, source assignment, linear/log sweep, filter on/off, connection diagram, magnitude/phase curves, sampled result table and gain/phase margins. |
| [§§15.2–15.4, pp. 184–186][bodecontrol] | Partial / Physical, S models | Point selection and CSV export preserve measured frequency, gain, phase and both input apertures. Review. Cursor for frequency, gain and phase, start/stop frequency, points per decade and fixed or frequency-dependent excitation. Save results as CSV/HTML and load CSV into curve/table views. |
| [§§16.1–16.4, pp. 187–190][c16] | Partial | Ten session slots store, recall, show, hide and clear a calibrated capture. Operators can label and recolor a slot, adjust its gain and offset, restore its alignment and subtract its original samples over the common time interval. Native reference review Export REF, BIN or CSV and import REF. Available display history serves a different purpose from a named reference. |
| [§§17.1–17.6, pp. 191–195][c17] | Partial | Software post-capture tests implement source selection, X/Y mask tolerances, drawn exclusion zones, start/stop, counts, reset and bounded failure review. Open hardware and file options include PF file save/load and AUX event selection, polarity and pulse duration. Error actions include stop, beep and screenshot. Start/stop, display failed/passed/total frames and reset statistics. |
| [§§18.1.1–18.1.4, pp. 196–201][c18] | Open / Accessory for digital inputs | Four independent decoder slots. Parallel decode clock or no clock, clock source/threshold and rising/falling/both, fixed or custom bus assignment/width/thresholds, data polarity and bit order, display format/label, time-tagged event table and stopped-record export. |
| [§§18.2.1–18.2.4, pp. 201–205][rsdecode] | Partial | The bus inspector accepts one analog or pod RX input, baud, idle polarity, 5–8 data bits sent LSB first, even/odd/no parity and one or two stop bits. Timed rows and CSV retain the received byte alongside parity and framing errors. Independent TX/RX, MSB-first and additional formats remain open. Bus inspection review |
| [§§18.3.1–18.3.3, pp. 206–209][i2cdecode] | Partial | Select SDA/SCL on the pod or on two time-aligned analog channels with a shared threshold. The searchable table and CSV retain Start, repeated Start, Stop, the raw address byte, read/write direction, data, ACK and NACK. Separate analog thresholds, 10-bit address interpretation, display formats and label options remain open. Bus inspection review |
| [§§18.4.1–18.4.4, pp. 209–213][spidecode] | Partial | Select MOSI, clock and CS, SPI mode 0–3 and active-high/low select. The inspector decodes 8-bit MSB-first words, marks truncated words and exports their timestamps. Independent MISO, variable width/order, per-input thresholds and timeout framing remain open. Bus inspection review |
| [§§18.5.1–18.5.3, pp. 213–216][lindecode] | Open | LIN source/threshold, baud, protocol version and parity, decoded frame ID, data, checksum/error, labels/format and event export. |
| [§§18.6.1–18.6.3, pp. 216–219][candecode] | Open | CAN physical signal or transceiver source, threshold, baud, sample point, frame ID, DLC, payload, CRC, ACK and error/remote indications. Across eligible decoders track bus enable, copy compatible trigger settings, hex/decimal/binary/ASCII where supported, label/line position, event table and CSV. A trigger for a bus and a decoded bus display are independently testable. |

## 19–22. Windows, records, search and display

| Guide | Status | What to track |
|---|---|---|
| [Ch. 19, pp. 220–221][c19] | Partial | Makepad has independent channel presets, rows/columns/grid, explicit channel grouping, pane focus/swipe and waveform, phase, FFT and meter views. Track vendor diagram-window add/close/reopen for waveform/X–Y/math and independent Measure, All Measure and Decode result tables. [Pane composition](src/plot.rs) · [Settings](src/instrument.splash) |
| [§§20.1–20.3, pp. 222–226][c20] | Partial | Makepad retains complete real acquisitions grouped by hardware record ID, bounded to 128 records and 8 MiB. The operator can select a record, step either way and return to live data. Open vendor recording controls include target/max frames, spacing, completion beep, progress, start/suspend, start/end playback range, once/repeat, direction, 1 ms–1 s playback interval, first/last and minimized controls. [Record navigator](src/record_history.rs) |
| [§§21.1–21.2, pp. 227–232][c21] | Partial | Search a frozen calibrated input for rising/falling/either edges or positive/negative pulse widths, select table rows and jump to first/last/adjacent hits. Compatible analog edge criteria copy in both directions and event CSV export passed native fixtures. Copy requires a confirmed active Edge family and cancels if it changes before readback. Automatic time navigation and UltraAcquire segment playback remain open. Criteria and marks Analog event search |
| [§§22.1–22.4, pp. 233–234][c22] | Partial | The guide specifies Vector display on this model. Makepad also offers an unconnected timed-sample display in Trace, Phosphor and frozen RAW. Sample dots The analog view supports connected vectors, 1–100% trace intensity and a full/half/no graticule with 0–100% brightness. Phosphor supports minimum, 100/200/500 ms, 1/2/5/10 s, infinite and the original automatic decay. Persistence review Pixel verification Makepad assigns the intensity dial to pane presets. [Waveform display](src/plot.rs) |
| [§§22.5–22.8, pp. 234–235][displaymore] | Partial | The settings sheet supports 0–100% transparency and manual analog cursors support 0–100% brightness. Show Scale switches the analog axis labels independently of the acquisition header and cursor readouts. When stopped, the phosphor pane can hold accumulated exposures or show the latest capture. Color grade maps the observed fraction of records with a timed sample in each two-point cell. Direct RAW and explicitly timed display pages are supported. Ground truth and physical stream Screen and STOP verification |

## 23–27. Files, utilities, remote operation and appendices

| Guide | Status | What to track |
|---|---|---|
| [§§23.1–23.2.1, pp. 236–238][c23] | Partial | Native Quick PNG screenshot exists. Stock save/load/upgrade tabs, image types PNG/BMP/JPEG, color/grayscale, invert, header, filename, target path, and overwrite policy remain separate items. Here the guide's storage “overlay” means overwrite. |
| [§§23.2.2–23.2.4, pp. 238–244][wavefile] | Open | Save all enabled channels from screen as BIN/CSV or from acquisition memory as BIN/CSV/WFM. Save setup as STP. Vendor BIN includes file identification/size/count, channel waveform headers, dimensions/timebase/origins/units/model/time, plus typed buffers for float samples, min/max envelopes or digital bytes. Native DSO stream formats carry data independently of vendor file compatibility. [Native stream](src/stream.rs) |
| [§§23.3–23.4, pp. 244–246][load] | Open / Host-dependent | Load vendor STP settings from internal disk, USB or network share. Vendor system firmware can be updated from local media or online. Makepad's trusted SCPI/Splash startup profiles and boot/release tools are separate facilities. [Profile handling](src/startup.rs) |
| [§§23.5–23.6, pp. 246–252][disk] | Open / Host-dependent / Accessory for USB media | Select internal, external or shared disk, create folders, select one/multiple files, cut/copy/paste/delete/rename and securely clear internal storage. SMB share setup includes preparing the shared folder, server/share and credentials, mounting it and saving/loading files through the file browser. |
| [§24.1, pp. 253–255][c24] | Partial / Host-dependent | Makepad can report Ethernet IP, discover a companion with Bonjour and connect to SCPI. Vendor UI also shows network state, MAC and VISA address, configures DHCP, Auto IP or static IP, subnet/gateway/DNS, mDNS host name and apply. [Discovery](src/discovery.rs) · [Connection choices](src/connection.rs) |
| [§§24.2–24.4, pp. 255–258][utilitybase] | Partial / Host-dependent | Track language, load last/default at startup, power-on policy, beeper, AUX trigger/pass-fail, input lock, center/ground expansion, timebase press fine/zoom, identity/version including Android, launcher and web components, and OSS notices. Touch lock, zoom shortcut and saved startup view exist. Full instrument input lock and touch-only lock are separate controls. |
| [§§24.5–24.7, pp. 258–259][utilitycal] | Open | Autoset policy for peak-to-peak priority, examination of live/all inputs, channel overlay and retaining coupling. Hardware self-calibration start/cancel/result and option entitlement list. Ordinary zero/offset and default setup do not perform self-calibration. |
| [§§24.8–24.9, pp. 259–262][quick] | Partial | Quick key saves a PNG. The programmable action also covers image preferences, save waveform/setup, all measurements by channel, reset measurement/pass-fail stats, waveform recording or a grouped save. Key, touch, screen/pixel and board self-tests are open. |
| [Ch. 25 and §§25.1–25.2, pp. 263–265][c25] | Partial / Host-dependent | Native Mac viewer can browse for the matching OOS companion and verify identification, or use an explicit LAN endpoint. Scope acquisition via SCPI, viewer streaming and typed control/scripting have project entry points. Track USB device/USBTMC via VISA, Ultra Sigma PC discovery/interaction and vendor browser Web Control as host/vendor facilities. [Native endpoints](src/connection.rs) · [Remote viewer](src/remote_capture.rs) · [Scripting](src/splash_api.rs) |
| [Ch. 26, p. 266][c26] | Physical / Host-dependent | Troubleshooting covers black screen after power-on, missing waveform (including probe-compensation cross-check), unrecognized USB storage and failed touch input. These are service paths and include escalation to the manufacturer. |
| [§§27.1–27.2, pp. 267–268][c27] | Physical / Accessory | Four models listed. DHO924S kit specifies its regional power adapter, banana ground lead and four 350 MHz PVP2350 probes. The 125 MHz models use PVP3150 probes. PLA2216 is the recommended optional 16-channel logic probe. Warranty terms and service contact are manufacturer responsibilities. |
| [§27.3, pp. 268–278][defaults] | Partial | Confirmed default setup sends the OOS reset operation. For factory parity, test the published defaults for horizontal/acquisition/vertical/trigger, display, measurement and cursors, counter/DVM, storage/system/Quick, pass/fail, recording/playback, math/FFT/logic/filters, reference, decoders, LA, AFG and Bode individually. Examples include CH1 only, edge/Auto/CH1/rising, 50 mV/div, 2 µs/div and generator output off. OOS reset and Makepad's own startup preset have separate ownership. |

### Source and navigation notes

The official PDF used for this review has SHA-256 `cd9ab9c86c4a2627b3dd3024bf0f6cbd4ab93847ce93ad6295180072f7802505`. The guide's preliminary contents, figures and tables occupy the first sixteen PDF pages. Printed page 1 starts on PDF page 17. A history pane, trace renderer or accessible pin is insufficient evidence for hardware timing, output or protocol parity. Use each linked chapter to check source choices, measurement aperture, thresholds, incompatible modes and file representation when accepting an implementation.

<details>
<summary>Direct links to all 241 numbered entries in the official contents</summary>

Each entry gives the manual section and its printed starting page. The [contents][contents], [figure index][figures] and [table index][tables] also open in the official PDF.

| Chapter | Section and printed page |
|---|---|
| 1 | [1 Work safely at the bench (p. 1)][mp17] · [1.1 Connections and servicing (p. 1)][mp17] · [1.2 Hazard markings (p. 3)][mp19] · [1.3 Installation category (p. 3)][mp19] · [1.4 Cooling clearance (p. 4)][mp20] · [1.5 Operating environment (p. 4)][mp20] · [1.6 Cleaning (p. 6)][mp22] · [1.7 Recycling (p. 6)][mp22] |
| 2 | [2 Identify the instrument's capabilities (p. 8)][mp24] |
| 3 | [3 Read model and control notation (p. 9)][mp25] |
| 4 | [4 Bring up the scope (p. 11)][mp27] · [4.1 Inspect the delivery (p. 11)][mp27] · [4.2 Check dimensions (p. 11)][mp27] · [4.3 Prepare for first use (p. 12)][mp28] · [4.3.1 Set the feet (p. 12)][mp28] · [4.3.2 Connect power (p. 13)][mp29] · [4.3.3 Check startup (p. 13)][mp29] · [4.3.4 Choose language (p. 14)][mp30] · [4.3.5 Connect probes (p. 14)][mp30] · [4.3.6 Test against the reference (p. 16)][mp32] · [4.3.7 Compensate the passive probe (p. 18)][mp34] · [4.4 Find an instrument control (p. 18)][mp34] · [4.4.1 Front-panel keys (p. 19)][mp35] · [4.4.2 Rear connectors (p. 25)][mp41] · [4.4.3 On-screen readouts (p. 27)][mp43] · [4.5 Use touch input (p. 29)][mp45] · [4.5.1 Tap a target (p. 29)][mp45] · [4.5.2 Drag a control (p. 30)][mp46] · [4.5.3 Stretch the axes (p. 31)][mp47] · [4.6 Enter names and quantities (p. 31)][mp47] · [4.7 Secure the chassis (p. 36)][mp52] · [4.8 Find contextual help (p. 37)][mp53] |
| 5 | [5 Configure analog inputs (p. 38)][mp54] · [5.1 Enable and select inputs (p. 38)][mp54] · [5.2 Adjust volts/div (p. 39)][mp55] · [5.3 Move the zero level (p. 41)][mp57] · [5.4 Choose input coupling (p. 42)][mp58] · [5.5 Limit bandwidth (p. 42)][mp58] · [5.6 Check input impedance (p. 43)][mp59] · [5.7 Reverse polarity (p. 43)][mp59] · [5.8 Match probe attenuation (p. 44)][mp60] · [5.9 Choose engineering units (p. 46)][mp62] · [5.10 Correct input bias (p. 46)][mp62] · [5.11 Deskew channels (p. 47)][mp63] · [5.12 Name a trace (p. 47)][mp63] |
| 6 | [6 Configure the time axis (p. 49)][mp65] · [6.1 Set seconds/div (p. 49)][mp65] · [6.2 Position the trigger in time (p. 50)][mp66] · [6.3 Inspect a delayed window (p. 51)][mp67] |
| 7 | [7 Set up record acquisition (p. 53)][mp69] · [7.1 Choose acquisition behavior (p. 53)][mp69] · [7.2 Run real-time sampling (p. 55)][mp71] · [7.3 Read sample rate (p. 56)][mp72] · [7.4 Choose memory depth (p. 57)][mp73] · [7.5 Pick an expansion reference (p. 58)][mp74] · [7.6 Roll a slow signal (p. 59)][mp75] · [7.7 Plot X against Y (p. 59)][mp75] |
| 8 | [8 Qualify a trigger (p. 62)][mp78] · [8.1 Choose the signal (p. 62)][mp78] · [8.2 Place the trigger level (p. 63)][mp79] · [8.3 Select the sweep (p. 63)][mp79] · [8.4 Filter trigger input (p. 65)][mp81] · [8.5 Set holdoff (p. 65)][mp81] · [8.6 Suppress trigger noise (p. 66)][mp82] · [8.7 Select an event family (p. 66)][mp82] · [8.7.1 Match an edge (p. 67)][mp83] · [8.7.2 Qualify pulse width (p. 68)][mp84] · [8.7.3 Qualify transition time (p. 71)][mp87] · [8.7.4 Synchronize video (p. 74)][mp90] · [8.7.5 Match a bit pattern (p. 76)][mp92] · [8.7.6 Time a logic pattern (p. 79)][mp95] · [8.7.7 Detect an idle gap (p. 82)][mp98] · [8.7.8 Find a runt pulse (p. 84)][mp100] · [8.7.9 Detect window crossings (p. 87)][mp103] · [8.7.10 Compare edge separation (p. 89)][mp105] · [8.7.11 Check setup and hold (p. 91)][mp107] · [8.7.12 Count to a chosen edge (p. 94)][mp110] · [8.7.13 Qualify UART frames (p. 96)][mp112] · [8.7.14 Match I²C traffic (p. 99)][mp115] · [8.7.15 Match an SPI word (p. 103)][mp119] · [8.7.16 Match CAN frames (p. 106)][mp122] · [8.7.17 Match LIN frames (p. 109)][mp125] · [8.8 Send a trigger pulse to AUX (p. 112)][mp128] |
| 9 | [9 Transform a waveform (p. 113)][mp129] · [9.1 Combine two waveforms (p. 114)][mp130] · [9.2 Apply pointwise or calculus functions (p. 117)][mp133] · [9.3 Examine the spectrum (p. 121)][mp137] · [9.4 Combine thresholded inputs (p. 126)][mp142] · [9.5 Apply a digital filter (p. 129)][mp145] |
| 10 | [10 Measure an acquisition (p. 134)][mp150] · [10.1 Autoset on the input (p. 134)][mp150] · [10.2 Build an automatic measurement list (p. 135)][mp151] · [10.2.1 Choose the quantity (p. 135)][mp151] · [10.2.1(1) Measure interval or duty (p. 135)][mp151] · [10.2.1(2) Count pulses and transitions (p. 136)][mp152] · [10.2.1(3) Compare two edges (p. 138)][mp154] · [10.2.1(4) Measure voltage levels (p. 140)][mp156] · [10.2.1(5) Calculate slew and area (p. 141)][mp157] · [10.2.2 Add measurement results (p. 142)][mp158] · [10.2.3 Configure thresholds, gates and statistics (p. 144)][mp160] · [10.2.4 Remove measurement results (p. 147)][mp163] · [10.3 Read cursor differences (p. 148)][mp164] · [10.3.1 Position cursors directly (p. 150)][mp166] · [10.3.2 Track independent traces (p. 152)][mp168] · [10.3.3 Place cursors in phase space (p. 155)][mp171] |
| 11 | [11 Use instrument readouts (p. 157)][mp173] · [11.1 Read voltage (p. 157)][mp173] · [11.1.1 Set DVM mode and limits (p. 157)][mp173] · [11.1.2 Dismiss the DVM (p. 159)][mp175] · [11.2 Count hardware events (p. 159)][mp175] · [11.2.1 Set counter source and resolution (p. 160)][mp176] · [11.2.2 Clear counter statistics (p. 161)][mp177] · [11.2.3 Dismiss the counter (p. 161)][mp177] |
| 12 | [12 Work with logic inputs (p. 162)][mp178] · [12.1 Enable digital inputs (p. 163)][mp179] · [12.2 Address a logic lane (p. 163)][mp179] · [12.3 Set pod thresholds (p. 163)][mp179] · [12.4 Resize digital lanes (p. 164)][mp180] · [12.5 Order digital lanes (p. 164)][mp180] · [12.6 Calibrate the logic probe (p. 164)][mp180] · [12.7 Name digital signals (p. 164)][mp180] |
| 13 | [13 Inspect a distribution (p. 166)][mp182] · [13.1 Show a waveform histogram (p. 166)][mp182] · [13.2 Choose time or voltage distribution (p. 167)][mp183] · [13.3 Choose a histogram input (p. 167)][mp183] · [13.4 Size the histogram (p. 167)][mp183] · [13.5 Gate the distribution (p. 168)][mp184] · [13.6 Read bin statistics (p. 168)][mp184] · [13.7 Dismiss histogram results (p. 170)][mp186] · [13.8 Restart hit accumulation (p. 170)][mp186] |
| 14 | [14 Drive the S-model generator (p. 171)][mp187] · [14.1 Choose the output waveform (p. 171)][mp187] · [14.1.1 Generate a sine (p. 171)][mp187] · [14.1.2 Generate a square wave (p. 172)][mp188] · [14.1.3 Generate a ramp (p. 173)][mp189] · [14.1.4 Generate noise (p. 173)][mp189] · [14.1.5 Set a DC output (p. 174)][mp190] · [14.1.6 Play an arbitrary shape (p. 174)][mp190] · [14.2 Modulate a carrier (p. 175)][mp191] · [14.2.1 Modulate amplitude (p. 176)][mp192] · [14.2.2 Modulate frequency (p. 177)][mp193] · [14.2.3 Modulate phase (p. 178)][mp194] |
| 15 | [15 Sweep a transfer function (p. 180)][mp196] · [15.1 Configure the Bode test (p. 181)][mp197] · [15.1.1 Enable the sweep application (p. 181)][mp197] · [15.1.2 Run or stop the sweep (p. 181)][mp197] · [15.1.3 Choose the excitation monitor (p. 181)][mp197] · [15.1.4 Choose the response monitor (p. 182)][mp198] · [15.1.5 Set sweep spacing (p. 182)][mp198] · [15.1.6 Filter the Bode result (p. 182)][mp198] · [15.1.7 Compare curves and tables (p. 182)][mp198] · [15.1.8 Check the fixture connections (p. 184)][mp200] · [15.2 Read gain and phase at a cursor (p. 184)][mp200] · [15.3 Set frequency range and drive (p. 185)][mp201] · [15.4 Exchange sweep results (p. 185)][mp201] |
| 16 | [16 Compare a saved trace (p. 187)][mp203] · [16.1 Show a reference (p. 187)][mp203] · [16.2 Store and clear reference slots (p. 187)][mp203] · [16.3 Align and identify references (p. 188)][mp204] · [16.4 Exchange reference files (p. 189)][mp205] |
| 17 | [17 Check a waveform mask (p. 191)][mp207] · [17.1 Enable mask testing (p. 192)][mp208] · [17.2 Select the tested input (p. 192)][mp208] · [17.3 Build and retain a mask (p. 192)][mp208] · [17.4 Route outcomes and choose actions (p. 193)][mp209] · [17.5 Run the test (p. 194)][mp210] · [17.6 Review pass/fail counts (p. 194)][mp210] |
| 18 | [18 Decode a bus (p. 196)][mp212] · [18.1 Read parallel words (p. 196)][mp212] · [18.1.1 Clock the parallel bus (p. 197)][mp213] · [18.1.2 Map parallel bits (p. 198)][mp214] · [18.1.3 Format parallel words (p. 200)][mp216] · [18.1.4 Inspect parallel events (p. 200)][mp216] · [18.2 Read UART frames (p. 201)][mp217] · [18.2.1 Assign UART inputs (p. 203)][mp219] · [18.2.2 Configure the UART frame (p. 203)][mp219] · [18.2.3 Format UART results (p. 204)][mp220] · [18.2.4 Inspect UART events (p. 205)][mp221] · [18.3 Read I²C transactions (p. 206)][mp222] · [18.3.1 Assign clock and data (p. 206)][mp222] · [18.3.2 Format I²C results (p. 207)][mp223] · [18.3.3 Inspect I²C events (p. 208)][mp224] · [18.4 Read SPI words (p. 209)][mp225] · [18.4.1 Assign SPI signals (p. 210)][mp226] · [18.4.2 Choose SPI framing (p. 211)][mp227] · [18.4.3 Format SPI results (p. 212)][mp228] · [18.4.4 Inspect SPI events (p. 212)][mp228] · [18.5 Read LIN frames (p. 213)][mp229] · [18.5.1 Configure the LIN line (p. 214)][mp230] · [18.5.2 Format LIN results (p. 215)][mp231] · [18.5.3 Inspect LIN events (p. 215)][mp231] · [18.6 Read CAN frames (p. 216)][mp232] · [18.6.1 Configure the CAN input (p. 217)][mp233] · [18.6.2 Format CAN results (p. 218)][mp234] · [18.6.3 Inspect CAN events (p. 218)][mp234] |
| 19 | [19 Arrange views and result tables (p. 220)][mp236] |
| 20 | [20 Capture and play records (p. 222)][mp238] · [20.1 Control recording and playback (p. 222)][mp238] · [20.2 Set capture count and interval (p. 223)][mp239] · [20.3 Choose the replay range (p. 224)][mp240] |
| 21 | [21 Find events in a record (p. 227)][mp243] · [21.1 Search for edges and pulses (p. 227)][mp243] · [21.2 Jump through time, hits or segments (p. 229)][mp245] |
| 22 | [22 Tune the waveform display (p. 233)][mp249] · [22.1 Choose strokes or dots (p. 233)][mp249] · [22.2 Set decay duration (p. 233)][mp249] · [22.3 Adjust waveform brightness (p. 234)][mp250] · [22.4 Choose the grid pattern (p. 234)][mp250] · [22.5 Tune display brightness and transparency (p. 234)][mp250] · [22.6 Show scale labels (p. 235)][mp251] · [22.7 Grade by occurrence (p. 235)][mp251] · [22.8 Choose the stopped view (p. 235)][mp251] |
| 23 | [23 Move data in and out (p. 236)][mp252] · [23.1 Open storage operations (p. 236)][mp252] · [23.2 Choose an export (p. 236)][mp252] · [23.2.1 Save an image (p. 236)][mp252] · [23.2.2 Export samples (p. 238)][mp254] · [23.2.3 Save the setup (p. 240)][mp256] · [23.2.4 Interpret Rigol BIN records (p. 241)][mp257] · [23.3 Recall an instrument setup (p. 244)][mp260] · [23.4 Upgrade the vendor firmware (p. 245)][mp261] · [23.5 Manage files and volumes (p. 246)][mp262] · [23.6 Connect a network share (p. 248)][mp264] |
| 24 | [24 Set instrument preferences (p. 253)][mp269] · [24.1 Configure Ethernet (p. 253)][mp269] · [24.2 Choose operating preferences (p. 255)][mp271] · [24.3 Read instrument identity (p. 257)][mp273] · [24.4 Find software notices (p. 258)][mp274] · [24.5 Set autoset policy (p. 258)][mp274] · [24.6 Run self-calibration (p. 259)][mp275] · [24.7 Inspect installed options (p. 259)][mp275] · [24.8 Assign the Quick key (p. 259)][mp275] · [24.9 Test input, screen and board (p. 262)][mp278] |
| 25 | [25 Control the instrument remotely (p. 263)][mp279] · [25.1 Connect a USB host (p. 264)][mp280] · [25.2 Connect a LAN host (p. 264)][mp280] |
| 26 | [26 Diagnose bench problems (p. 266)][mp282] |
| 27 | [27 Look up instrument-specific references (p. 267)][mp283] · [27.1 Check model and kit contents (p. 267)][mp283] · [27.2 Locate warranty service (p. 267)][mp283] · [27.3 Compare factory defaults (p. 268)][mp284] |

</details>

[contents]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=3
[figures]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=10
[tables]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=16
[mp17]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=17
[mp19]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=19
[mp20]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=20
[mp22]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=22
[mp24]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=24
[mp25]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=25
[mp27]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=27
[mp28]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=28
[mp29]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=29
[mp30]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=30
[mp32]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=32
[mp34]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=34
[mp35]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=35
[mp41]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=41
[mp43]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=43
[mp45]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=45
[mp46]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=46
[mp47]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=47
[mp52]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=52
[mp53]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=53
[mp54]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=54
[mp55]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=55
[mp57]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=57
[mp58]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=58
[mp59]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=59
[mp60]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=60
[mp62]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=62
[mp63]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=63
[mp65]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=65
[mp66]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=66
[mp67]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=67
[mp69]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=69
[mp71]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=71
[mp72]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=72
[mp73]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=73
[mp74]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=74
[mp75]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=75
[mp78]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=78
[mp79]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=79
[mp81]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=81
[mp82]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=82
[mp83]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=83
[mp84]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=84
[mp87]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=87
[mp90]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=90
[mp92]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=92
[mp95]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=95
[mp98]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=98
[mp100]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=100
[mp103]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=103
[mp105]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=105
[mp107]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=107
[mp110]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=110
[mp112]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=112
[mp115]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=115
[mp119]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=119
[mp122]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=122
[mp125]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=125
[mp128]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=128
[mp129]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=129
[mp130]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=130
[mp133]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=133
[mp137]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=137
[mp142]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=142
[mp145]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=145
[mp150]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=150
[mp151]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=151
[mp152]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=152
[mp154]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=154
[mp156]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=156
[mp157]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=157
[mp158]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=158
[mp160]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=160
[mp163]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=163
[mp164]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=164
[mp166]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=166
[mp168]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=168
[mp171]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=171
[mp173]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=173
[mp175]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=175
[mp176]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=176
[mp177]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=177
[mp178]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=178
[mp179]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=179
[mp180]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=180
[mp182]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=182
[mp183]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=183
[mp184]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=184
[mp186]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=186
[mp187]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=187
[mp188]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=188
[mp189]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=189
[mp190]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=190
[mp191]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=191
[mp192]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=192
[mp193]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=193
[mp194]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=194
[mp196]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=196
[mp197]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=197
[mp198]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=198
[mp200]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=200
[mp201]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=201
[mp203]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=203
[mp204]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=204
[mp205]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=205
[mp207]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=207
[mp208]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=208
[mp209]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=209
[mp210]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=210
[mp212]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=212
[mp213]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=213
[mp214]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=214
[mp216]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=216
[mp217]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=217
[mp219]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=219
[mp220]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=220
[mp221]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=221
[mp222]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=222
[mp223]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=223
[mp224]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=224
[mp225]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=225
[mp226]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=226
[mp227]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=227
[mp228]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=228
[mp229]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=229
[mp230]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=230
[mp231]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=231
[mp232]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=232
[mp233]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=233
[mp234]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=234
[mp236]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=236
[mp238]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=238
[mp239]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=239
[mp240]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=240
[mp243]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=243
[mp245]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=245
[mp249]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=249
[mp250]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=250
[mp251]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=251
[mp252]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=252
[mp254]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=254
[mp256]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=256
[mp257]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=257
[mp260]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=260
[mp261]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=261
[mp262]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=262
[mp264]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=264
[mp269]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=269
[mp271]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=271
[mp273]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=273
[mp274]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=274
[mp275]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=275
[mp278]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=278
[mp279]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=279
[mp280]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=280
[mp282]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=282
[mp283]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=283
[mp284]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=284

[guide]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf
[product]: https://www.rigol.com/europe/products/oscilloscope/DHO900.html
[c1]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=17
[c2]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=24
[c3]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=25
[c4]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=27
[c5]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=54
[c6]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=65
[c7]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=69
[c8]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=78
[c9]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=129
[c10]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=150
[c11]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=173
[c12]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=178
[c13]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=182
[c14]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=187
[c15]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=196
[c16]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=203
[c17]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=207
[c18]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=212
[c19]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=236
[c20]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=238
[c21]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=243
[c22]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=249
[c23]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=252
[c24]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=269
[c25]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=279
[c26]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=282
[c27]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=283
[front]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=35
[gestures]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=45
[vopt]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=58
[vunit]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=62
[sampling]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=71
[xy]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=74
[trigcommon]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=81
[edge]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=83
[pulse]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=84
[video]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=90
[timeout]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=98
[delaytrig]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=105
[serialtrig]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=112
[cantrig]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=122
[aux]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=128
[fft]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=137
[mathlogic]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=142
[measuretime]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=151
[measurevolts]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=156
[measureset]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=158
[cursors]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=164
[counter]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=175
[digitaldisplay]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=180
[modulation]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=191
[bodecontrol]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=200
[rsdecode]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=217
[i2cdecode]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=222
[spidecode]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=225
[lindecode]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=229
[candecode]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=232
[displaymore]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=250
[wavefile]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=254
[load]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=260
[disk]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=262
[utilitybase]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=271
[utilitycal]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=274
[quick]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=275
[defaults]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=284
