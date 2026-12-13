# DHO924S bench checklist

The review notes and screenshots named in this file are internal records and are not part of this repository.

Use one box per observable action. A checked box has an implementation with evidence in the linked chapter notes. An empty box is open. **Partial** names a working subset awaiting the rest of the stated behavior. **Accessory** needs additional bench equipment. **Host-dependent** needs vendor software, the OS or a configured service. **Reference** lines describe physical constraints and procedures and have no completion box. S-model generation and Bode rows apply to the DHO924S. Digital-source checks need a PLA2216.

Follow the printed-page links for limits and operating constraints. The [feature inventory and complete bookmark index](FEATURES-MANUAL.md) covers all 241 numbered sections of the official guide. The [implementation queue](FEATURES.md) records physical versus fixture verification as features land.

Within chapter 10, **M01–M41** identify the guide’s individual automatic measurements. A checked result applies to the stated measurement aperture. Gating, statistics, two-source timing and alert functions have their own boxes.

## 1. Safe operation and care

- **Reference** · Check the manufacturer's grounding, connection, servicing and electrical safety instructions. [§1.1, p. 1][g17]
- **Reference** · Identify the hazard marking and corresponding instruction on the instrument or probe. [§1.2, p. 3][g19]
- **Reference** · Choose the probe and installation category for the measurement. [§1.3, p. 3][g19]
- **Reference** · Provide the specified ventilation clearance. [§1.4, p. 4][g20]
- **Reference** · Check environmental, altitude, humidity and temperature limits. [§1.5, p. 4][g20]
- **Reference** · Clean instrument and probe using their specified procedures. [§1.6, p. 6][g22]
- **Reference** · Follow the equipment disposal and recycling guidance. [§1.7, p. 6][g22]

## 2. Evaluate the model capabilities

- **Reference** · Identify the bandwidth, ADC resolution, sample-rate, memory and UltraAcquire limits for the model and enabled inputs. [§2, p. 8][g24]

## 3. Identify the right model and documentation

- **Reference** · Match the guide revision, model suffix and panel/knob notation to the unit on the bench. [§3, p. 9][g25]

## 4. Set up the instrument and use the controls

Front-panel and touch review · [Native panel handlers](src/splash_api.rs) · [Physical screenshot action](FEATURES.md)

- **Reference** · Inspect shipping contents and physical condition. [§4.1, p. 11][g27]
- **Reference** · Check the chassis dimensions and mounting space. [§4.2, p. 11][g27]
- **Reference** · Open the support feet for bench viewing. [§4.3.1, p. 12][g28]
- **Reference** · Connect the specified adapter and protective ground. [§4.3.2, p. 13][g29]
- **Reference** · Check the display at power-on. [§4.3.3, p. 13][g29]
- [ ] Choose the interface language and check translated prompts. [§4.3.4, p. 14][g30]
- **Reference** · Match analog probe attenuation on probe and input. [§4.3.5, p. 14][g30]
- **Reference** · Connect the optional PLA2216 to the logic connector. [§4.3.5, p. 14][g30]
- **Reference** · Check a passive probe and input against the scope compensation output. [§4.3.6, p. 16][g32]
- **Reference** · Adjust the probe trimmer against the square-wave reference. [§4.3.7, p. 18][g34]
- [x] Route channel buttons to their inputs and keep the control focus explicit. [§4.4.1, p. 19][g35]
- [x] Use Run/Stop, Single, Autoset and Clear from the physical controls. [§4.4.1, p. 19][g35]
- [x] Use Cursor and the knobs to move the measurement pair. [§4.4.1, p. 19][g35]
- [x] Open the logic page with LA. [§4.4.1, p. 19][g35]
- [x] Save the screen with Quick. [§4.4.1, p. 19][g35]
- [ ] **Partial** · Reach math from the Math key. FFT opens, while the other operators are outstanding. [§4.4.1, p. 19][g35]
- [x] Open session reference traces with Ref. [§4.4.1, p. 19][g35]
- [ ] Configure priority of the multipurpose knobs for cursors, math, reference, decode and intensity. [§4.4.1, p. 19][g35]
- **Reference** · Identify rear AUX, S-model AFG, LAN, USB device, HDMI, power, ground, lock and mount. [§4.4.2, p. 25][g41]
- [ ] **Host-dependent** · Verify HDMI mirroring with a connected external display. [§4.4.2, p. 25][g41]
- [x] Read channel, run, trigger and timebase in the scope UI. [§4.4.3, p. 27][g43]
- [ ] **Partial** · Open measurement, display and device operations from the UI. Individual missing destinations are listed below. [§4.4.3, p. 27][g43]
- [x] Tap a channel/control and double-tap the waveform to open settings. [§4.5.1, p. 29][g45]
- [x] Drag a plot within its pane and scroll a settings page. [§4.5.2, p. 30][g46]
- [ ] Pinch or stretch independently along time and voltage axes. [§4.5.3, p. 31][g47]
- [ ] Enter a number with exponent and unit from the on-screen keypad. [§4.6, p. 31][g47]
- [ ] Edit text using the English keyboard. [§4.6, p. 31][g47]
- [ ] Enter Chinese text and switch input methods. [§4.6, p. 31][g47]
- **Reference** · Fit a compatible physical security lock. [§4.7, p. 36][g52]
- [ ] Open contextual help for a selected front-panel control. [§4.8, p. 37][g53]

## 5. Configure each analog input

Independent CH3 readback and display checks · [Addressed controls and scaling](src/capture.rs)

- [x] Enable or disable any of CH1–CH4. [§5.1, p. 38][g54]
- [x] Select an already enabled input without changing its neighbors. [§5.1, p. 38][g54]
- [x] Set the channel's calibrated V/div. [§5.2, p. 39][g55]
- [x] Step through coarse 1–2–5 scale values. [§5.2, p. 39][g55]
- [ ] Select fine stepping on the vertical scale knob. [§5.2, p. 39][g55]
- [x] Adjust vertical offset and return it to zero. [§5.3, p. 41][g57]
- [x] Select DC, AC or ground coupling and read back the addressed input. [§5.4, p. 42][g58]
- [x] Switch between full bandwidth and 20 MHz and read back the filter. [§5.5, p. 42][g58]
- [ ] **Accessory** · Verify actual filter response against a characterized source. [§5.5, p. 42][g58]
- **Reference** · Account for the fixed 1 MΩ input and probe loading. [§5.6, p. 43][g59]
- [ ] Invert the input waveform and check the resulting trigger polarity. [§5.7, p. 43][g59]
- [x] Set 1× or 10× on the addressed channel and retain the confirmed ratio when off. [§5.8, p. 44][g60]
- [ ] **Partial** · Set another ratio using the numeric API. Representative readbacks are covered, the full manual range is unqualified. [§5.8, p. 44][g60]
- [ ] **Accessory** · Verify tip scaling using a characterized source and correctly switched passive probe. [§5.8, p. 44][g60]
- [ ] Choose V, A, W or arbitrary units and propagate the unit to derived results. [§5.9, p. 46][g62]
- [ ] Set and reset a channel's zero-reference bias separately from display offset. [§5.10, p. 46][g62]
- [ ] Deskew two measured inputs using a known common edge. [§5.11, p. 47][g63]
- [ ] Turn channel names on or off. [§5.12, p. 47][g63]
- [ ] Choose a preset name. [§5.12, p. 47][g63]
- [ ] Enter a custom channel name. [§5.12, p. 47][g63]

## 6. Set timebase, delay and zoom

[Scale/position and zoom controls](src/main.rs) · [Physical and native control checks](FEATURES.md)

- [x] Change main seconds/div and show the confirmed scale. [§6.1, p. 49][g65]
- [ ] Switch to fine horizontal stepping. [§6.1, p. 49][g65]
- [x] Move the horizontal reference and return delay to zero. [§6.2, p. 50][g66]
- [x] Pan and zoom the frozen calibrated RAW aperture from the full view to adjacent samples. Native review [§6.3, p. 51][g67]
- [ ] Show a main overview and an independently positioned delayed-sweep window. [§6.3, p. 51][g67]
- [ ] Set the delayed hardware timebase and read its calibration. [§6.3, p. 51][g67]

## 7. Choose acquisition and X–Y behavior

Native X–Y and physical scope checks · [Chronological-pair validation](src/phase_plot.rs) · Hardware aperture readback

- [ ] **Partial** · View normal acquisitions. The dedicated acquisition-mode chooser is outstanding. [§7.1, p. 53][g69]
- [ ] Select hardware averaging and change the power-of-two record count. [§7.1, p. 53][g69]
- [ ] Select hardware peak detect and preserve the min/max envelope. [§7.1, p. 53][g69]
- [ ] Capture trigger segments with UltraAcquire frame limit and timeout. [§7.1, p. 53][g69]
- [ ] Lay hardware segments side-by-side. [§7.1, p. 53][g69]
- [ ] Superimpose hardware segments. [§7.1, p. 53][g69]
- [ ] Cascade hardware segments. [§7.1, p. 53][g69]
- [ ] Display the segmented perspective view. [§7.1, p. 53][g69]
- [ ] Tile hardware segments in a mosaic. [§7.1, p. 53][g69]
- [x] Display real-time captures and STOP on a genuine record. [§7.2, p. 55][g71]
- [x] Read ADC sample rate and distinguish it from waveform transfer cadence. [§7.3, p. 56][g72]
- **Reference** · Check sample-rate ceilings for one, two and three/four enabled channels. [§7.3, p. 56][g72]
- [ ] Select automatic acquisition memory. [§7.4, p. 57][g73]
- [ ] Choose a supported fixed hardware depth and report the actual record size. [§7.4, p. 57][g73]
- **Reference** · Check lower depth limits in averaging or multichannel acquisition. [§7.4, p. 57][g73]
- [ ] Expand time around left, center or right. [§7.5, p. 58][g74]
- [ ] Expand around the trigger. [§7.5, p. 58][g74]
- [ ] Use a custom horizontal expansion point. [§7.5, p. 58][g74]
- [ ] Enable automatic slow roll. [§7.6, p. 59][g75]
- [ ] Disable roll and verify slow-sweep behavior and incompatible modes. [§7.6, p. 59][g75]
- [x] Choose independent X and Y inputs and plot only aligned, chronological sample pairs. [§7.7, p. 59][g75]
- [x] Remove the curve on a missing/unsynchronized source. [§7.7, p. 59][g75]
- [ ] Use external Z to blank the X–Y trace. [§7.7, p. 59][g75]
- [ ] Measure Lissajous intercepts with X–Y cursors. [§7.7, p. 59][g75]

## 8. Qualify the hardware trigger

[Typed trigger commands and readback](src/capture.rs) · [Midpoint source validation](src/main.rs) · Physical trigger sheet

- [x] Choose an analog trigger source. [§8.1, p. 62][g78]
- [ ] **Accessory** · Select and verify D0–D15 as hardware trigger sources with a logic pod. [§8.1, p. 62][g78]
- [x] Edit the analog trigger level. [§8.2, p. 63][g79]
- [x] Set midpoint using a displayed trigger-source waveform. [§8.2, p. 63][g79]
- [ ] **Accessory** · Set the digital-source threshold with the appropriate pod connected. [§8.2, p. 63][g79]
- [x] Select Auto sweep. [§8.3, p. 63][g79]
- [x] Select Normal sweep. [§8.3, p. 63][g79]
- [x] Arm a Single acquisition. [§8.3, p. 63][g79]
- [x] Force a trigger from the instrument control. [§8.3, p. 63][g79]
- [x] Choose trigger DC or AC coupling. Native control and readback fixtures. [§8.4, p. 65][g81]
- [x] Choose trigger high-frequency or low-frequency rejection. Native control and readback fixtures. [§8.4, p. 65][g81]
- [x] Set trigger holdoff and verify the accepted interval. Native control and readback fixtures. [§8.5, p. 65][g81]
- [x] Enable hardware trigger noise rejection. Native control and readback fixtures. [§8.6, p. 66][g82]
- [x] Trigger on rising edges. [§8.7.1, p. 67][g83]
- [x] Trigger on falling edges. [§8.7.1, p. 67][g83]
- [x] Trigger on either edge. [§8.7.1, p. 67][g83]
- [ ] **Partial** · Qualify a positive or negative pulse by maximum/minimum width. Controls and family readback verified. Known-signal qualification is open. [§8.7.2, p. 68][g84]
- [ ] **Partial** · Qualify a pulse within the configured width interval. Controls and family readback verified. Known-signal qualification is open. [§8.7.2, p. 68][g84]
- [ ] Trigger on the rise/fall time between independently positioned voltage rails. [§8.7.3, p. 71][g87]
- [x] Set and verify the slope-time comparison or interval. Family controls. [§8.7.3, p. 71][g87]
- [ ] Synchronize NTSC/PAL/SECAM video at the chosen polarity. [§8.7.4, p. 74][g90]
- [x] Select a line, all lines or an odd/even field. Family controls. [§8.7.4, p. 74][g90]
- [ ] **Partial** · Match a multi-input pattern of high, low and ignored bits. Settings and independent input readbacks verified. Signal qualification needs a reference. Review. [§8.7.5, p. 76][g92]
- [ ] **Partial** · Qualify the match on one designated edge. Settings and independent input readbacks verified. Signal qualification needs a reference. Review. [§8.7.5, p. 76][g92]
- [ ] **Partial** · Trigger when a specified input pattern persists for a selected time condition. Settings and independent input readbacks verified. Signal qualification needs a reference. Review. [§8.7.6, p. 79][g95]
- [ ] **Partial** · Trigger when a selected edge fails to recur before the timeout. Controls and family readback verified. Known-signal qualification is open. [§8.7.7, p. 82][g98]
- [ ] **Partial** · Find a positive or negative runt between two rails. Controls and family readback verified. Known-signal qualification is open. [§8.7.8, p. 84][g100]
- [ ] **Partial** · Qualify the runt by duration. Controls and family readback verified. Known-signal qualification is open. [§8.7.8, p. 84][g100]
- [ ] **Partial** · Trigger when a signal enters or leaves a voltage window. Controls and readbacks are verified. Known-signal qualification remains open. Review. [§8.7.9, p. 87][g103]
- [ ] **Partial** · Qualify the window crossing by direction or elapsed time. Controls and readbacks are verified. Known-signal qualification remains open. Review. [§8.7.9, p. 87][g103]
- [ ] **Partial** · Compare the delay between selected edges on A and B against a limit or interval. Settings and independent input readbacks verified. Signal qualification needs a reference. Review. [§8.7.10, p. 89][g105]
- [ ] **Partial** · Detect data setup violations relative to the clock edge. Settings and independent input readbacks verified. Signal qualification needs a reference. Review. [§8.7.11, p. 91][g107]
- [ ] **Partial** · Detect hold violations. Settings and independent input readbacks verified. Signal qualification needs a reference. Review. [§8.7.11, p. 91][g107]
- [ ] **Partial** · Test setup and hold together. Settings and independent input readbacks verified. Signal qualification needs a reference. Review. [§8.7.11, p. 91][g107]
- [ ] **Partial** · Trigger on a numbered rising/falling edge after the configured idle gap. Controls and readbacks are verified. Known-signal qualification remains open. Review. [§8.7.12, p. 94][g110]
- [ ] Match UART start or data at the configured polarity, baud, word length, parity and stop length. [§8.7.13, p. 96][g112]
- [ ] Trigger on framing or parity errors. [§8.7.13, p. 96][g112]
- [ ] Match I²C start/restart/stop or a missing ACK. [§8.7.14, p. 99][g115]
- [ ] Trigger on address and transfer direction. [§8.7.14, p. 99][g115]
- [ ] Trigger on data alone or address plus data. [§8.7.14, p. 99][g115]
- [ ] Trigger on an SPI word at the chosen sampling edge and width. [§8.7.15, p. 103][g119]
- [ ] Frame it by chip select or inter-word timeout. [§8.7.15, p. 103][g119]
- [ ] Select CAN signal type, baud and bit sample position. [§8.7.16, p. 106][g122]
- [ ] Match start/end, overload or remote request. [§8.7.16, p. 106][g122]
- [ ] Match CAN ID, payload or both. [§8.7.16, p. 106][g122]
- [ ] Trigger on a bit-stuffing error. [§8.7.16, p. 106][g122]
- [ ] Trigger on a missing ACK. [§8.7.16, p. 106][g122]
- [ ] Trigger on a checksum error. [§8.7.16, p. 106][g122]
- [ ] Trigger on a form error. [§8.7.16, p. 106][g122]
- [ ] Trigger on any frame error. [§8.7.16, p. 106][g122]
- [ ] Set LIN version, baud and sample position. [§8.7.17, p. 109][g125]
- [ ] Match sync, ID, data or their combination. [§8.7.17, p. 109][g125]
- [ ] Trigger on LIN sleep. [§8.7.17, p. 109][g125]
- [ ] Trigger on LIN wakeup. [§8.7.17, p. 109][g125]
- [ ] Trigger on a LIN protocol error. [§8.7.17, p. 109][g125]
- [ ] Route trigger pulses to AUX OUT and compare their count with an external counter. [§8.8, p. 112][g128]

## 9. Build math and spectral traces

Known-tone inputs and original hardware scanout · [Per-channel FFT source and normalization](src/spectrum.rs)

- [ ] Add two measured sources. [§9.1, p. 114][g130]
- [ ] Subtract source B from A. [§9.1, p. 114][g130]
- [ ] Multiply two sources. [§9.1, p. 114][g130]
- [ ] Divide A by B and handle a zero denominator. [§9.1, p. 114][g130]
- [ ] Enable each of four independent math slots. [§9.1, p. 114][g130]
- [ ] Set result scale and offset. [§9.1, p. 114][g130]
- [ ] Auto-fit or invert a math result. [§9.1, p. 114][g130]
- [ ] Choose main/zoom interval, expansion reference, label and grid for the result. [§9.1, p. 114][g130]
- [ ] Integrate with a user-set DC offset. [§9.2, p. 117][g133]
- [ ] Differentiate with configurable smoothing. [§9.2, p. 117][g133]
- [ ] Compute the square root. [§9.2, p. 117][g133]
- [ ] Verify the actual Lg operator against known input/output values and expose it. [§9.2, p. 117][g133]
- [ ] Compute the natural logarithm. [§9.2, p. 117][g133]
- [ ] Compute the exponential. [§9.2, p. 117][g133]
- [ ] Compute absolute value. [§9.2, p. 117][g133]
- [ ] Apply independently adjustable gain and offset AX+B. [§9.2, p. 117][g133]
- [x] Show a channel FFT calibrated in dBV RMS. [§9.3, p. 121][g137]
- [x] Use a Hann window and report its equivalent noise bandwidth. [§9.3, p. 121][g137]
- [x] Distinguish record resolution from zero-padded spacing. [§9.3, p. 121][g137]
- [x] Identify real timed sources before displaying calibrated peaks. [§9.3, p. 121][g137]
- [x] Toggle a peak list and markers independently per channel. [§9.3, p. 121][g137]
- [ ] **Partial** · Rank and place up to three markers. Near-DC crowding was reproduced on the physical release and corrected for a three-peak native fixture. Check again on the physical panel. [§9.3, p. 121][g137]
- [ ] Select a rectangular FFT window. [§9.3, p. 121][g137]
- [ ] Select a Blackman–Harris window. [§9.3, p. 121][g137]
- [ ] Select a Hamming window. [§9.3, p. 121][g137]
- [ ] Select a flat-top window. [§9.3, p. 121][g137]
- [ ] Select a triangular window. [§9.3, p. 121][g137]
- [ ] Enter frequency span and center. [§9.3, p. 121][g137]
- [ ] Enter start and end frequencies. [§9.3, p. 121][g137]
- [ ] Set vertical scale and offset manually. [§9.3, p. 121][g137]
- [ ] Switch between Vrms and logarithmic units, including dBm with a defined reference. [§9.3, p. 121][g137]
- [ ] Auto-fit the spectrum on command. [§9.3, p. 121][g137]
- [ ] Color by occurrence probability. [§9.3, p. 121][g137]
- [ ] Select the peak count from 1 to 15. [§9.3, p. 121][g137]
- [ ] Set peak threshold. [§9.3, p. 121][g137]
- [ ] Set minimum excursion. [§9.3, p. 121][g137]
- [ ] Sort the peak list by amplitude or frequency. [§9.3, p. 121][g137]
- [ ] Export found peaks to CSV. [§9.3, p. 121][g137]
- [ ] Compute thresholded A AND B. [§9.4, p. 126][g142]
- [ ] Compute A OR B. [§9.4, p. 126][g142]
- [ ] Compute A XOR B. [§9.4, p. 126][g142]
- [ ] Invert one logic operand. [§9.4, p. 126][g142]
- [ ] Set operand thresholds and sensitivity, and size/position the result. [§9.4, p. 126][g142]
- [ ] Low-pass a source at an entered cutoff. [§9.5, p. 129][g145]
- [ ] High-pass a source. [§9.5, p. 129][g145]
- [ ] Band-pass between two corners. [§9.5, p. 129][g145]
- [ ] Band-stop between two corners. [§9.5, p. 129][g145]

## 10. Measure recorded waveforms

[Calibrated timing calculations](src/timing.rs) · 8 kHz, 25% positive duty fixture · Compact timing fixture · Vpp against calibrated extrema · [Cursor results](src/cursor_plot.rs)

- [x] Run genuine hardware autoset. [§10.1, p. 134][g150]
- [ ] Choose two periods or multiple periods after autoset. [§10.1, p. 134][g150]
- [ ] Optimize for rising or falling edges. [§10.1, p. 134][g150]
- [ ] Restore the setup preceding autoset. [§10.1, p. 134][g150]
- [x] **M01** · Period from measured cycles. [§10.2.1(1), p. 135][g151]
- [x] **M02** · Frequency from measured cycles. [§10.2.1(1), p. 135][g151]
- [ ] **M03** · Rise time between selected thresholds. [§10.2.1(1), p. 135][g151]
- [ ] **M04** · Fall time between selected thresholds. [§10.2.1(1), p. 135][g151]
- [ ] **M05** · Positive pulse width. [§10.2.1(1), p. 135][g151]
- [ ] **M06** · Negative pulse width. [§10.2.1(1), p. 135][g151]
- [x] **M07** · Positive duty cycle. [§10.2.1(1), p. 135][g151]
- [ ] **M08** · Negative duty cycle. [§10.2.1(1), p. 135][g151]
- [ ] **M09** · Time of the highest sample. [§10.2.1(1), p. 135][g151]
- [ ] **M10** · Time of the lowest sample. [§10.2.1(1), p. 135][g151]
- [ ] **M11** · Count positive pulses. [§10.2.1(2), p. 136][g152]
- [ ] **M12** · Count negative pulses. [§10.2.1(2), p. 136][g152]
- [ ] **M13** · Count rising transitions. [§10.2.1(2), p. 136][g152]
- [ ] **M14** · Count falling transitions. [§10.2.1(2), p. 136][g152]
- [ ] **M15** · Delay A rising to B rising. [§10.2.1(3), p. 138][g154]
- [ ] **M16** · Delay A rising to B falling. [§10.2.1(3), p. 138][g154]
- [ ] **M17** · Delay A falling to B rising. [§10.2.1(3), p. 138][g154]
- [ ] **M18** · Delay A falling to B falling. [§10.2.1(3), p. 138][g154]
- [ ] **M19** · Phase A rising to B rising. [§10.2.1(3), p. 138][g154]
- [ ] **M20** · Phase A rising to B falling. [§10.2.1(3), p. 138][g154]
- [ ] **M21** · Phase A falling to B rising. [§10.2.1(3), p. 138][g154]
- [ ] **M22** · Phase A falling to B falling. [§10.2.1(3), p. 138][g154]
- [x] **M23** · Highest sample voltage. [§10.2.1(4), p. 140][g156]
- [x] **M24** · Lowest sample voltage. [§10.2.1(4), p. 140][g156]
- [x] **M25** · Peak-to-peak voltage from the two extrema. [§10.2.1(4), p. 140][g156]
- [ ] **M26** · Top plateau voltage. [§10.2.1(4), p. 140][g156]
- [ ] **M27** · Base plateau voltage. [§10.2.1(4), p. 140][g156]
- [ ] **M28** · Plateau amplitude from top minus base. [§10.2.1(4), p. 140][g156]
- [ ] **M29** · Upper threshold voltage. [§10.2.1(4), p. 140][g156]
- [ ] **M30** · Middle threshold voltage. [§10.2.1(4), p. 140][g156]
- [ ] **M31** · Lower threshold voltage. [§10.2.1(4), p. 140][g156]
- [x] **M32** · Mean of exported voltage samples. [§10.2.1(4), p. 140][g156]
- [x] **M33** · RMS voltage over the exported record. [§10.2.1(4), p. 140][g156]
- [ ] **M34** · RMS over one complete period. [§10.2.1(4), p. 140][g156]
- [ ] **M35** · Overshoot relative to the plateau amplitude. [§10.2.1(4), p. 140][g156]
- [ ] **M36** · Preshoot relative to the plateau amplitude. [§10.2.1(4), p. 140][g156]
- [ ] **M37** · AC RMS with the DC component removed. [§10.2.1(4), p. 140][g156]
- [ ] **M38** · Rising-edge slew rate. [§10.2.1(5), p. 141][g157]
- [ ] **M39** · Falling-edge slew rate. [§10.2.1(5), p. 141][g157]
- [ ] **M40** · Signed area over the record. [§10.2.1(5), p. 141][g157]
- [ ] **M41** · Signed area over one complete period. [§10.2.1(5), p. 141][g157]
- [ ] Add an individual result to the measurement list. [§10.2.2, p. 142][g158]
- [ ] Display all measurements for one source. [§10.2.2, p. 142][g158]
- [ ] Show up to 14 selected results at once. [§10.2.2, p. 142][g158]
- [ ] Assign two sources to a measurement. [§10.2.3, p. 144][g160]
- [ ] Set thresholds as percentages or absolute levels. [§10.2.3, p. 144][g160]
- [ ] Show where a result was measured using indicator cursors. [§10.2.3, p. 144][g160]
- [ ] **Partial** · Gate measurements within the calibrated display or RAW aperture. Following the zoom viewport remains open. [§10.2.3, p. 144][g160]
- [ ] Select histogram or extrema for top/base estimation. [§10.2.3, p. 144][g160]
- [ ] Histogram a selected series of measurement values. [§10.2.3, p. 144][g160]
- [x] Display rolling current/min/max/mean/deviation/count. Calibrated gate fixture. [§10.2.3, p. 144][g160]
- [x] Change the statistics count and reset the accumulated results. Calibrated gate fixture. [§10.2.3, p. 144][g160]
- [ ] Remove one selected measurement. [§10.2.4, p. 147][g163]
- [ ] Clear all selected measurement results. [§10.2.4, p. 147][g163]
- [x] Place two time cursors and read Δt and reciprocal frequency. [§10.3.1, p. 150][g166]
- [x] Place two voltage cursors and read ΔV. [§10.3.1, p. 150][g166]
- [ ] Move the pair together while preserving spacing. [§10.3.1, p. 150][g166]
- [ ] Track A and B on independent source waveforms and read their coordinates as the horizontal scale changes. [§10.3.2, p. 152][g168]
- [ ] Read cursors in both voltage coordinates of an X–Y plot. [§10.3.3, p. 155][g171]

## 11. Read a DVM or hardware counter

[DC meter and retained trend](src/meter_plot.rs) · Native DC view

- [x] Read DC voltage from a selected DC-coupled input. [§11.1.1, p. 157][g173]
- [ ] Measure AC-only RMS in the DVM. [§11.1.1, p. 157][g173]
- [ ] Measure combined AC/DC RMS in the DVM. [§11.1.1, p. 157][g173]
- [ ] Display the three-second DVM extrema. [§11.1.1, p. 157][g173]
- [ ] Set upper/lower alarm limits with inside/outside polarity. [§11.1.1, p. 157][g173]
- [ ] Enable a limit beeper. [§11.1.1, p. 157][g173]
- [x] Leave the meter view and return to another preset on the same channel. [§11.1.2, p. 159][g175]
- [ ] Measure frequency with the dedicated hardware counter. [§11.2.1, p. 160][g176]
- [ ] Measure period with the counter. [§11.2.1, p. 160][g176]
- [ ] Totalize incoming edges. [§11.2.1, p. 160][g176]
- [ ] Select counter source and 3–6 digit resolution. [§11.2.1, p. 160][g176]
- [ ] Enable frequency/period counter statistics. [§11.2.1, p. 160][g176]
- [ ] Clear the edge total or reset period/frequency statistics. [§11.2.2, p. 161][g177]
- [ ] Remove the counter result from view. [§11.2.3, p. 161][g177]

## 12. Capture 16 digital lines

[Digital record and threshold tests](src/logic_capture.rs) · Fixture bit lanes and physical absent-probe behavior

- [x] Enable the LA and toggle individual D0–D15 inputs. [§12.1, p. 163][g179]
- [ ] **Accessory** · Capture known signals from a connected PLA2216 and confirm line order. [§12.1, p. 163][g179]
- [ ] **Partial** · Address a named digital line. Individually selecting one lane for additional edits remains open. [§12.2, p. 163][g179]
- [x] Set separate thresholds for pods D0–D7 and D8–D15 and inspect readbacks. [§12.3, p. 163][g179]
- [ ] **Accessory** · Measure threshold crossing on each physical pod with a reference source. [§12.3, p. 163][g179]
- [ ] Select small, medium or large lane height. [§12.4, p. 164][g180]
- [ ] Switch between ascending and descending channel order. [§12.5, p. 164][g180]
- [ ] Customize lane order. [§12.5, p. 164][g180]
- [ ] **Accessory** · Execute the manufacturer's logic-probe calibration with a connected probe. [§12.6, p. 164][g180]
- [ ] Show or hide digital labels. [§12.7, p. 164][g180]
- [ ] Apply a preset name to a line. [§12.7, p. 164][g180]
- [ ] Enter a custom digital label. [§12.7, p. 164][g180]

## 13. Analyze a waveform distribution

Calibrated histogram and touch review · Local fit on a physical input

- [x] Enable/disable the waveform histogram. [§13.1, p. 166][g182]
- [x] Build a time distribution. [§13.2, p. 167][g183]
- [x] Build a voltage distribution. [§13.2, p. 167][g183]
- [x] Select the histogram's analog source. [§13.3, p. 167][g183]
- [x] Adjust the amount of plot height occupied by bins. [§13.4, p. 167][g183]
- [x] Move the left/right time boundaries. [§13.5, p. 168][g184]
- [x] Set the upper/lower voltage boundaries. [§13.5, p. 168][g184]
- [x] Report the total number of hits. [§13.6, p. 168][g184]
- [x] Find the most populated bin's count. [§13.6, p. 168][g184]
- [x] Read the histogram minimum. [§13.6, p. 168][g184]
- [x] Read its maximum. [§13.6, p. 168][g184]
- [x] Read its peak-to-peak span. [§13.6, p. 168][g184]
- [x] Read the histogram mean. [§13.6, p. 168][g184]
- [x] Read the exact median on one frozen record and the median bin on accumulated records. [§13.6, p. 168][g184]
- [x] Read the center of its most populated bin. [§13.6, p. 168][g184]
- [x] Report standard deviation. [§13.6, p. 168][g184]
- [x] Report bin width and horizontal scale. [§13.6, p. 168][g184]
- [x] Remove the histogram and its results. [§13.7, p. 170][g186]
- [x] Zero histogram statistics without losing the gate. [§13.8, p. 170][g186]

## 14. Generate a signal on an S model

- [x] Enable or disable the generator output explicitly and read its state. Native fixture and readbacks. [§14.1, p. 171][g187]
- [ ] **Partial** · Set sine frequency, amplitude, offset and initial phase. Shape and setpoint controls are available. Electrical verification requires a loopback. Review. [§14.1.1, p. 171][g187]
- [ ] **Partial** · Set square-wave frequency, amplitude, offset, phase and duty cycle. Shape and setpoint controls are available. Electrical verification requires a loopback. Review. [§14.1.2, p. 172][g188]
- [ ] **Partial** · Set ramp frequency, amplitude, offset, phase and symmetry. Shape and setpoint controls are available. Electrical verification requires a loopback. Review. [§14.1.3, p. 173][g189]
- [ ] **Partial** · Output noise with adjustable amplitude and offset. Shape and setpoint controls are available. Electrical verification requires a loopback. Review. [§14.1.4, p. 173][g189]
- [x] Set the generator's DC output voltage. Native fixture and readbacks. [§14.1.5, p. 174][g190]
- [ ] Select a built-in arbitrary waveform. [§14.1.6, p. 174][g190]
- [ ] Import an 8,192-point CSV waveform with its amplitude/frequency metadata. [§14.1.6, p. 174][g190]
- [ ] Reject invalid arbitrary-file length or range. [§14.1.6, p. 174][g190]
- [ ] Apply amplitude modulation, selecting modulator shape, depth and rate. [§14.2.1, p. 176][g192]
- [ ] Apply frequency modulation with a selected shape, deviation and rate. [§14.2.2, p. 177][g193]
- [ ] Apply phase modulation with a selected shape, phase deviation and rate. [§14.2.3, p. 178][g194]

## 15. Measure a swept transfer function on an S model

- [ ] Enable the Bode measurement and show which generator and channels it occupies. [§15.1.1, p. 181][g197]
- [ ] Run a sweep and stop it from the plot. [§15.1.2, p. 181][g197]
- [x] Choose the analog input monitoring excitation at the device. Two-channel tone and CSV fixture. [§15.1.3, p. 181][g197]
- [x] Choose the analog input measuring device response. Two-channel tone and CSV fixture. [§15.1.4, p. 182][g198]
- [ ] Switch between linearly and logarithmically spaced frequencies. [§15.1.5, p. 182][g198]
- [ ] Switch the Bode measurement filter on or off. [§15.1.6, p. 182][g198]
- [ ] Show gain and phase curves. [§15.1.7, p. 182][g198]
- [ ] Switch to a table of frequency/gain/phase measurements. [§15.1.7, p. 182][g198]
- [ ] Report measured phase and gain margins. [§15.1.7, p. 182][g198]
- **Reference** · Identify the excitation, input-reference and output-measurement points in the manufacturer connection diagram. [§15.1.8, p. 184][g200]
- [ ] **Partial** ·  Move the Bode cursor and read frequency, gain and phase at that position. Stored point navigation is available. Review. [§15.2, p. 184][g200]
- [ ] Set start and stop frequencies. [§15.3, p. 185][g201]
- [ ] Set points per decade. [§15.3, p. 185][g201]
- [ ] Set constant drive amplitude. [§15.3, p. 185][g201]
- [ ] Specify variable amplitude over frequency. [§15.3, p. 185][g201]
- [x] Export Bode results as CSV. Two-channel tone and CSV fixture. [§15.4, p. 185][g201]
- [ ] Export an HTML report. [§15.4, p. 185][g201]
- [ ] Reload a saved CSV and display its curve/table. [§15.4, p. 185][g201]

## 16. Compare with a stored reference

Session references and software tests

- [x] Enable/disable a named stored reference without altering the live channel. [§16.1, p. 187][g203]
- [x] Choose one of the ten Ref slots. [§16.2, p. 187][g203]
- [x] Select the source and save its waveform to that slot. [§16.2, p. 187][g203]
- [x] Clear only the selected reference. [§16.2, p. 187][g203]
- [x] Scale and offset the reference independently. [§16.3, p. 188][g204]
- [x] Restore the saved display position. [§16.3, p. 188][g204]
- [x] Change reference color. [§16.3, p. 188][g204]
- [x] Set the reference label and visibility. [§16.3, p. 188][g204]
- [ ] Export a reference in REF format. [§16.4, p. 189][g205]
- [ ] Export reference values in BIN or CSV. [§16.4, p. 189][g205]
- [ ] Import a REF file and show its calibrated trace. [§16.4, p. 189][g205]

## 17. Test waveforms against a mask

- [x] Enable or disable mask testing. [§17.1, p. 192][g208]
- [x] Choose the live channel to test. [§17.2, p. 192][g208]
- [x] Generate a mask with independently adjustable horizontal/vertical tolerances. [§17.3, p. 192][g208]
- [ ] Save the mask to a PF file. [§17.3, p. 192][g208]
- [ ] Reload a saved mask. [§17.3, p. 192][g208]
- [ ] Select which pass/fail event drives AUX. [§17.4, p. 193][g209]
- [ ] Configure AUX pulse polarity and duration. [§17.4, p. 193][g209]
- [ ] Stop on failure. [§17.4, p. 193][g209]
- [ ] Beep on failure. [§17.4, p. 193][g209]
- [ ] Capture the screen on failure. [§17.4, p. 193][g209]
- [x] Start and stop the test while preserving its configured mask. [§17.5, p. 194][g210]
- [x] Show pass/fail/total counts. [§17.6, p. 194][g210]
- [x] Reset the counts without changing the mask. [§17.6, p. 194][g210]

## 18. Inspect decoded bus transactions

- [ ] Configure each of four independent bus-decode slots. [§18, p. 196][g212]
- [ ] Clock parallel input on rising, falling or both edges. [§18.1.1, p. 197][g213]
- [ ] Decode with no clock input. [§18.1.1, p. 197][g213]
- [ ] Set the analog clock threshold. [§18.1.1, p. 197][g213]
- [ ] Map channels to a parallel word with a selected width. [§18.1.2, p. 198][g214]
- [ ] Assign individual data bits and thresholds. [§18.1.2, p. 198][g214]
- [ ] Set bus endian convention and logic polarity. [§18.1.2, p. 198][g214]
- [ ] Choose how parallel words are formatted and labelled. [§18.1.3, p. 200][g216]
- [ ] Show time-tagged parallel words in the event table. [§18.1.4, p. 200][g216]
- [ ] Export the stopped parallel event table. [§18.1.4, p. 200][g216]
- [ ] Assign UART TX/RX channels and thresholds. [§18.2.1, p. 203][g219]
- [x] Set UART logic polarity and baud. Pinned record fixture. [§18.2.1, p. 203][g219]
- [ ] Set UART word length, bit order, parity and stop length. [§18.2.2, p. 203][g219]
- [ ] Choose decoded UART text/numeric format and labels. [§18.2.3, p. 204][g220]
- [x] List UART time, data and framing/parity errors. Pinned record fixture. [§18.2.4, p. 205][g221]
- [x] Export stopped UART events to CSV. Pinned record fixture. [§18.2.4, p. 205][g221]
- [ ] Assign I²C clock and data sources with appropriate channel thresholds. [§18.3.1, p. 206][g222]
- [ ] Choose the I²C address/RW representation and data display format. [§18.3.2, p. 207][g223]
- [ ] Toggle decoded bus labels. [§18.3.2, p. 207][g223]
- [x] List timed I²C transactions with address, direction, ACK and payload. Pinned record fixture. [§18.3.3, p. 208][g224]
- [x] Export stopped I²C events. Pinned record fixture. [§18.3.3, p. 208][g224]
- [ ] Assign the SPI clock, MISO and MOSI channels and thresholds. [§18.4.1, p. 210][g226]
- [x] Select the SPI sampling edge. Pinned record fixture. [§18.4.1, p. 210][g226]
- [ ] Use chip select with polarity/threshold or timeout-based framing. [§18.4.2, p. 211][g227]
- [ ] Set SPI word width, polarity and endian order. [§18.4.2, p. 211][g227]
- [ ] Set display format/labels for decoded SPI words. [§18.4.3, p. 212][g228]
- [ ] List MISO and MOSI words with timestamps. [§18.4.4, p. 212][g228]
- [x] Export a stopped SPI event table. Pinned record fixture. [§18.4.4, p. 212][g228]
- [ ] Set LIN channel, threshold, baud, parity and protocol version. [§18.5.1, p. 214][g230]
- [ ] Copy compatible trigger settings into the LIN decoder. [§18.5.1, p. 214][g230]
- [ ] Choose LIN result format and labels. [§18.5.2, p. 215][g231]
- [ ] List LIN ID, payload, checksum and errors with timestamps. [§18.5.3, p. 215][g231]
- [ ] Export a stopped LIN event table. [§18.5.3, p. 215][g231]
- [ ] Choose CAN high/low, RX, TX or differential signal. [§18.6.1, p. 217][g233]
- [ ] Set CAN threshold, baud and bit sample point. [§18.6.1, p. 217][g233]
- [ ] Copy compatible trigger criteria to the CAN decoder. [§18.6.1, p. 217][g233]
- [ ] Set display format and labels for CAN data. [§18.6.2, p. 218][g234]
- [ ] List CAN identifier, DLC, data, CRC, ACK, remote and error fields. [§18.6.3, p. 218][g234]
- [ ] Export a stopped CAN event table. [§18.6.3, p. 218][g234]

## 19. Arrange diagrams and result panes

[Pane composition](src/plot.rs) · Physical menu, X–Y and native fixture

- [x] Display inputs in independent panes. [§19, p. 220][g236]
- [x] Use separate per-channel presets in rows, columns or grid. [§19, p. 220][g236]
- [x] Explicitly join and separate displayed inputs. [§19, p. 220][g236]
- [x] Add X–Y or FFT views to the display. [§19, p. 220][g236]
- [ ] Add independent general-purpose math windows. [§19, p. 220][g236]
- [ ] Open an individual-measurement result window. [§19, p. 220][g236]
- [ ] Open an all-measurements window. [§19, p. 220][g236]
- [ ] Open a bus-decode table window. [§19, p. 220][g236]
- [ ] Close and reopen the waveform window. [§19, p. 220][g236]

## 20. Record and replay waveforms

[Record navigator tests and memory bound](src/record_history.rs) · [Panel navigation checks](FEATURES.md)

- [x] Hold a complete observed record, step back/forward and resume live. [§20.1, p. 222][g238]
- [ ] Record into the hardware waveform recorder and show progress/current frame. [§20.1, p. 222][g238]
- [ ] Set inter-record interval. [§20.2, p. 223][g239]
- [ ] Select target frame count or maximum available. [§20.2, p. 223][g239]
- [ ] Beep on completion. [§20.2, p. 223][g239]
- [ ] Select replay start/end frames. [§20.3, p. 224][g240]
- [ ] Play once or repeat. [§20.3, p. 224][g240]
- [ ] Choose forward/reverse order. [§20.3, p. 224][g240]
- [ ] Set inter-frame delay. [§20.3, p. 224][g240]
- [ ] Jump to first/last and minimize the playback panel. [§20.3, p. 224][g240]

## 21. Find and revisit an event

Native RAW edge and pulse verification · Trigger criteria copy and CSV marks

- [x] Search an acquired record for edges. [§21.1, p. 227][g243]
- [x] Search for pulse-width violations. [§21.1, p. 227][g243]
- [x] Copy compatible analog edge source, slope and level from search to trigger and back. [§21.1, p. 227][g243]
- [x] Mark and select matches in an event table. [§21.1, p. 227][g243]
- [x] Export mark timestamps and pulse widths as CSV. [§21.1, p. 227][g243]
- [ ] Navigate the time record forward/backward at a selected speed. [§21.2, p. 229][g245]
- [x] Jump to first/last or adjacent search event. [§21.2, p. 229][g245]
- [ ] Navigate an UltraAcquire segment range, including frame/page selection. [§21.2, p. 229][g245]

## 22. Control trace and graticule appearance

Phosphor, cursor and screen controls · Graticule and trace intensity · Real renderers and pen-width verification · [Persistence and trace rendering](src/plot.rs)

- [x] Show a connected-vector analog trace. [§22.1, p. 233][g249]
- [x] **Makepad extension** · Show unconnected timed samples in Trace, Phosphor and frozen RAW. Dot review The DHO900 guide specifies Vector mode in [§22.1, p. 233][g249].
- [x] Show phosphor persistence and clear retained traces. [§22.2, p. 233][g249]
- [x] Select the documented finite decay times. [§22.2, p. 233][g249]
- [x] Hold infinite persistence until cleared. [§22.2, p. 233][g249]
- [x] Set analog trace intensity independently of stroke weight and channel preset. [§22.3, p. 234][g250]
- [x] Select a full graticule, central axes or no grid. [§22.4, p. 234][g250]
- [x] Change waveform grid brightness independently from 0–100%. [§22.5, p. 234][g250]
- [x] Change window transparency. [§22.5, p. 234][g250]
- [x] Change cursor brightness. [§22.5, p. 234][g250]
- [x] Show or hide voltage and time scale labels independently on the analog acquisition plot. [§22.6, p. 235][g251]
- [x] Map the fraction of observed acquisitions containing a timed sample in each calibrated cell to display colors. Color-grade review [§22.7, p. 235][g251]
- [x] Select accumulated phosphor or the last capture when stopped. [§22.8, p. 235][g251]

## 23. Save, recall and manage files

[Physical Quick capture verification](FEATURES.md)

- [ ] Open distinct save, load and upgrade operations with an explicit destination. [§23.1, p. 236][g252]
- [x] Save a native PNG screenshot with Quick. [§23.2.1, p. 236][g252]
- [ ] Save BMP or JPEG from the app. [§23.2.1, p. 236][g252]
- [ ] Select image invert or grayscale. [§23.2.1, p. 236][g252]
- [ ] Include/exclude the image header. [§23.2.1, p. 236][g252]
- [ ] Select filename, destination and whether an existing file can be overwritten. [§23.2.1, p. 236][g252]
- [ ] Save screen or deep-memory waveform data as CSV. [§23.2.2, p. 238][g254]
- [ ] Save screen or deep-memory data as Rigol BIN. [§23.2.2, p. 238][g254]
- [ ] Save full acquisition memory as WFM. [§23.2.2, p. 238][g254]
- [ ] Write a stock-compatible STP instrument setup. [§23.2.3, p. 240][g256]
- [ ] Write interoperable BIN file and channel headers with units, calibration and origin. [§23.2.4, p. 241][g257]
- [ ] Encode float traces, envelopes and digital bytes in their documented typed buffers. [§23.2.4, p. 241][g257]
- [ ] Load stock STP settings from internal, USB or network storage. [§23.3, p. 244][g260]
- [ ] **Host-dependent** · Upgrade original Rigol firmware from local media. [§23.4, p. 245][g261]
- [ ] **Host-dependent** · Use the vendor's online upgrade path. [§23.4, p. 245][g261]
- [ ] **Host-dependent** · List internal, external and mounted share volumes. [§23.5, p. 246][g262]
- [ ] Create folders and select one or multiple items. [§23.5, p. 246][g262]
- [ ] Cut, copy and paste files/directories. [§23.5, p. 246][g262]
- [ ] Rename or delete an item. [§23.5, p. 246][g262]
- [ ] **Host-dependent** · Request the vendor secure-clear operation for internal storage. [§23.5, p. 246][g262]
- [ ] **Host-dependent** · Prepare an SMB destination and grant access on the host. [§23.6, p. 248][g264]
- [ ] Enter server, share and credentials in the scope UI. [§23.6, p. 248][g264]
- [ ] Save to and load from a connected network share. [§23.6, p. 248][g264]

## 24. Configure the instrument and run diagnostics

[LAN discovery](src/discovery.rs) · Saved view and physical startup · [Touch lock and Quick capture](FEATURES.md)

- [x] Read the instrument's Ethernet IP and connect a Mac to the matching Bonjour service. [§24.1, p. 253][g269]
- [ ] Show network state, MAC and VISA endpoint in settings. [§24.1, p. 253][g269]
- [ ] **Host-dependent** · Select DHCP, link-local Auto IP or static configuration. [§24.1, p. 253][g269]
- [ ] **Host-dependent** · Edit IPv4 address, subnet, gateway and DNS. [§24.1, p. 253][g269]
- [ ] **Host-dependent** · Set mDNS host name and apply network settings. [§24.1, p. 253][g269]
- [ ] Select interface language. [§24.2, p. 255][g271]
- [ ] **Partial** · Restore a saved app view and acquisition profile at startup. A stock last-versus-factory UI selector remains open. [§24.2, p. 255][g271]
- [ ] **Host-dependent** · Select automatic power-on after power is applied. [§24.2, p. 255][g271]
- [ ] Enable key/touch/prompt beeps. [§24.2, p. 255][g271]
- [ ] Select trigger or pass/fail as the AUX function. [§24.2, p. 255][g271]
- [x] Toggle the touchscreen lock. [§24.2, p. 255][g271]
- [ ] Lock all instrument input. [§24.2, p. 255][g271]
- [ ] Choose ground/center vertical expansion. [§24.2, p. 255][g271]
- [ ] Configure the horizontal scale push for fine adjust or zoom. [§24.2, p. 255][g271]
- [ ] Show model, serial and hardware/firmware/build identity in one About view. [§24.3, p. 257][g273]
- [ ] **Host-dependent** · Report available OS, launcher and WebControl versions. [§24.3, p. 257][g273]
- [ ] Provide the software acknowledgments in the UI. [§24.4, p. 258][g274]
- [ ] Autoset with peak-to-peak priority on/off. [§24.5, p. 258][g274]
- [ ] Autoset only active inputs or scan all. [§24.5, p. 258][g274]
- [ ] Overlay or separate channels during autoset. [§24.5, p. 258][g274]
- [ ] Choose whether auto setup preserves coupling. [§24.5, p. 258][g274]
- [ ] Start, cancel and report the instrument self-calibration routine. [§24.6, p. 259][g275]
- [ ] List installed instrument options and their actual state. [§24.7, p. 259][g275]
- [x] Use Quick to save an image. [§24.8, p. 259][g275]
- [ ] Assign Quick to waveform save or setup save. [§24.8, p. 259][g275]
- [ ] Assign Quick to all measurements on a selected source. [§24.8, p. 259][g275]
- [ ] Assign Quick to clear selected statistics. [§24.8, p. 259][g275]
- [ ] Assign Quick to start waveform recording. [§24.8, p. 259][g275]
- [ ] Assign Quick to save a group of outputs. [§24.8, p. 259][g275]
- [ ] Run a key/knob test. [§24.9, p. 262][g278]
- [ ] Run a touch test. [§24.9, p. 262][g278]
- [ ] Show the screen test patterns. [§24.9, p. 262][g278]
- [ ] Report board self-test results. [§24.9, p. 262][g278]

## 25. Control the scope from another host

[Verified discovery and reconnect](src/discovery.rs) · LAN and on-device readback

- [ ] **Host-dependent** · Discover and control the USB device with the vendor VISA/USBTMC host stack. [§25.1, p. 264][g280]
- [x] Discover the verified OOS companion over LAN or set an endpoint explicitly. [§25.2, p. 264][g280]
- [ ] **Host-dependent** · Discover the stock LAN instrument with vendor PC software. [§25.2, p. 264][g280]
- [ ] **Host-dependent** · Control the original scope UI through its browser interface. [§25.2, p. 264][g280]

## 26. Trace a bench fault

- **Reference** · Diagnose a black screen after applying power. [§26, p. 266][g282]
- **Reference** · Trace a missing waveform back to the signal and probe. [§26, p. 266][g282]
- **Reference** · Check USB media type and filesystem when storage is missing. [§26, p. 266][g282]
- **Reference** · Check lock state and touch conditions when the screen ignores input. [§26, p. 266][g282]

## 27. Check accessories, service and defaults

[Confirmed hardware setup action](src/splash_api.rs) · [Native panel acceptance](FEATURES.md)

- **Reference** · Match the regional adapter/ground lead and DHO924S PVP2350 probes to the unit. [§27.1, p. 267][g283]
- **Reference** · Identify the PLA2216 as a separately purchased logic accessory. [§27.1, p. 267][g283]
- **Reference** · Find the warranty scope and the manufacturer service contact. [§27.2, p. 267][g283]
- [x] Request a confirmed default setup reset in the app. [§27.3, p. 268][g284]
- [ ] Compare horizontal, acquisition, vertical and trigger defaults against the guide. [§27.3, p. 268][g284]
- [ ] Compare display, measurement, cursor, counter and DVM defaults. [§27.3, p. 268][g284]
- [ ] Compare storage, utility, auto configuration and Quick defaults. [§27.3, p. 268][g284]
- [ ] Compare mask, recorder and replay defaults. [§27.3, p. 268][g284]
- [ ] Compare all math, filter and FFT defaults. [§27.3, p. 268][g284]
- [ ] Compare reference, decode and LA defaults. [§27.3, p. 268][g284]
- [ ] Compare S-model generator and Bode defaults. [§27.3, p. 268][g284]

[g17]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=17
[g19]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=19
[g20]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=20
[g22]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=22
[g24]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=24
[g25]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=25
[g27]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=27
[g28]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=28
[g29]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=29
[g30]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=30
[g32]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=32
[g34]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=34
[g35]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=35
[g41]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=41
[g43]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=43
[g45]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=45
[g46]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=46
[g47]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=47
[g52]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=52
[g53]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=53
[g54]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=54
[g55]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=55
[g57]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=57
[g58]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=58
[g59]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=59
[g60]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=60
[g62]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=62
[g63]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=63
[g65]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=65
[g66]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=66
[g67]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=67
[g69]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=69
[g71]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=71
[g72]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=72
[g73]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=73
[g74]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=74
[g75]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=75
[g78]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=78
[g79]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=79
[g81]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=81
[g82]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=82
[g83]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=83
[g84]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=84
[g87]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=87
[g90]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=90
[g92]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=92
[g95]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=95
[g98]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=98
[g100]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=100
[g103]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=103
[g105]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=105
[g107]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=107
[g110]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=110
[g112]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=112
[g115]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=115
[g119]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=119
[g122]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=122
[g125]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=125
[g128]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=128
[g130]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=130
[g133]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=133
[g137]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=137
[g142]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=142
[g145]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=145
[g150]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=150
[g151]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=151
[g152]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=152
[g154]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=154
[g156]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=156
[g157]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=157
[g158]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=158
[g160]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=160
[g163]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=163
[g166]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=166
[g168]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=168
[g171]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=171
[g173]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=173
[g175]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=175
[g176]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=176
[g177]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=177
[g179]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=179
[g180]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=180
[g182]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=182
[g183]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=183
[g184]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=184
[g186]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=186
[g187]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=187
[g188]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=188
[g189]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=189
[g190]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=190
[g192]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=192
[g193]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=193
[g194]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=194
[g197]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=197
[g198]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=198
[g200]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=200
[g201]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=201
[g203]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=203
[g204]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=204
[g205]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=205
[g208]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=208
[g209]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=209
[g210]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=210
[g212]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=212
[g213]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=213
[g214]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=214
[g216]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=216
[g219]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=219
[g220]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=220
[g221]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=221
[g222]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=222
[g223]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=223
[g224]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=224
[g226]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=226
[g227]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=227
[g228]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=228
[g230]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=230
[g231]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=231
[g233]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=233
[g234]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=234
[g236]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=236
[g238]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=238
[g239]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=239
[g240]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=240
[g243]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=243
[g245]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=245
[g249]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=249
[g250]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=250
[g251]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=251
[g252]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=252
[g254]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=254
[g256]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=256
[g257]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=257
[g260]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=260
[g261]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=261
[g262]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=262
[g264]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=264
[g269]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=269
[g271]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=271
[g273]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=273
[g274]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=274
[g275]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=275
[g278]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=278
[g280]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=280
[g282]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=282
[g283]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=283
[g284]: https://www.rigol.com/dam/global/downloads/brochures/en/user-manual/oscilloscopes/DHO900_UserGuide_EN.pdf#page=284
