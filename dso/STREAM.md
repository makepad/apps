# DSO waveform stream

A running Makepad DSO publishes the calibrated waveform and instrument readbacks already used by the display. Run `dso-stream` as the same user as the DSO app. Its standard output is a sequence of binary records. To record from another machine over an existing SSH connection, run

```sh
ssh -T scope-user@scope-host /path/to/dso-stream > capture.dso
```

The app and client use `stream.sock` in the private directory returned by `endpoint::directory()`, normally `$TMPDIR/makepad-dso-<effective-uid>` with the system temporary directory as fallback. The directory has mode 0700 and the socket has mode 0600. Both processes must use the same temporary directory. SSH uses its usual host verification and login credentials.

A subscriber starts at the next publication. The server keeps the latest frame and can serve four simultaneous readers. A slow reader can finish its current record and skip intermediate frames. A blocked writer times out after two seconds. A lost instrument connection or a disabled channel produces a gap until fresh data is available. Reconnecting the stream starts from the next publication. Previously delivered bytes can still be buffered by the operating system and SSH.

## Extended viewer stream

Use `dso-stream --extended` to include confirmed trigger settings and status during waveform gaps. For the USB SDK and Mac viewer, run

```sh
ssh -T root@scope-host 'sh /mnt/usb/makepad-rigol-sdk/rigol-session.sh stream --extended' | target/release/makepad-dso --stream-stdin
```

A Unix socket subscriber requests the extension by writing the five ASCII bytes `DSO2\n`, where the final byte is LF. The Mac viewer requests it automatically with `--stream-socket`. Silent subscribers continue receiving DSO1. The server checks incoming request bytes without delaying waveform output, so a subscriber can receive DSO1 records before the request arrives. An older server continues sending DSO1 throughout. A viewer reading DSO1 leaves sweep, source and slope unknown.

## DSO1 records

Each record has a fixed 168-byte header followed immediately by `sample_count` IEEE 754 binary32 voltages. Integers and floating-point fields use little-endian byte order. A complete record is `168 + 4 * sample_count` bytes. The magic number identifies this schema version.

| Byte offset | Type | Meaning |
| --- | --- | --- |
| 0 | 4 bytes | ASCII `DSO1` |
| 4 | u32 | Total record size in bytes, including the header |
| 8 | u64 | Successful SCPI waveform transfer sequence in this capture process |
| 16 | u64 | Instrument hardware frame counter. May repeat while stopped or waiting for a trigger |
| 24 | u64 | Time of receipt, in nanoseconds since the stream publisher started. An earlier first frame has time zero |
| 32 | u32 | Sample count |
| 36 | u8 | Physical channel number, 1 through 4 |
| 37 | u8 | Enabled channels. Bit 0 is CH1, bit 3 is CH4 |
| 38 | u8 | Coupling. 0 DC, 1 AC, 2 ground, 3 DC 50 Ω |
| 39 | u8 | Trigger status. 0 stopped, 1 triggered, 2 auto, 3 waiting |
| 40 | u32 | Flags. Bit 0 running, bit 1 clipped |
| 44 | 4 bytes | Reserved, currently zero |
| 48 | f64 | Time in seconds of the first sample |
| 56 | f64 | Seconds per sample |
| 64 | f64 | Instrument DC average in volts. NaN for an unavailable or inapplicable reading |
| 72, 80, 88, 96 | 4 × f64 | Mean, RMS, minimum and maximum of the transferred display points, in volts |
| 104, 112 | 2 × f64 | Vertical scale in volts/div and channel offset in volts |
| 120, 128 | 2 × f64 | Horizontal scale in seconds/div and delay in seconds |
| 136 | f64 | Trigger level in volts |
| 144, 152 | 2 × f64 | Observed SCPI waveform transfers per second and instrument hardware frames per second |
| 160 | f64 | Instrument-reported ADC sample rate in samples per second |
| 168 | f32 array | Calibrated sample voltages in time order |

Sample `i` occurs at `x_origin + i * x_increment` seconds. The timestamps at byte 24 use the publisher's monotonic clock. Stream sequence gaps indicate skipped transfers. Trigger state and the hardware frame counter can help distinguish another transfer of a stopped waveform from a new hardware acquisition.

## DSO2 records

A DSO2 waveform has the same 168-byte header, byte order, field offsets and sample encoding as DSO1, with magic `DSO2`. Four bytes hold the trigger settings measured with this frame.

| Byte | Meaning |
| --- | --- |
| 44 | Sweep. 1 Free Run, 2 Auto, 3 Normal, 4 Single |
| 45 | Edge slope. 1 Rising, 2 Falling, 3 Either |
| 46 | Source. 1 through 4 for CH1 through CH4, 16 through 31 for D0 through D15, 33 through 42 for R1 through R10 |
| 47 | Reserved, zero |

A zero in all four bytes means the settings are unavailable. Byte 39 gives the trigger status and bytes 136–143 give the edge level in volts. Selecting the Single sweep configures its mode. The separate Single action arms the instrument.

During a waveform gap the extended server sends a 168-byte status record with sample count zero, channel zero and no sample payload. Byte 37 contains the enabled-channel mask, or 255 if the instrument is disconnected. Trigger status, settings and level retain the same offsets when available. Other fields are zero. A subscriber can update controls and clear its plot while waiting for the next valid waveform.

## DSO3 multi-channel records

Use `dso-boot stream --channels` over SSH or the viewer’s `--stream-socket` option for complete multi-channel acquisitions. The client sends `DSO2\nDSO3\n` at connection. Older publishers continue with their supported single-channel format. The original CLI output and `--extended` keep their DSO1 and DSO2 behavior.

A DSO3 envelope has a 16-byte prefix. Bytes 0–3 are ASCII `DSO3`, bytes 4–7 are the total little-endian byte length, bytes 8–11 are the instrument Ethernet IPv4 octets (all-zero if unavailable), byte 12 is the active channel (0 for none), and byte 13 is the number of included waveforms (0–4). Bytes 14–15 are zero. Complete DSO2 records follow, one per available input; with no waveforms, one DSO2 gap record conveys the live enable mask and trigger settings. Readers publish only after receiving the whole group. The viewer renders these calibrated samples using its own local view settings.

The following Python example reads complete DSO1 records from standard input. It also detects a recording interrupted partway through a record.

```python
import struct
import sys

def read_exact(source, length):
    data = source.read(length)
    if len(data) != length:
        raise EOFError("incomplete DSO1 record")
    return data

source = sys.stdin.buffer
while magic := source.read(4):
    if magic != b"DSO1":
        raise ValueError("invalid DSO1 header")
    header = magic + read_exact(source, 164)
    size, sequence = struct.unpack_from("<IQ", header, 4)
    count, channel = struct.unpack_from("<IB", header, 32)
    if size != 168 + 4 * count or count > (32 << 20):
        raise ValueError("invalid DSO1 record length")
    x_origin, x_increment, dc_volts = struct.unpack_from("<3d", header, 48)
    payload = read_exact(source, 4 * count)
    print(sequence, channel, x_origin, x_increment, dc_volts,
          next(struct.iter_unpack("<f", payload), (None,))[0])
```


## DSO5 phase acquisitions

`dso-stream --phase` sends a channel batch with sample-timing metadata and any available synchronized raw page. Use `--phase-logic` to include DSO4 logic snapshots on the same stream. Both requests negotiate DSO2 and DSO3 first. A native socket reader requests DSO5 when it needs X–Y data, and sends `NOXY` to release that subscription.

DSO5 uses the DSO3 16-byte envelope and channel order with magic `DSO5`. After each complete nested DSO2 waveform comes a 24-byte little-endian phase header and its optional calibrated sample page. The envelope's total size includes these bytes. A zero-channel gap holds only its nested DSO2 gap.

| Offset | Field |
| --- | --- |
| 0 | Screen record representation. 0 unknown, 1 independent extrema, 2 common-time samples |
| 1–3 | Reserved zero |
| 4 | u32 raw sample count, 0 or 2 through 4096 |
| 8 | f64 raw first sample time in seconds |
| 16 | f64 raw time step in seconds, positive |
| 24 | Raw sample count × f32 calibrated volts |

An empty raw page sets both time fields to zero. Analog waveform displays remain available on older streams. X–Y requires verified common-time screen samples or synchronized raw pages for both selected inputs.


## DSO6 analog input settings

`dso-stream --settings` negotiates DSO2, DSO3 and the supplementary DSO6 settings record. `dso-stream --all` also negotiates DSO4 logic and DSO5 phase data. Updated native socket viewers request DSO6 automatically. A publisher sends DSO6 when the settings change, followed by the next analog batch. Its settings cover CH1 to CH4 even when a channel has no waveform.

The 56-byte record begins with ASCII `DSO6` and a little-endian u32 containing 56. Each of the four channels then occupies 12 bytes: an f64 probe ratio (zero = unknown), followed by a u32 bandwidth code (0 unknown, 1 auto, 2 full, 3 ground, or 65536 + cutoff in MHz).


A client can append `DSO7\n` to its DSO5 negotiation to request the full timed analysis window. DSO7 uses the same per-channel timestamps and voltage layout as DSO5 and permits up to 32,768 consecutive RAW samples. DSO5 retains its limit of 4,096 consecutive samples with the same origin and sample interval. A scope without a timed RAW window returns a zero-length page. `dso-stream --analysis` subscribes to the full analog window, and `--all` also requests digital data and input settings.

## In-process and web viewers

The DSO's own web server ([web_remote.rs](src/web_remote.rs)) attaches a viewer inside the process and carries the stream over a WebSocket or a WebRTC data channel. `Viewer::next_record` returns the newest publication in two parts and skips older ones. `states` holds the settings and digital channels that changed, which are sent once and must arrive. `picture` holds the analog channels, which the next one replaces. Over a WebSocket the server follows each picture with a ping. While a browser has four of them unanswered it gets no further picture, and then the newest. `Viewer::input` accepts the same request and `CTL` lines as the LAN stream. At most four viewers can be attached at once. An attached viewer that requests DSO3 receives the current acquisition immediately.

A web build of the DSO is always a viewer. The page that hosts it owns the connection and exchanges bytes on four host channels:

| Channel | Direction | Bytes |
| --- | --- | --- |
| 0 | To the app | One byte. 1 when the connection is up, 0 when it is lost |
| 1 | To the app | The `picture` of one `next_record` result. The same picture can come twice |
| 2 | To the page | Request and `CTL` lines, each ending in LF |
| 3 | To the app | The `states` of one `next_record` result: settings and logic records, each sent once when it changes. This channel must not lose or reorder messages |

The app sends all of its requests again after each 1 on channel 0. A loss clears the waveform until the next connection.
