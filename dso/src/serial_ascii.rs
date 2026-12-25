//! The bytes of the decoded bus, or of the USB serial device, as the lines of text they spell.
//! The decoders stay the only ones that read signals: this takes the events they found.
#![forbid(unsafe_code)]
use crate::{bus_record::Record, protocols::{Event, Kind}, seconds};
use std::{collections::VecDeque, mem::size_of, sync::{Arc, Weak}};

/// What a stream keeps. Older lines make room for new ones.
const LINES: usize = 1024;
const BYTES: usize = 64 * 1024;
/// A line without an end goes on in the next one after this many bytes, or as many more as an
/// escape sequence there needs.
const LINE_BYTES: usize = 256;
const ESCAPE_BYTES: usize = 32;
/// The parallel streams of a bus. No protocol has more.
const LANES: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode { #[default] Ascii, Hex, Escaped }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Source { #[default] Auto, Bus, Usb }

impl Source {
    pub(crate) const ALL: [Self; 3] = [Self::Auto, Self::Bus, Self::Usb];
    pub(crate) fn name(self) -> &'static str { match self { Self::Auto => "Auto", Self::Bus => "Bus", Self::Usb => "USB" } }
}

/// How lines are written out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Look { pub mode: Mode, pub times: bool, pub wrap: bool }

impl Default for Look {
    fn default() -> Self { Self { mode: Mode::Ascii, times: true, wrap: true } }
}

/// What a stretch of text stands for. The view gives it the theme's colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tone { #[default] Plain, Muted, Dim, Red, Green, Amber, Blue, Magenta, Cyan, Sent, Received }

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Span { pub text: String, pub tone: Tone }

/// Something wrong after the first `at` bytes of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark { at: usize, badge: &'static str }

/// The decoded event that a line begins with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place { pub hardware: u64, pub event: usize }

#[derive(Clone, Debug)]
pub(crate) struct Line {
    number: u64,
    /// The stream's revision when the line last changed.
    stamp: u64,
    lane: u8,
    tag: &'static str,
    /// Seconds from the trigger of its acquisition, or from the first byte on USB.
    pub time: f64,
    pub end: f64,
    pub place: Option<Place>,
    /// The colour that the line before it left on.
    tone: Tone,
    bytes: Vec<u8>,
    marks: Vec<Mark>,
}

/// A byte or a fault, and where it was.
struct Item { lane: u8, tag: &'static str, time: f64, end: f64, place: Option<Place> }

#[derive(Clone, Default)]
pub(crate) struct Stream {
    lines: VecDeque<Line>,
    /// The number of the next line.
    next: u64,
    weight: usize,
    /// The bytes that no longer fit.
    pub dropped: u64,
    /// Changes with the lines.
    pub revision: u64,
    /// The unfinished line of each lane, and the colour in force there.
    open: [Option<u64>; LANES],
    tones: [Tone; LANES],
}

/// The bytes of an event, first one first. Words of fewer than 16 bits carry one.
fn bytes(e: &Event) -> ([u8; 8], usize) {
    match e.value {
        Some(value) if e.kind == Kind::Data => (value.to_be_bytes(), if e.bits < 16 { 1 } else { usize::from(e.bits.div_ceil(8)).min(8) }),
        _ => ([0; 8], 0),
    }
}

fn badge(error: &str) -> &'static str {
    match error {
        "" => "",
        "framing" => "[FE]",
        "parity" => "[PE]",
        "parity + framing" => "[PE][FE]",
        "break" => "[BRK]",
        "not acknowledged" => "[NACK]",
        // The record ended inside a byte: no fault of the bus.
        CAPTURE_ENDED => "[CUT]",
        _ => "[ERR]",
    }
}
const CAPTURE_ENDED: &str = "capture ended";

impl Stream {
    pub(crate) fn len(&self) -> usize { self.lines.len() }

    pub(crate) fn line(&self, number: u64) -> Option<&Line> { self.lines.get(number.checked_sub(self.lines.front()?.number)? as usize) }

    fn open_line(&mut self, lane: usize) -> Option<&mut Line> {
        let first = self.lines.front()?.number;
        self.lines.get_mut(self.open[lane]?.checked_sub(first)? as usize)
    }

    /// Ends a lane's line. The next one starts in the colour that this one ends in.
    fn close(&mut self, lane: usize) {
        if let Some(line) = self.open_line(lane) { self.tones[lane] = line.last_tone(); }
        self.open[lane] = None;
    }

    /// The next bytes do not follow the last ones on the wire.
    fn part(&mut self) {
        self.open = Default::default();
        self.tones = Default::default();
    }

    fn push(&mut self, item: &Item, byte: Option<u8>, badge: &'static str) {
        let lane = usize::from(item.lane).min(LANES - 1);
        self.revision += 1;
        // A carriage return ends a line by itself, or together with the line feed after it.
        if byte.is_some_and(|b| b != b'\n') && self.open_line(lane).is_some_and(|line| line.bytes.last() == Some(&b'\r')) { self.close(lane); }
        if self.open_line(lane).is_none() {
            self.open[lane] = Some(self.next);
            self.lines.push_back(Line { number: self.next, stamp: 0, lane: item.lane, tag: item.tag, time: item.time, end: item.end, place: item.place,
                tone: self.tones[lane], bytes: Vec::new(), marks: Vec::new() });
            self.next += 1;
        }
        let revision = self.revision;
        let Some(line) = self.open_line(lane) else { return };
        let before = line.weight();
        (line.stamp, line.end) = (revision, item.end);
        line.bytes.extend(byte);
        if !badge.is_empty() { line.marks.push(Mark { at: line.bytes.len(), badge }); }
        let length = line.bytes.len() + line.marks.len();
        let ends = byte == Some(b'\n') || length >= LINE_BYTES + ESCAPE_BYTES || length >= LINE_BYTES && !line.in_escape();
        let grown = line.weight() - before;
        self.weight += grown;
        if ends { self.close(lane); }
        while self.lines.len() > LINES || self.weight > BYTES {
            let Some(old) = self.lines.pop_front() else { break };
            self.weight -= old.weight();
            self.dropped += old.bytes.len() as u64;
        }
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.part();
        (self.weight, self.dropped) = (0, 0);
        self.revision += 1;
    }
}

/// An escape sequence of a terminal.
#[derive(Debug, PartialEq)]
enum Escape<'a> { Color(usize, &'a [u8]), Other(usize), Cut, None }

/// The escape sequence that `bytes` begins with, and its length.
fn escape(bytes: &[u8]) -> Escape<'_> {
    if bytes.first() != Some(&0x1b) { return Escape::None; }
    match bytes.get(1) {
        None => Escape::Cut,
        Some(b'[') => match bytes[2..].iter().position(|b| !(0x20..0x40).contains(b)) {
            None => Escape::Cut,
            Some(n) if bytes[2 + n] == b'm' => Escape::Color(n + 3, &bytes[2..2 + n]),
            Some(n) if (0x40..0x7f).contains(&bytes[2 + n]) => Escape::Other(n + 3),
            Some(_) => Escape::None,
        },
        // A window title, up to its bell or string terminator.
        Some(b']') => match bytes[2..].iter().position(|b| *b < 0x20) {
            None => Escape::Cut,
            Some(n) if bytes[2 + n] == 7 => Escape::Other(n + 3),
            Some(n) if bytes[2 + n..].starts_with(b"\x1b\\") => Escape::Other(n + 4),
            Some(n) if bytes[2 + n..] == [0x1b] => Escape::Cut,
            Some(_) => Escape::None,
        },
        Some(b'(' | b')') => if bytes.len() > 2 { Escape::Other(3) } else { Escape::Cut },
        Some(0x30..=0x7e) => Escape::Other(2),
        Some(_) => Escape::None,
    }
}

/// The colour after a sequence that sets one. Weight, underline and grounds change nothing.
fn color(parameters: &[u8], mut tone: Tone) -> Tone {
    let mut numbers = parameters.split(|b| matches!(b, b';' | b':')).map(|n| n.iter().fold(0u32, |v, b| v.saturating_mul(10).saturating_add(u32::from(b.wrapping_sub(b'0')))));
    while let Some(n) = numbers.next() {
        tone = match n {
            0 | 37 | 39 | 97 => Tone::Plain,
            30 | 90 => Tone::Dim,
            31 | 91 => Tone::Red,
            32 | 92 => Tone::Green,
            33 | 93 => Tone::Amber,
            34 | 94 => Tone::Blue,
            35 | 95 => Tone::Magenta,
            36 | 96 => Tone::Cyan,
            // A colour from a table or by its parts: its numbers are no codes.
            38 | 48 => {
                let rest = match numbers.next() { Some(5) => 1, Some(2) => 3, _ => 0 };
                for _ in 0..rest { numbers.next(); }
                tone
            }
            _ => tone,
        };
    }
    tone
}

/// Adds text to the last span, or to a new one in another tone.
fn write(spans: &mut Vec<Span>, tone: Tone, text: &str) {
    match spans.last_mut() {
        Some(last) if last.tone == tone => last.text.push_str(text),
        _ => spans.push(Span { text: text.into(), tone }),
    }
}

/// The character that `bytes` begins with, if a screen can show it, and its length.
fn printable(bytes: &[u8]) -> Option<(char, usize)> {
    let length = match bytes.first()? { 0x20..=0x7e => 1, 0xc2..=0xdf => 2, 0xe0..=0xef => 3, 0xf0..=0xf4 => 4, _ => return None };
    let c = std::str::from_utf8(bytes.get(..length)?).ok()?.chars().next()?;
    (!c.is_control()).then_some((c, length))
}

/// A signed time, such as +12.40 ms.
fn stamp(time: f64) -> String { format!("{}{}", if time < 0. { '−' } else { '+' }, seconds(time.abs(), 4)) }

impl Line {
    fn weight(&self) -> usize { self.bytes.len() + self.marks.len() * size_of::<Mark>() }

    fn in_escape(&self) -> bool {
        let from = self.bytes.len().saturating_sub(ESCAPE_BYTES);
        self.bytes[from..].iter().rposition(|b| *b == 0x1b).is_some_and(|i| escape(&self.bytes[from + i..]) == Escape::Cut)
    }

    fn last_tone(&self) -> Tone {
        let starts = self.bytes.iter().enumerate().filter(|(_, b)| **b == 0x1b);
        starts.fold(self.tone, |tone, (i, _)| if let Escape::Color(_, parameters) = escape(&self.bytes[i..]) { color(parameters, tone) } else { tone })
    }

    /// Writes the badges between the bytes up to `to` that are not written yet.
    fn write_marks(&self, spans: &mut Vec<Span>, done: &mut usize, to: usize) {
        while let Some(mark) = self.marks.get(*done).filter(|mark| mark.at <= to) {
            write(spans, if mark.badge == badge(CAPTURE_ENDED) { Tone::Dim } else { Tone::Red }, mark.badge);
            *done += 1;
        }
    }

    fn text(&self) -> Vec<Span> {
        let (mut spans, mut tone, mut marks, mut i) = (Vec::new(), self.tone, 0, 0);
        let end = self.bytes.len() - self.bytes.iter().rev().take_while(|b| matches!(b, b'\r' | b'\n')).count();
        while i < end {
            self.write_marks(&mut spans, &mut marks, i);
            let rest = &self.bytes[i..end];
            match escape(rest) {
                Escape::Color(length, parameters) => { tone = color(parameters, tone); i += length; continue; }
                Escape::Other(length) => { i += length; continue; }
                Escape::Cut | Escape::None => {}
            }
            if let Some((c, length)) = printable(rest) {
                write(&mut spans, tone, c.encode_utf8(&mut [0; 4]));
                i += length;
                continue;
            }
            if rest[0] == b'\t' { write(&mut spans, tone, "    "); } else { write(&mut spans, Tone::Dim, &format!("<0x{:02X}>", rest[0])); }
            i += 1;
        }
        self.write_marks(&mut spans, &mut marks, self.bytes.len());
        spans
    }

    fn escaped(&self) -> Vec<Span> {
        let (mut spans, mut marks) = (Vec::new(), 0);
        for (i, &byte) in self.bytes.iter().enumerate() {
            self.write_marks(&mut spans, &mut marks, i);
            match byte {
                b'\r' => write(&mut spans, Tone::Muted, "\\r"),
                b'\n' => write(&mut spans, Tone::Muted, "\\n"),
                b'\t' => write(&mut spans, Tone::Muted, "\\t"),
                b'\\' => write(&mut spans, Tone::Muted, "\\\\"),
                0x20..=0x7e => write(&mut spans, Tone::Plain, char::from(byte).encode_utf8(&mut [0; 4])),
                _ => write(&mut spans, Tone::Muted, &format!("\\x{byte:02X}")),
            }
        }
        self.write_marks(&mut spans, &mut marks, self.bytes.len());
        spans
    }

    /// Rows of 16 bytes, or of 8 where those are too wide, with the characters beside them.
    fn hex(&self, columns: usize) -> Vec<Vec<Span>> {
        let count = if columns >= 16 * 3 + 1 + 1 + 16 { 16 } else { 8 };
        let mut marks = 0;
        let mut rows: Vec<Vec<Span>> = self.bytes.chunks(count).enumerate().map(|(row, bytes)| {
            let mut spans = Vec::new();
            let bad = |i: usize| self.marks.iter().any(|mark| mark.at == row * count + i + 1 && mark.badge != badge(CAPTURE_ENDED));
            for i in 0..count {
                match bytes.get(i) {
                    Some(byte) => write(&mut spans, if bad(i) { Tone::Red } else { Tone::Plain }, &format!("{byte:02X} ")),
                    None => write(&mut spans, Tone::Plain, "   "),
                }
                if i == 7 { write(&mut spans, Tone::Plain, " "); }
            }
            for &byte in bytes {
                if (0x20..0x7f).contains(&byte) { write(&mut spans, Tone::Cyan, char::from(byte).encode_utf8(&mut [0; 4])); } else { write(&mut spans, Tone::Dim, "·"); }
            }
            if self.marks.get(marks).is_some_and(|mark| mark.at <= row * count + bytes.len()) { write(&mut spans, Tone::Plain, " "); }
            self.write_marks(&mut spans, &mut marks, row * count + bytes.len());
            spans
        }).collect();
        if rows.is_empty() { rows.push(Vec::new()); self.write_marks(&mut rows[0], &mut marks, 0); }
        rows
    }

    /// The line as rows of at most `columns` characters. Without wrapping it is one row in the text modes.
    pub(crate) fn rows(&self, look: Look, columns: usize) -> Vec<Vec<Span>> {
        let mut head = Vec::new();
        if look.times { write(&mut head, Tone::Muted, &format!("{:>10}  ", stamp(self.time))); }
        if !self.tag.is_empty() {
            let width = if self.tag.len() > 2 { 7 } else { 3 };
            write(&mut head, if self.lane == 0 { Tone::Sent } else { Tone::Received }, &format!("{:<width$}", self.tag));
        }
        let indent = head.iter().map(|span| span.text.chars().count()).sum::<usize>();
        let room = columns.saturating_sub(indent).max(8);
        let body = match look.mode {
            Mode::Ascii => vec![self.text()],
            Mode::Escaped => vec![self.escaped()],
            Mode::Hex => self.hex(room),
        };
        let body = if look.wrap && look.mode != Mode::Hex { body.into_iter().flat_map(|spans| wrap(spans, room)).collect() } else { body };
        let blank = Span { text: " ".repeat(indent), tone: Tone::Plain };
        body.into_iter().enumerate().map(|(i, spans)| if i == 0 { head.iter().cloned().chain(spans).collect() } else { [blank.clone()].into_iter().chain(spans).collect() }).collect()
    }
}

/// Splits a row into rows of at most `room` characters.
fn wrap(spans: Vec<Span>, room: usize) -> Vec<Vec<Span>> {
    let (mut rows, mut used) = (vec![Vec::new()], 0);
    for span in spans {
        let mut rest = span.text.as_str();
        while !rest.is_empty() {
            if used == room { rows.push(Vec::new()); used = 0; }
            let cut = rest.char_indices().nth(room - used).map_or(rest.len(), |(i, _)| i);
            let (now, later) = rest.split_at(cut);
            used += now.chars().count();
            if let Some(row) = rows.last_mut() { row.push(Span { text: now.into(), tone: span.tone }); }
            rest = later;
        }
    }
    rows
}

/// The rows of the lines in view. Only a line that changed is written out again.
#[derive(Default)]
pub(crate) struct Page {
    of: Option<(bool, Look, usize)>,
    blocks: VecDeque<Block>,
    count: usize,
}
struct Block { number: u64, stamp: u64, rows: Vec<Vec<Span>> }

impl Page {
    pub(crate) fn count(&self) -> usize { self.count }

    /// Takes over the lines of a stream, and gives the number of rows that came at the end.
    pub(crate) fn follow(&mut self, usb: bool, stream: &Stream, look: Look, columns: usize) -> usize {
        let fresh = self.of != Some((usb, look, columns));
        if fresh { *self = Self { of: Some((usb, look, columns)), ..Self::default() }; }
        let first = stream.lines.front().map_or(u64::MAX, |line| line.number);
        while self.blocks.front().is_some_and(|block| block.number < first) { self.blocks.pop_front(); }
        self.blocks.truncate(stream.lines.len());
        let kept: usize = self.blocks.iter().map(|block| block.rows.len()).sum();
        for (i, line) in stream.lines.iter().enumerate() {
            if self.blocks.get(i).is_some_and(|block| block.stamp == line.stamp) { continue; }
            let block = Block { number: line.number, stamp: line.stamp, rows: line.rows(look, columns) };
            if let Some(old) = self.blocks.get_mut(i) { *old = block; } else { self.blocks.push_back(block); }
        }
        self.count = self.blocks.iter().map(|block| block.rows.len()).sum();
        if fresh { 0 } else { self.count.saturating_sub(kept) }
    }

    /// The rows from the `from`th on, each with the number of its line.
    pub(crate) fn rows(&self, from: usize) -> impl Iterator<Item = (u64, &[Span])> {
        self.blocks.iter().flat_map(|block| block.rows.iter().map(|row| (block.number, row.as_slice()))).skip(from)
    }
}

/// The text view of the instrument: both layouts show this one.
#[derive(Default)]
pub(crate) struct SerialAscii {
    pub source: Source,
    pub look: Look,
    /// The USB device is a serial port now.
    pub usb_active: bool,
    /// The line that was clicked last.
    pub chosen: Option<u64>,
    bus: Stream,
    usb: Stream,
    /// What the view keeps showing while it is paused.
    held: Option<Stream>,
    seen: Weak<Record>,
    usb_seen: u64,
}

impl SerialAscii {
    pub(crate) fn shows_usb(&self) -> bool { match self.source { Source::Auto => self.usb_active, Source::Bus => false, Source::Usb => true } }

    fn live(&self) -> &Stream { if self.shows_usb() { &self.usb } else { &self.bus } }

    pub(crate) fn shown(&self) -> &Stream { self.held.as_ref().unwrap_or_else(|| self.live()) }

    pub(crate) fn paused(&self) -> bool { self.held.is_some() }

    /// The lines that came since the pause.
    pub(crate) fn waiting(&self) -> u64 { self.held.as_ref().map_or(0, |held| self.live().next.saturating_sub(held.next)) }

    pub(crate) fn pause(&mut self, on: bool) { self.held = on.then(|| self.live().clone()); }

    /// Changes what is shown. A paused view holds the present lines of its new source.
    pub(crate) fn turn(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.shows_usb();
        change(self);
        if self.shows_usb() != before {
            self.chosen = None;
            if self.paused() { self.pause(true); }
        }
    }

    pub(crate) fn clear(&mut self) {
        if self.shows_usb() { self.usb.clear(); } else { self.bus.clear(); }
        if self.paused() { self.pause(true); }
        self.chosen = None;
    }

    /// Adds the bytes and faults of a record that was not seen before.
    pub(crate) fn add(&mut self, record: &Arc<Record>) {
        if self.seen.ptr_eq(&Arc::downgrade(record)) { return; }
        self.seen = Arc::downgrade(record);
        let spec = record.config.protocol.spec();
        self.bus.part();
        // Only the end of a long record fits.
        let events = record.events();
        let first = events.len().saturating_sub(BYTES);
        self.bus.dropped += events[..first].iter().map(|e| bytes(e).1 as u64).sum::<u64>();
        for (event, e) in events.iter().enumerate().skip(first) {
            let (word, count) = bytes(e);
            let badge = badge(e.error);
            let item = Item { lane: e.lane, tag: spec.lane(e.lane), time: record.time(e.start), end: record.time(e.end),
                place: Some(Place { hardware: record.hardware, event }) };
            for (i, &byte) in word[8 - count.max(1)..].iter().enumerate().take(count) { self.bus.push(&item, Some(byte), if i + 1 == count { badge } else { "" }); }
            if count == 0 && !badge.is_empty() { self.bus.push(&item, None, badge); }
        }
    }

    /// Adds what the USB serial device sent and received since the last call: the end of its
    /// log, which has `total` bytes so far.
    pub(crate) fn add_usb<'a>(&mut self, log: impl Iterator<Item = (bool, &'a [u8])> + Clone, total: u64, time: f64) {
        let new = total.wrapping_sub(std::mem::replace(&mut self.usb_seen, total));
        if new == 0 { return; }
        let kept: u64 = log.clone().map(|(_, bytes)| bytes.len() as u64).sum();
        self.usb.dropped += new.saturating_sub(kept);
        let old = kept.saturating_sub(new) as usize;
        for (sent, byte) in log.flat_map(|(sent, bytes)| bytes.iter().map(move |b| (sent, *b))).skip(old) {
            let (lane, tag) = if sent { (0, "TX") } else { (1, "RX") };
            self.usb.push(&Item { lane, tag, time, end: time, place: None }, Some(byte), "");
        }
    }

    /// The lines shown, as text to paste.
    pub(crate) fn copy(&self) -> String {
        let look = Look { wrap: false, ..self.look };
        let mut text = String::new();
        for row in self.shown().lines.iter().flat_map(|line| line.rows(look, usize::MAX)) {
            let from = text.len();
            for span in row { text.push_str(&span.text); }
            text.truncate(from + text[from..].trim_end().len());
            text.push('\n');
        }
        text
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{bus_decode::{Config, PinSource, Protocol}, bus_measure::tests::{i2c, record}};

    const BIT: usize = 5;

    /// The levels of an 8N1 line. The characters named in `broken` have no stop bit.
    pub(crate) fn uart(text: &[u8], broken: &[usize]) -> Vec<u16> {
        let mut levels = vec![1u16; 4 * BIT];
        for (i, &byte) in text.iter().enumerate() {
            let frame = u16::from(byte) << 1 | if broken.contains(&i) { 0 } else { 0x200 };
            levels.extend((0..10 * BIT).map(|n| frame >> (n / BIT) & 1));
            levels.extend([1; 2 * BIT]);
        }
        levels.extend([1; 4 * BIT]);
        levels
    }
    fn config(rx: bool) -> Config {
        let mut c = Config::new(Protocol::Uart);
        c.set("baud", 200_000).unwrap();
        if rx { c.pins[1] = PinSource::Logic(1); }
        c
    }
    fn plain(mode: Mode) -> Look { Look { mode, times: false, wrap: false } }
    fn shown(view: &SerialAscii, look: Look, columns: usize) -> Vec<String> {
        view.shown().lines.iter().flat_map(|line| line.rows(look, columns)).map(|row| row.iter().map(|span| span.text.as_str()).collect::<String>().trim_end().to_owned()).collect()
    }
    fn of(text: &[u8], broken: &[usize]) -> SerialAscii {
        let mut view = SerialAscii::default();
        view.add(&Arc::new(record(config(false), uart(text, broken), 1e-6)));
        view
    }

    #[test]
    fn every_line_end_splits_once_and_tabs_and_controls_show() {
        let view = of(b"boot\r\nok\nold\rnext\r\n\r\na\tb\x07\xff\xc2\xb5", &[]);
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["TX boot", "TX ok", "TX old", "TX next", "TX", "TX a    b<0x07><0xFF>µ"]);
        assert_eq!(shown(&view, plain(Mode::Escaped), 200)[..3], ["TX boot\\r\\n", "TX ok\\n", "TX old\\r"]);
        assert_eq!(shown(&view, plain(Mode::Escaped), 200)[5], "TX a\\tb\\x07\\xFF\\xC2\\xB5");
    }

    #[test]
    fn terminal_colours_become_tones_and_leave_no_codes() {
        let view = of(b"\x1b[1;31mERR\x1b[0m t=\x1b[36m21\x1b[2K\nstill\x1b[38;5;32m\x1b[m done \x1b[3", &[]);
        let rows: Vec<_> = view.shown().lines.iter().map(|line| line.text()).collect();
        let span = |text: &str, tone| Span { text: text.into(), tone };
        assert_eq!(rows[0], [span("ERR", Tone::Red), span(" t=", Tone::Plain), span("21", Tone::Cyan)]);
        // The colour goes on in the next line. A sequence that never ends shows as it came.
        assert_eq!(rows[1], [span("still", Tone::Cyan), span(" done ", Tone::Plain), span("<0x1B>", Tone::Dim), span("[3", Tone::Plain)]);
        for (code, tone) in [("32", Tone::Green), ("93", Tone::Amber), ("34", Tone::Blue), ("35", Tone::Magenta), ("90", Tone::Dim), ("48;2;31;32;33", Tone::Plain)] {
            assert_eq!(color(code.as_bytes(), Tone::Plain), tone, "{code}");
        }
        assert_eq!(escape(b"\x1b]0;title\x07x"), Escape::Other(10));
        assert_eq!((escape(b"\x1b[31\n"), escape(b"\x1b")), (Escape::None, Escape::Cut));
    }

    #[test]
    fn faults_stand_where_they_happened() {
        let view = of(b"temp 21C\r\n", &[5]);
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["TX temp 2[FE]1C"]);
        assert_eq!(shown(&view, plain(Mode::Hex), 200), ["TX 74 65 6D 70 20 32 31 43  0D 0A                   temp 21C·· [FE]"]);
        let mut c = config(false);
        c.set("parity", 1).unwrap();
        // Without a parity bit the stop bit is read as one: right for an odd number of ones.
        let mut view = SerialAscii::default();
        view.add(&Arc::new(record(c, uart(b"A", &[]), 1e-6)));
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["TX A[PE]"]);
        assert_eq!(["parity + framing", "break", "CRC-16", "capture ended", ""].map(badge), ["[PE][FE]", "[BRK]", "[ERR]", "[CUT]", ""]);
        // A device that does not answer has no byte to show.
        let mut view = SerialAscii::default();
        view.add(&Arc::new(record(Config::new(Protocol::I2c), i2c(&[&[0x78]], false), 1e-6)));
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["[NACK]"]);
    }

    #[test]
    fn hex_rows_have_16_bytes_or_8_where_the_view_is_narrow() {
        let view = of(b"0123456789abcdefXYZ", &[]);
        let rows = shown(&view, plain(Mode::Hex), 80);
        assert_eq!(rows, ["TX 30 31 32 33 34 35 36 37  38 39 61 62 63 64 65 66 0123456789abcdef", "   58 59 5A                                         XYZ"]);
        assert_eq!(shown(&view, plain(Mode::Hex), 50).len(), 3);
        // The rows after the first of a long line stand under its text.
        assert_eq!(shown(&view, Look { wrap: true, ..plain(Mode::Ascii) }, 13), ["TX 0123456789", "   abcdefXYZ"]);
    }

    #[test]
    fn both_directions_keep_their_own_lines_and_times() {
        let (tx, rx) = (uart(b"ping\n", &[]), uart(b"pong\n", &[]));
        let words = tx.iter().chain(&vec![1; 100]).zip(vec![1; 100].iter().chain(&rx)).map(|(a, b)| a | b << 1).collect();
        let mut view = SerialAscii::default();
        let r = Arc::new(record(config(true), words, 1e-6));
        view.add(&r);
        view.add(&r);
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["TX ping", "RX pong"]);
        assert_eq!(shown(&view, Look { times: true, ..plain(Mode::Ascii) }, 200), ["+20.00 µs  TX ping", "+120.0 µs  RX pong"].map(|s| format!(" {s}")));
        assert_eq!((stamp(-0.0032), stamp(0.0124)), ("−3.200 ms".into(), "+12.40 ms".into()));
        // A line knows its first event and how long it took.
        let line = view.shown().line(1).unwrap();
        let place = line.place.unwrap();
        assert_eq!((place.hardware, r.time(r.events()[place.event].start)), (r.hardware, line.time));
        assert_eq!((r.events()[place.event].lane, r.events()[place.event].value), (1, Some(u64::from(b'p'))));
        assert!(line.end > line.time && view.shown().line(2).is_none());
    }

    #[test]
    fn other_buses_give_their_data_bytes_only() {
        let mut view = SerialAscii::default();
        view.add(&Arc::new(record(Config::new(Protocol::I2c), i2c(&[b"\x78Hi", b"\x78 there\n"], true), 1e-6)));
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["Hi there"]);
        // SPI mode 0: clock on D0, MOSI on D1, MISO on D2, select on D3 low.
        let mut c = Config::new(Protocol::Spi);
        for (spec, pin) in c.protocol.spec().pins.iter().zip(&mut c.pins) {
            *pin = match spec.name { "MOSI" => PinSource::Logic(1), "MISO" => PinSource::Logic(2), "CLK" => PinSource::Logic(0), "CS" => PinSource::Logic(3), _ => PinSource::Unassigned };
        }
        let mut words = vec![8u16; 10];
        for (out, back) in b"get".iter().zip(b"yes") {
            for bit in (0..8).rev() {
                let level = u16::from(out >> bit & 1) << 1 | u16::from(back >> bit & 1) << 2;
                words.extend([level, level, level | 1, level | 1]);
            }
        }
        words.extend([0, 8, 8, 8]);
        let mut view = SerialAscii::default();
        view.add(&Arc::new(record(c, words, 1e-6)));
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["MOSI   get", "MISO   yes"]);
        let wide = Event::new(0, 1, Kind::Data).value(0x4869, 16);
        assert_eq!((&bytes(&wide).0[6..], bytes(&wide).1, bytes(&Event::new(0, 1, Kind::Id).value(5, 8)).1), (&b"Hi"[..], 2, 0));
    }

    #[test]
    fn a_stream_keeps_its_end_and_counts_what_it_drops() {
        let item = Item { lane: 0, tag: "TX", time: 0., end: 0., place: None };
        let mut s = Stream::default();
        for i in 0..3000u32 { for b in format!("{i}\n").bytes() { s.push(&item, Some(b), ""); } }
        assert_eq!((s.len(), s.line(2999).unwrap().bytes.as_slice(), s.line(1975).is_none()), (LINES, &b"2999\n"[..], true));
        let given: u64 = (0..3000 - LINES).map(|i| format!("{i}\n").len() as u64).sum();
        assert_eq!(s.dropped, given);
        // Without line ends the bytes are the limit, and so are faults without any byte.
        for _ in 0..200_000 { s.push(&item, Some(b'x'), ""); }
        assert!(s.weight <= BYTES && s.lines.iter().all(|l| l.bytes.len() <= LINE_BYTES) && s.weight == s.lines.iter().map(Line::weight).sum::<usize>());
        for _ in 0..200_000 { s.push(&item, None, "[NACK]"); }
        assert!(s.weight <= BYTES && s.weight == s.lines.iter().map(Line::weight).sum::<usize>());
        // An escape sequence is not cut in two.
        let mut s = Stream::default();
        for b in [b"y".repeat(LINE_BYTES - 2).as_slice(), b"\x1b[31mred"].concat() { s.push(&item, Some(b), ""); }
        assert_eq!((s.line(0).unwrap().bytes.len(), s.line(1).unwrap().text()), (LINE_BYTES + 3, vec![Span { text: "red".into(), tone: Tone::Red }]));
    }

    #[test]
    fn a_pause_holds_the_picture_and_loses_nothing() {
        let mut view = of(b"one\n", &[]);
        view.pause(true);
        view.add(&Arc::new(record(config(false), uart(b"two\nthree\n", &[]), 1e-6)));
        assert_eq!((shown(&view, plain(Mode::Ascii), 200), view.waiting()), (vec!["TX one".to_owned()], 2));
        view.pause(false);
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["TX one", "TX two", "TX three"]);
        view.look = plain(Mode::Ascii);
        assert_eq!(view.copy(), "TX one\nTX two\nTX three\n");
        view.pause(true);
        view.clear();
        assert_eq!((view.shown().len(), view.waiting()), (0, 0));
    }

    #[test]
    fn usb_serial_takes_over_while_it_is_there() {
        let mut view = of(b"bus\n", &[]);
        let log = [(false, &b"log"[..]), (true, b"AT\r"), (false, b"OK\r\n")];
        view.add_usb(log[..2].iter().copied(), 6, 0.);
        view.add_usb(log[1..].iter().copied(), 10, 0.5);
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["TX bus"]);
        view.turn(|v| v.usb_active = true);
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["RX logOK", "TX AT"]);
        view.turn(|v| v.source = Source::Bus);
        assert_eq!(shown(&view, plain(Mode::Ascii), 200), ["TX bus"]);
        // Bytes that left the log before they were read are counted.
        view.add_usb([(false, &b"z"[..])].into_iter(), 20, 1.);
        assert_eq!(view.usb.dropped, 9);
    }

    #[test]
    fn a_page_writes_only_changed_lines_and_keeps_count_of_its_rows() {
        let item = Item { lane: 0, tag: "", time: 0., end: 0., place: None };
        let (mut s, mut page) = (Stream::default(), Page::default());
        let look = Look { wrap: true, ..plain(Mode::Ascii) };
        for b in b"first line\nsecond" { s.push(&item, Some(*b), ""); }
        assert_eq!((page.follow(false, &s, look, 8), page.count()), (0, 3));
        for b in b" line\nx" { s.push(&item, Some(*b), ""); }
        assert_eq!((page.follow(false, &s, look, 8), page.count()), (2, 5));
        assert_eq!(page.rows(3).map(|(line, row)| (line, row[0].text.trim())).collect::<Vec<_>>(), [(1, ""), (2, "x")]);
        assert_eq!(page.follow(false, &s, look, 8), 0);
        s.clear();
        s.push(&item, Some(b'n'), "");
        page.follow(false, &s, look, 8);
        assert_eq!(page.rows(0).map(|(line, _)| line).collect::<Vec<_>>(), [3]);
        for _ in 0..2 * LINES { s.push(&item, Some(b'\n'), ""); }
        page.follow(false, &s, look, 8);
        assert_eq!((page.count(), page.blocks.front().unwrap().number), (LINES, s.lines[0].number));
    }
}
