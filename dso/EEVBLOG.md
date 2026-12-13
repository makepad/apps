# What scope users ask for on EEVblog

Surveyed on 2026-11-22. This is a qualitative sample of fifteen public discussions chosen for concrete bench examples, including Rigol-specific threads and comparisons across manufacturers. Each row counts once regardless of replies, repeated quotes or total thread views. The selection can show recurrence and differences of opinion. The forum does not provide a representative vote on users' favourite features.

| Thread | What participants used or asked for | Related work |
| --- | --- | --- |
| [DHO800 full review and forum discussion](https://www.eevblog.com/forum/blog/eevblog-1566-rigol-dho800-12-bit-oscilloscope-full-review/) | Dave examined update rate, FFT noise floor, intensity, cursor behavior, protocol decoding, screenshot access and LAN. In his review outline he specifically calls out FFT peaks and cursor responsiveness. | FFT-01, PANEL-01, VIEW-01 |
| [DHO800/900 FFT workflow, reply 2036](https://www.eevblog.com/forum/testgear/hacking-the-rigol-dho800900-scope/2025/) | One owner exported FFTs over LAN, averaged and maximum-held them, then added markers in another program. This is a concrete end-to-end workflow we can make available on both screens. | FFT-01, FFT-02, FILE-01 |
| [Oscilloscope zoom-out behavior](https://www.eevblog.com/forum/testgear/oscilloscope-zoom-out-quirk/525/) | Participants value access to prior triggers and discuss how memory is allocated at Stop and Single. One explicitly weighs automatic history in purchasing decisions. | ZOOM-01, PANEL-01 |
| [New Siglent HD scopes, blind time and glitch capture](https://www.eevblog.com/forum/testgear/siglent-sds3000x-hd-and-upgraded-sds1000x-hd/1275/) | Users compare long capture, hit rate, persistence, search, zone triggers and segmented acquisition for finding rare glitches. Several approaches have different dead time. | TRIG-01, MASK-01, ZOOM-01 |
| [Choosing a scope, acquisition and display modes](https://www.eevblog.com/forum/testgear/help-me-choosing-new-oscilloscope/50/) | A participant explains retaining the original capture alongside averaged or enhanced-resolution results, and why deep memory changes the value of peak detect. | ZOOM-01, FILE-01, VIEW-03 |
| [Tek 2 Series discussion, reply 574](https://www.eevblog.com/forum/testgear/new-next-gen-tektronix-scope/550/) | Participants distinguish a mask catching a failure in recorded data from hardware triggering on the offending event. Record which stage found a problem. | MASK-01, TRIG-01 |
| [Frequency readouts and scope counters](https://www.eevblog.com/forum/beginners/looking-for-a-scope-with-frequency-readout-etc/) | Users expect frequency, peak-to-peak, RMS and duty measurements. They discuss the resolution required and what an external frequency counter offers. | MEAS-01 |
| [Auto-measurement accuracy across timebases](https://www.eevblog.com/forum/testgear/testing-dso-auto-measurements-accuracy-across-timebases/75/) | A bench comparison questions how screen selection, gating and retained data change frequency and duty readings. Label the sample source and gate. | MEAS-01, MEAS-02 |
| [RS-232 decoding on a DS1054Z](https://www.eevblog.com/forum/testgear/ds1054z-rs232-decoding/) | Owners describe decoding full memory offline. Some prefer a dedicated logic analyzer for long streams and a wider choice of decoders. | BUS-01, LA-01, FILE-01 |
| [A first DSO and SPI decoding](https://www.eevblog.com/forum/testgear/a-newbie-needs-some-help-with-my-first-dso/25/) | A practical question about transactions spanning the display leads to discussion of capturing beyond a single screen before navigating to a message. | BUS-01, ZOOM-01 |
| [SDS2000X HD Bode measurements](https://www.eevblog.com/forum/testgear/siglent-sds2000x-hd-12bit-%28published-for-chinese-domestic-market-only%29/150/) | A user compares holding channel gain with autoranging while sweeping. Signal level and dynamic range matter to the resulting transfer curve. | FRA-01, GEN-01 |
| [DHO800/900 saved state reports, replies 100–110](https://www.eevblog.com/forum/testgear/rigol-dho800900-oscilloscope-bug-reports-firmware/100/) | Owners compared which decoder, fine/zoom and transparency settings returned after a power cycle. Their experience makes a consistent first screen and an explicit startup preset worth testing on the device. | ACQ-01, FILE-01 |
| [DHO800 hands-on discussion, replies 1456–1471](https://www.eevblog.com/forum/testgear/rigols-new-dho800-oscilloscope-unbox-teardown/1450/) | Users wanted quicker trigger access and user-defined defaults for probe factors. One describes accidentally selecting a neighboring action while scrolling a small menu. | UI-03, INPUT-01, PANEL-01 |
| [Buying advice, reply 1](https://www.eevblog.com/forum/testgear/advice-about-oscilloscope-to-buy/) | An owner identifies four analog channels and serial decode as purchasing requirements and values deeper memory. Their chosen scope already satisfied their own bench work. | BUS-01, ZOOM-01 |
| [Hands-on GDS2204E review](https://www.eevblog.com/forum/testgear/gw-instek-gds2204e-%28200mhz-4-channel-dso%29-review/) | The reviewer valued predictable knob acceleration, a separate select button and zooming around the signal feature of interest without scrolling to find it again. | PANEL-01, ZOOM-01 |

## Recurring priorities in this sample

The table tags the specific backlog items supported by each discussion. Counts are distinct threads in this sample, and a thread can contribute to several items.

| Backlog item | Threads mentioning the workflow |
| --- | ---: |
| Deep acquisition, zoom or navigation in a retained record (`ZOOM-01`) | 6 |
| Saved setups, data export or offline records (`FILE-01`) | 4 |
| Physical controls, capture history or shortcuts (`PANEL-01`) | 4 |
| FFT peaks or markers (`FFT-01`) | 2 |
| Trigger or post-capture event selection (`TRIG-01`) | 2 |
| Mask and rare-event analysis (`MASK-01`) | 2 |
| Frequency, duty or other automatic measurements (`MEAS-01`) | 2 |
| Protocol decoding and navigation (`BUS-01`) | 3 |

Long records, inspection after acquisition and data export recur in the zoom, glitch, scope-selection and protocol threads. For Makepad DSO that supports an always-available history buffer, a deep-record overview, and an event table that opens the corresponding waveform.

The FFT discussions independently ask for usable peaks or markers. The Rigol-specific workflow adds averaging, maximum hold and an exported numeric trace. These are separate controls, so enabling maximum hold should leave the current trace available.

Triggering and mask discussions emphasize how a rare event was detected. The UI should distinguish an FPGA trigger, a CPU search on a captured record, and a display statistic. They answer different bench questions. None of these forum discussions establish a numerical probability of intercept for this DHO924S.

Both measurement threads raise confidence in a number. Number of digits, input, time gate, clipping and sample source all belong in the measurement model. Eligible readings can stay large on the waveform while their details live in the channel tab.

Two protocol threads favor deeper searches or a separate logic analyzer. Keep the sixteen digital lanes as their own input and provide a route from a decoded message to the corresponding analog record. The Bode thread provides a specific request about gain handling; it appeared once in this sample.
