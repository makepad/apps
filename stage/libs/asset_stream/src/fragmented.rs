//! Exact PCM and independently decodable pictures in a recording's durable prefix.

use crate::reader::ReaderError;
use makepad_mp4_index::{locate_moov, parse_box_header, sample_to_annex_b, Fragments, SampleAt, HNS_PER_SECOND, MAX_MOOV_BYTES};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub(crate) struct FragmentedFile<R = File> {
    file: R,
    index: Fragments,
    video: Option<usize>,
    pcm: Option<usize>,
    sets: Vec<u8>,
    nal_length_size: u8,
    sample: Vec<u8>,
    annex_b: Vec<u8>,
}

fn index_error(error: impl std::fmt::Display) -> ReaderError {
    ReaderError::Index(error.to_string())
}

fn read_at(file: &mut (impl Read + Seek), offset: u64, out: &mut [u8]) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(out)
}

fn read_bytes(file: &mut (impl Read + Seek), offset: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0; len];
    read_at(file, offset, &mut buf).map_err(|error| error.to_string())?;
    Ok(buf)
}

/// Walk boxes by their declared extents. Child boxes start after the fixed
/// fields of the sample description or sample entry.
fn find_box<'a>(mut boxes: &'a [u8], kind: &[u8; 4]) -> Result<Option<&'a [u8]>, ReaderError> {
    while !boxes.is_empty() {
        let header = parse_box_header(boxes, 0).map_err(index_error)?;
        let size = header.size.unwrap_or(boxes.len() as u64);
        let size = usize::try_from(size).map_err(index_error)?;
        let payload = boxes.get(header.header_len as usize..size).ok_or_else(|| index_error("sample entry extent"))?;
        if &header.kind == kind {
            return Ok(Some(payload));
        }
        boxes = &boxes[size..];
    }
    Ok(None)
}

/// Read the two counted arrays in an AVCDecoderConfigurationRecord.
fn avc_sets(config: &[u8]) -> Result<(Vec<u8>, u8), ReaderError> {
    let err = || index_error("invalid avcC parameter sets");
    let mut data = config.get(6..).ok_or_else(err)?;
    let length = (config[4] & 3) + 1;
    if !matches!(length, 1 | 2 | 4) {
        return Err(index_error("invalid avcC NAL length size"));
    }
    let mut sets = Vec::new();
    let mut count = config[5] & 31;
    for group in 0..2 {
        if group == 1 {
            let (&pps_count, rest) = data.split_first().ok_or_else(err)?;
            count = pps_count;
            data = rest;
        }
        if count == 0 { return Err(err()); }
        for _ in 0..count {
            let (size, rest) = data.split_first_chunk::<2>().ok_or_else(err)?;
            let (nal, rest) = rest.split_at_checked(u16::from_be_bytes(*size) as usize).ok_or_else(err)?;
            if nal.is_empty() { return Err(err()); }
            sets.extend_from_slice(&[0, 0, 0, 1]);
            sets.extend_from_slice(nal);
            data = rest;
        }
    }
    Ok((sets, length))
}

impl FragmentedFile {
    pub fn open(path: &Path, bytes: u64) -> Result<Self, ReaderError> {
        Self::from_reader(File::open(path).map_err(index_error)?, bytes)
    }
}

impl<R: Read + Seek> FragmentedFile<R> {
    fn from_reader(mut file: R, bytes: u64) -> Result<Self, ReaderError> {
        let moov = locate_moov(bytes, &mut |pos, len| read_bytes(&mut file, pos, (len as u64).min(bytes - pos) as usize))
            .map_err(index_error)?;
        let size = moov.size.unwrap_or(bytes - moov.offset);
        let end = moov.offset.checked_add(size).filter(|end| *end <= bytes).ok_or_else(|| index_error("moov past durable end"))?;
        let len = size - moov.header_len;
        if len > MAX_MOOV_BYTES {
            return Err(ReaderError::OverLimit("moov size"));
        }
        let init = read_bytes(&mut file, end - len, len as usize).map_err(index_error)?;
        let index = Fragments::new(&init, end).map_err(index_error)?;
        let (mut video, mut pcm) = (None, None);
        let (mut sets, mut nal_length_size) = (Vec::new(), 0);
        for (i, track) in index.tracks.iter().enumerate() {
            let entries = track.stsd.get(16..).ok_or_else(|| index_error("missing sample descriptions"))?;
            if video.is_none() && &track.handler == b"vide" {
                if let Some(entry) = find_box(entries, b"avc1")? {
                    if track.timescale != HNS_PER_SECOND as u32 {
                        return Err(ReaderError::Unsupported("fragmented video timescale"));
                    }
                    let children = entry.get(78..).ok_or_else(|| index_error("short avc1 entry"))?;
                    let config = find_box(children, b"avcC")?.ok_or_else(|| index_error("missing avcC"))?;
                    (sets, nal_length_size) = avc_sets(config)?;
                    video = Some(i);
                }
            }
            if pcm.is_none() {
                if let Some(entry) = find_box(entries, b"ipcm")? {
                    let children = entry.get(28..).ok_or_else(|| index_error("short ipcm entry"))?;
                    let config = find_box(children, b"pcmC")?.ok_or_else(|| index_error("missing pcmC"))?;
                    if entry[16..20] != [0, 2, 0, 16] || config.get(..6) != Some(&[0, 0, 0, 0, 1, 16]) {
                        return Err(ReaderError::Unsupported("fragmented PCM format"));
                    }
                    pcm = Some(i);
                }
            }
        }
        let mut opened = Self { file, index, video, pcm, sets, nal_length_size, sample: Vec::new(), annex_b: Vec::new() };
        opened.grow(bytes)?;
        Ok(opened)
    }

    pub fn grow(&mut self, bytes: u64) -> Result<(), ReaderError> {
        if bytes > self.index.end() {
            self.index.extend(bytes, &mut |pos, len| read_bytes(&mut self.file, pos, len)).map_err(index_error)?;
        }
        Ok(())
    }

    pub fn read_pcm(&mut self, start: u64, max: usize, out: &mut Vec<[i16; 2]>) -> Result<usize, ReaderError> {
        out.clear();
        let Some(i) = self.pcm else { return Ok(0) };
        let track = &self.index.tracks[i];
        let mut pos = start;
        let first = track.runs.partition_point(|run| run.time <= pos).saturating_sub(1);
        for run in &track.runs[first..] {
            if pos < run.time || out.len() == max { break; }
            if run.count == 0 { continue; }
            if run.listed.is_some() || run.duration != 1 || run.size != 4 {
                return Err(ReaderError::Unsupported("fragmented PCM run format"));
            }
            let skip = pos - run.time;
            if skip >= u64::from(run.count) { continue; }
            let count = (run.count as usize - skip as usize).min(max - out.len());
            let offset = run.offset + skip * 4; // The index checked the entire run's byte extent.
            self.sample.resize(count * 4, 0);
            read_at(&mut self.file, offset, &mut self.sample).map_err(index_error)?;
            out.extend(self.sample.chunks_exact(4).map(|s| [i16::from_le_bytes([s[0], s[1]]), i16::from_le_bytes([s[2], s[3]])]));
            pos += count as u64;
        }
        Ok(out.len())
    }

    pub fn pcm_rate(&self) -> Option<u32> {
        Some(self.index.tracks[self.pcm?].timescale)
    }

    /// Called at a hole, after read_pcm returned zero frames.
    pub fn next_pcm_start(&self, pos: u64) -> Option<u64> {
        let runs = &self.index.tracks[self.pcm?].runs;
        let first = runs.partition_point(|run| run.time <= pos);
        runs[first..].iter().find(|run| run.count != 0).map(|run| run.time)
    }

    pub fn picture_at(&self, time_100ns: i64) -> Option<(SampleAt, Option<SampleAt>)> {
        let track = &self.index.tracks[self.video?];
        let at = track.sample_at(u64::try_from(time_100ns).ok()?)?;
        Some((at, track.next(&at)))
    }

    pub fn access_unit(&mut self, at: &SampleAt) -> Result<&[u8], ReaderError> {
        if !at.sync {
            return Err(ReaderError::Unsupported("fragmented picture requires a keyframe"));
        }
        if at.offset.checked_add(u64::from(at.size)).is_none_or(|end| end > self.index.end()) {
            return Err(index_error("picture outside indexed file"));
        }
        self.sample.resize(at.size as usize, 0);
        read_at(&mut self.file, at.offset, &mut self.sample).map_err(index_error)?;
        self.annex_b.clear();
        self.annex_b.extend_from_slice(&self.sets);
        sample_to_annex_b(&self.sample, self.nal_length_size, &mut self.annex_b).map_err(index_error)?;
        Ok(&self.annex_b)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use makepad_mp4_write::{FragmentWriter, TrackKind, TrackSpec};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(crate) const FRAMES: u64 = 4800;
    pub(crate) const STEP: u64 = 250_000;
    pub(crate) const WIDTH: u16 = 64;
    pub(crate) const HEIGHT: u16 = 48;

    pub(crate) struct Recording {
        pub path: PathBuf,
        pub ends: [u64; 3],
    }

    impl Drop for Recording {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    pub(crate) fn recording(avcc: Vec<u8>, samples: &[Vec<u8>]) -> Recording {
        let mut writer = FragmentWriter::new(vec![
            TrackSpec { kind: TrackKind::Avc { width: WIDTH, height: HEIGHT, avcc }, timescale: 10_000_000, enabled: true, alternate_group: 0 },
            TrackSpec { kind: TrackKind::Pcm { channels: 2, bits: 16 }, timescale: 48_000, enabled: true, alternate_group: 0 },
        ]).unwrap();
        let mut bytes = Vec::new();
        writer.init(&mut bytes);
        let mut ends = [0; 3];
        for (i, end) in ends.iter_mut().enumerate() {
            for n in i * 4..i * 4 + 4 {
                writer.push(0, &samples[n], n as u64 * STEP).unwrap();
            }
            let mut pcm = Vec::new();
            for n in i as u64 * FRAMES..(i + 1) as u64 * FRAMES {
                pcm.extend_from_slice(&(n as i16).to_le_bytes());
                pcm.extend_from_slice(&(-(n as i16)).to_le_bytes());
            }
            writer.push_uniform(1, &pcm, FRAMES as u32).unwrap();
            let fragments = i as u64 + 1;
            writer.finish_fragment(bytes.len() as u64, &[fragments * 4 * STEP, fragments * FRAMES], &mut bytes).unwrap();
            *end = bytes.len() as u64;
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("stage-fragmented-{}-{}.mp4", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&path, bytes).unwrap();
        Recording { path, ends }
    }

    const SPS: &[u8] = &[0x67, 66, 0, 30, 0xda, 0x79, 1, 2, 3];
    const PPS: &[u8] = &[0x68, 6, 7, 8];

    fn synthetic() -> Recording {
        let avcc = makepad_platform::video_file::annex_b::avc_decoder_config(&[SPS], &[PPS]).unwrap();
        let samples = (0..12).map(|n| {
            let mut sample = vec![0, 0, 0, 32, 0x65];
            sample.resize(36, n);
            sample
        }).collect::<Vec<_>>();
        recording(avcc, &samples)
    }

    fn assert_pcm(file: &mut FragmentedFile<impl Read + Seek>, start: u64, max: usize, count: usize) {
        let mut frames = vec![[0, 1]];
        assert_eq!(file.read_pcm(start, max, &mut frames).unwrap(), count);
        assert_eq!(frames.len(), count);
        for (i, frame) in frames.iter().enumerate() {
            let n = (start + i as u64) as i16;
            assert_eq!(*frame, [n, -n], "PCM frame {n}");
        }
    }

    #[test]
    fn exact_sound_reads_from_the_fragments() {
        let rec = synthetic();
        let mut file = FragmentedFile::open(&rec.path, rec.ends[2]).unwrap();
        assert_pcm(&mut file, 4790, 20, 20);
        assert_pcm(&mut file, 14399, 8, 1);
    }

    struct CountReads {
        file: File,
        pos: u64,
        furthest: u64,
    }

    impl Read for CountReads {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.furthest = self.furthest.max(self.pos + buf.len() as u64);
            let n = self.file.read(buf)?;
            self.pos += n as u64;
            Ok(n)
        }
    }

    impl Seek for CountReads {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.pos = self.file.seek(pos)?;
            Ok(self.pos)
        }
    }

    #[test]
    fn a_reader_follows_the_growing_file() {
        let rec = synthetic();
        let counted = CountReads { file: File::open(&rec.path).unwrap(), pos: 0, furthest: 0 };
        let mut file = FragmentedFile::from_reader(counted, rec.ends[0]).unwrap();
        assert_pcm(&mut file, 0, 9600, 4800);
        assert_pcm(&mut file, 4800, 1, 0);
        let (last, next) = file.picture_at(999_999).unwrap();
        assert!(next.is_none());
        assert!(file.access_unit(&last).unwrap().ends_with(&[3; 31]));
        assert!(file.picture_at(1_000_000).is_none());
        assert_eq!(file.file.furthest, rec.ends[0]);
        file.grow(rec.ends[1]).unwrap();
        assert_pcm(&mut file, 4800, 9600, 4800);
        assert!(file.picture_at(1_000_000).is_some());
        assert!(file.picture_at(2_000_000).is_none());
        assert_eq!(file.file.furthest, rec.ends[1]);
    }

    #[test]
    fn the_picture_at_a_time_is_its_sample() {
        let rec = synthetic();
        let mut file = FragmentedFile::open(&rec.path, rec.ends[1]).unwrap();
        let (at, next) = file.picture_at(600_000).unwrap();
        assert_eq!((at.time, next.unwrap().time), (2 * STEP, 3 * STEP));
        let prefix = &[0, 0, 0, 1][..];
        let expected = [prefix, SPS, prefix, PPS, prefix, &[0x65], &[2; 31]].concat();
        assert_eq!(file.access_unit(&at).unwrap(), expected);
        let (at, next) = file.picture_at(750_000).unwrap();
        assert_eq!((at.time, next.unwrap().time), (3 * STEP, 4 * STEP));
        let (last, next) = file.picture_at(1_999_999).unwrap();
        assert_eq!(last.time, 7 * STEP);
        assert!(next.is_none());
    }
}
