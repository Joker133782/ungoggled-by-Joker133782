//! Wraps a raw Annex-B H.264 recording into an MP4 file, without re-encoding.
//!
//! A raw `.h264` file has no container and no timing; the goggles' own timing
//! information cannot be trusted either (their stream says 30 fps whatever it
//! really is), and GStreamer's `mp4mux` refuses such input ("Buffer has no
//! PTS"). So the frame rate is a number we are given (the one measured while
//! the picture arrived) and the file is written here: one track, one chunk,
//! constant frame duration, in decode order (the goggles send no B-frames).
//!
//! Two passes over the file keep the memory small whatever its size: the
//! first finds the pictures and their sizes (and the parameter sets), the
//! second writes them out behind a header that is already complete.
use anyhow::{Context, Result, bail};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const CHUNK: usize = 1 << 20;

/// Splits an Annex-B byte stream into NAL units (without start codes and
/// without the zero bytes that precede the next start code).
struct Nals<R: Read> {
    reader: R,
    buf: Vec<u8>,
    /// What is left to read starts here; `buf[..pos]` is consumed.
    pos: usize,
    /// `pos` is right after a start code (inside a NAL unit).
    synced: bool,
    eof: bool,
}
impl<R: Read> Nals<R> {
    fn new(reader: R) -> Self {
        Self {
            reader,
            buf: Vec::new(),
            pos: 0,
            synced: false,
            eof: false,
        }
    }
    /// Reads one more chunk, first dropping what is consumed.
    fn fill(&mut self) -> std::io::Result<()> {
        self.buf.drain(..self.pos);
        self.pos = 0;
        let old = self.buf.len();
        self.buf.resize(old + CHUNK, 0);
        let n = self.reader.read(&mut self.buf[old..])?;
        self.buf.truncate(old + n);
        self.eof = n == 0;
        Ok(())
    }
    /// Offset (from `pos`) of the next `00 00 01` at or after `from`.
    fn find(&self, from: usize) -> Option<usize> {
        self.buf[self.pos..]
            .get(from..)?
            .windows(3)
            .position(|w| w == [0, 0, 1])
            .map(|i| from + i)
    }
    fn unread(&self) -> usize {
        self.buf.len() - self.pos
    }
    fn next_nal(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        if !self.synced {
            let mut from = 0;
            loop {
                if let Some(i) = self.find(from) {
                    self.pos += i + 3;
                    self.synced = true;
                    break;
                }
                if self.eof {
                    return Ok(None);
                }
                // Nothing useful before the first start code (keep two bytes: a
                // start code may straddle two chunks).
                self.pos = self.buf.len().saturating_sub(2);
                from = 0;
                self.fill()?;
            }
        }
        let mut from = 0;
        loop {
            if let Some(i) = self.find(from) {
                let mut end = i;
                while end > 0 && self.buf[self.pos + end - 1] == 0 {
                    end -= 1;
                }
                let nal = self.buf[self.pos..self.pos + end].to_vec();
                self.pos += i + 3;
                // Empty between two start codes: the caller skips it.
                return Ok(Some(nal));
            }
            if self.eof {
                let mut end = self.unread();
                while end > 0 && self.buf[self.pos + end - 1] == 0 {
                    end -= 1;
                }
                let nal = self.buf[self.pos..self.pos + end].to_vec();
                self.buf.clear();
                self.pos = 0;
                self.synced = false;
                return Ok((!nal.is_empty()).then_some(nal));
            }
            from = self.unread().saturating_sub(2);
            self.fill()?;
        }
    }
}

/// One picture as it will be stored: what to keep of it and whether decoding
/// can start there.
#[derive(Default)]
struct Picture {
    size: u64,
    idr: bool,
    has_slice: bool,
    any: bool,
}

/// Walks the pictures of a stream, telling for every NAL unit which picture
/// (counted from 0) it belongs to.
#[derive(Default)]
struct Pictures {
    index: i64,
    has_slice: bool,
}
impl Pictures {
    /// The picture this NAL unit belongs to. A picture starts at an access
    /// unit delimiter, at parameter sets or SEI after a slice, or at a slice
    /// that begins at the first macroblock after another slice.
    fn place(&mut self, nal: &[u8]) -> i64 {
        let kind = nal[0] & 31;
        let first_mb_zero = nal.get(1).is_some_and(|b| b & 0x80 != 0);
        let starts = match kind {
            9 => true,
            6..=8 => self.has_slice,
            1 | 5 => self.has_slice && first_mb_zero,
            _ => false,
        };
        if starts {
            self.index += 1;
            self.has_slice = false;
        }
        if matches!(kind, 1 | 5) {
            self.has_slice = true;
        }
        self.index
    }
}

/// Not part of a sample: access unit delimiters, end of sequence/stream, filler.
fn dropped(kind: u8) -> bool {
    matches!(kind, 9..=12)
}

struct Scan {
    sizes: Vec<u32>,
    sync: Vec<u32>,
    first_kept: i64,
    last_kept: i64,
    sps: Vec<u8>,
    pps: Vec<u8>,
    payload: u64,
}

fn scan(path: &Path) -> Result<Scan> {
    let mut nals = Nals::new(File::open(path).with_context(|| format!("{}", path.display()))?);
    let mut places = Pictures::default();
    let mut current = Picture::default();
    let mut current_index = -1_i64;
    let mut pictures: Vec<(i64, Picture)> = Vec::new();
    let (mut sps, mut pps) = (Vec::new(), Vec::new());
    while let Some(nal) = nals.next_nal()? {
        if nal.is_empty() {
            continue;
        }
        let index = places.place(&nal);
        if index != current_index {
            // A group of parameter sets with no slice behind it (a file that
            // ends right after them) is no picture.
            if current.any && current.has_slice {
                pictures.push((current_index, std::mem::take(&mut current)));
            }
            current = Picture::default();
            current_index = index;
        }
        let kind = nal[0] & 31;
        if kind == 7 && sps.is_empty() {
            sps = nal.clone();
        }
        if kind == 8 && pps.is_empty() {
            pps = nal.clone();
        }
        if matches!(kind, 1 | 5) {
            current.has_slice = true;
            current.idr |= kind == 5;
        }
        if !dropped(kind) {
            current.size += 4 + nal.len() as u64;
            current.any = true;
        }
    }
    if current.any && current.has_slice {
        pictures.push((current_index, current));
    }
    // Decoding can only start at an IDR picture: whatever comes before the
    // first one (a flight recorded from the middle of a stream) is left out.
    let first = pictures
        .iter()
        .position(|(_, p)| p.idr && p.has_slice)
        .context("There is no complete picture in this recording")?;
    if sps.is_empty() || pps.is_empty() {
        bail!("The recording has no stream parameters (SPS/PPS)");
    }
    let kept = &pictures[first..];
    let sizes: Vec<u32> = kept
        .iter()
        .map(|(_, p)| u32::try_from(p.size).context("A picture is far too big"))
        .collect::<Result<_>>()?;
    let sync = kept
        .iter()
        .enumerate()
        .filter(|(_, (_, p))| p.idr)
        .map(|(i, _)| i as u32 + 1)
        .collect();
    Ok(Scan {
        payload: sizes.iter().map(|&s| u64::from(s)).sum(),
        sizes,
        sync,
        first_kept: pictures[first].0,
        last_kept: pictures[pictures.len() - 1].0,
        sps,
        pps,
    })
}

fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend((8 + payload.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(payload);
    out
}
fn full_box(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![version];
    body.extend(&flags.to_be_bytes()[1..]);
    body.extend(payload);
    boxed(kind, &body)
}
fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}
const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn avcc(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut c = vec![1, sps[1], sps[2], sps[3], 0xFF, 0xE1];
    c.extend((sps.len() as u16).to_be_bytes());
    c.extend(sps);
    c.push(1);
    c.extend((pps.len() as u16).to_be_bytes());
    c.extend(pps);
    // High and related profiles carry the chroma format and bit depths:
    // 4:2:0, 8 bit, which is all the goggles' encoder makes.
    if matches!(
        sps[1],
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        c.extend([0xFD, 0xF8, 0xF8, 0]);
    }
    boxed(b"avcC", &c)
}

/// The `moov` box for `scan`, with the samples at `data_offset` in the file.
fn moov(scan: &Scan, fps: f64, width: u32, height: u32, data_offset: u32) -> Vec<u8> {
    let n = scan.sizes.len() as u32;
    let media_scale = ((fps * 1000.0).round() as u32).max(1);
    let media_duration = u64::from(n) * 1000;
    let movie_ms = (f64::from(n) / fps * 1000.0).round() as u32;
    let seconds_since_1904 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() + 2_082_844_800) as u32;

    let mut mvhd = Vec::new();
    mvhd.extend(be32(seconds_since_1904));
    mvhd.extend(be32(seconds_since_1904));
    mvhd.extend(be32(1000));
    mvhd.extend(be32(movie_ms));
    mvhd.extend(be32(0x0001_0000)); // rate
    mvhd.extend([0x01, 0x00, 0, 0]); // volume, reserved
    mvhd.extend([0; 8]);
    for m in MATRIX {
        mvhd.extend(be32(m));
    }
    mvhd.extend([0; 24]);
    mvhd.extend(be32(2)); // next track id

    let mut tkhd = Vec::new();
    tkhd.extend(be32(seconds_since_1904));
    tkhd.extend(be32(seconds_since_1904));
    tkhd.extend(be32(1)); // track id
    tkhd.extend(be32(0));
    tkhd.extend(be32(movie_ms));
    tkhd.extend([0; 8]);
    tkhd.extend([0; 4]); // layer, alternate group
    tkhd.extend([0; 4]); // volume, reserved
    for m in MATRIX {
        tkhd.extend(be32(m));
    }
    tkhd.extend(be32(width << 16));
    tkhd.extend(be32(height << 16));

    let mut mdhd = Vec::new();
    mdhd.extend(be32(seconds_since_1904));
    mdhd.extend(be32(seconds_since_1904));
    mdhd.extend(be32(media_scale));
    mdhd.extend(be32(media_duration as u32));
    mdhd.extend([0x55, 0xC4, 0, 0]); // language "und"

    let mut hdlr = Vec::new();
    hdlr.extend(be32(0));
    hdlr.extend(b"vide");
    hdlr.extend([0; 12]);
    hdlr.extend(b"VideoHandler\0");

    let mut avc1 = vec![0; 6];
    avc1.extend([0, 1]); // data reference index
    avc1.extend([0; 16]);
    avc1.extend((width as u16).to_be_bytes());
    avc1.extend((height as u16).to_be_bytes());
    avc1.extend(be32(0x0048_0000));
    avc1.extend(be32(0x0048_0000));
    avc1.extend([0; 4]);
    avc1.extend([0, 1]); // frame count
    avc1.extend([0; 32]); // compressor name
    avc1.extend([0, 0x18, 0xFF, 0xFF]); // depth, pre-defined
    avc1.extend(avcc(&scan.sps, &scan.pps));
    let mut stsd = be32(1).to_vec();
    stsd.extend(boxed(b"avc1", &avc1));

    let mut stts = be32(1).to_vec();
    stts.extend(be32(n));
    stts.extend(be32(1000));

    let mut stss = be32(scan.sync.len() as u32).to_vec();
    for s in &scan.sync {
        stss.extend(be32(*s));
    }

    let mut stsc = be32(1).to_vec();
    stsc.extend(be32(1));
    stsc.extend(be32(n));
    stsc.extend(be32(1));

    let mut stsz = be32(0).to_vec();
    stsz.extend(be32(n));
    for s in &scan.sizes {
        stsz.extend(be32(*s));
    }

    // One chunk holds every sample: its offset is the size of the header, which
    // always fits 32 bits (only the mdat size needs the 64-bit form).
    let chunk_offsets = {
        let mut c = be32(1).to_vec();
        c.extend(be32(data_offset));
        full_box(b"stco", 0, 0, &c)
    };

    let mut stbl = full_box(b"stsd", 0, 0, &stsd);
    stbl.extend(full_box(b"stts", 0, 0, &stts));
    stbl.extend(full_box(b"stss", 0, 0, &stss));
    stbl.extend(full_box(b"stsc", 0, 0, &stsc));
    stbl.extend(full_box(b"stsz", 0, 0, &stsz));
    stbl.extend(chunk_offsets);

    let mut dref = be32(1).to_vec();
    dref.extend(full_box(b"url ", 0, 1, &[]));
    let mut minf = full_box(b"vmhd", 0, 1, &[0; 8]);
    minf.extend(boxed(b"dinf", &full_box(b"dref", 0, 0, &dref)));
    minf.extend(boxed(b"stbl", &stbl));

    let mut mdia = full_box(b"mdhd", 0, 0, &mdhd);
    mdia.extend(full_box(b"hdlr", 0, 0, &hdlr));
    mdia.extend(boxed(b"minf", &minf));

    let mut trak = full_box(b"tkhd", 0, 3, &tkhd);
    trak.extend(boxed(b"mdia", &mdia));

    let mut moov = full_box(b"mvhd", 0, 0, &mvhd);
    moov.extend(boxed(b"trak", &trak));
    boxed(b"moov", &moov)
}

/// The goggles declare H.264 level 5.2 even for plain 1080p (the same
/// finding as in `stream.rs`), which phone decoders refuse. The level is one
/// byte right after the profile and the constraint flags, so a 1080p stream
/// is relabelled 4.2 without changing any size.
fn patch_level(sps: &mut [u8]) {
    if sps.len() > 3 && sps[3] > 42 {
        sps[3] = 42;
    }
}

/// How many pictures `write_mp4` would store from this raw H.264 file.
pub fn picture_count(path: &Path) -> Result<usize> {
    Ok(scan(path)?.sizes.len())
}

/// Writes `input` (a raw H.264 recording) as an MP4 to `out`, `fps` frames per
/// second. Pictures before the first IDR picture are left out. `out` should be
/// buffered; nothing is seeked.
pub fn write_mp4(input: &Path, mut out: impl Write, fps: f64) -> Result<()> {
    if !(1.0..=500.0).contains(&fps) {
        bail!("The frame rate {fps} is not plausible");
    }
    let mut scan = scan(input)?;
    let mut sized_sps = vec![0, 0, 1];
    sized_sps.extend(&scan.sps);
    let (width, height) =
        crate::h264::sps_size(&sized_sps).context("The stream's size could not be read")?;
    // Up to 1080p only: bigger pictures really need what they declare.
    let relabel = width <= 1920 && height <= 1088;
    if relabel {
        patch_level(&mut scan.sps);
    }
    let ftyp = boxed(b"ftyp", &{
        let mut f = b"isom".to_vec();
        f.extend(be32(0x200));
        f.extend(b"isomiso2avc1mp41");
        f
    });
    // The header holds the sample table and is written first, so the player
    // can start at once; with it the offset of the pictures is known.
    let mdat_header: u64 = if scan.payload + 8 > u64::from(u32::MAX) {
        16
    } else {
        8
    };
    let head_len = moov(&scan, fps, width, height, 0).len();
    let offset = u32::try_from(ftyp.len() as u64 + head_len as u64 + mdat_header)
        .context("The sample table is far too big")?;
    let head = moov(&scan, fps, width, height, offset);
    debug_assert_eq!(head.len(), head_len);

    out.write_all(&ftyp)?;
    out.write_all(&head)?;
    if mdat_header == 8 {
        out.write_all(&be32(8 + scan.payload as u32))?;
        out.write_all(b"mdat")?;
    } else {
        out.write_all(&be32(1))?;
        out.write_all(b"mdat")?;
        out.write_all(&(16 + scan.payload).to_be_bytes())?;
    }
    // Second pass: the same pictures, length-prefixed instead of start-coded.
    let mut nals = Nals::new(File::open(input)?);
    let mut places = Pictures::default();
    let mut written = 0_u64;
    while let Some(nal) = nals.next_nal()? {
        if nal.is_empty() {
            continue;
        }
        let index = places.place(&nal);
        if index < scan.first_kept || index > scan.last_kept || dropped(nal[0] & 31) {
            continue;
        }
        let mut nal = nal;
        if relabel && nal[0] & 31 == 7 {
            patch_level(&mut nal);
        }
        out.write_all(&be32(nal.len() as u32))?;
        out.write_all(&nal)?;
        written += 4 + nal.len() as u64;
    }
    out.flush()?;
    if written != scan.payload {
        bail!("The recording changed while the MP4 was made");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A built-in idle video: 480 pictures, 16 of them IDR, with AUDs.
    const ASSET: &[u8] = include_bytes!("../assets/default-comic.h264");

    /// `write_mp4` into a file, as `recording::to_mp4` does into its own.
    fn write_file(input: &Path, output: &Path, fps: f64) -> Result<()> {
        let mut out = std::io::BufWriter::new(File::create(output)?);
        write_mp4(input, &mut out, fps)?;
        out.flush()?;
        Ok(())
    }

    fn scratch(label: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ungoggled-mp4-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    /// The first box of `kind` inside `data` (one level, a plain scan).
    fn find<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
        let mut at = 0;
        while at + 8 <= data.len() {
            let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            if &data[at + 4..at + 8] == kind {
                return Some(&data[at + 8..at + size.max(8)]);
            }
            if size < 8 {
                return None;
            }
            at += size;
        }
        None
    }
    fn u32_at(data: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(data[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn a_level_5_2_stream_is_relabelled_4_2_up_to_1080p() {
        let dir = scratch("level");
        let nals = all_nals(ASSET);
        let relabelled: Vec<Vec<u8>> = nals
            .iter()
            .map(|n| {
                let mut n = n.clone();
                if n[0] & 31 == 7 {
                    n[3] = 52;
                }
                n
            })
            .collect();
        let input = dir.join("l52.h264");
        let output = dir.join("l52.mp4");
        std::fs::write(&input, annexb(&relabelled)).unwrap();
        write_file(&input, &output, 30.0).unwrap();
        let mp4 = std::fs::read(&output).unwrap();
        let stbl = find(
            find(
                find(find(&mp4, b"moov").unwrap(), b"trak").unwrap(),
                b"mdia",
            )
            .unwrap(),
            b"minf",
        )
        .and_then(|m| find(m, b"stbl"))
        .unwrap();
        let stsd = find(stbl, b"stsd").unwrap();
        let avcc = stsd.windows(4).position(|w| w == b"avcC").expect("avcC");
        assert_eq!(stsd[avcc + 4 + 3], 42, "AVCLevelIndication in avcC");
        let offset = u32_at(find(stbl, b"stco").unwrap(), 8) as usize;
        assert_eq!(mp4[offset + 4] & 31, 7, "the first NAL is the SPS");
        assert_eq!(mp4[offset + 4 + 3], 42, "the level inside the stream, too");
        // The picture sizes did not change: only that byte.
        let plain_output = dir.join("plain.mp4");
        std::fs::write(&input, ASSET).unwrap();
        write_file(&input, &plain_output, 30.0).unwrap();
        assert_eq!(std::fs::read(&plain_output).unwrap().len(), mp4.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parameter_sets_at_the_end_of_a_file_are_not_a_picture() {
        let dir = scratch("dangling");
        let nals = all_nals(ASSET);
        let mut cut: Vec<Vec<u8>> = nals[..60].to_vec();
        while !matches!(cut.last().unwrap()[0] & 31, 1 | 5) {
            cut.pop();
        }
        // A group of SPS/PPS with no slice behind it.
        let sps = nals.iter().find(|n| n[0] & 31 == 7).unwrap().clone();
        let pps = nals.iter().find(|n| n[0] & 31 == 8).unwrap().clone();
        let pictures = cut.iter().filter(|n| n[0] & 31 == 9).count();
        cut.extend([sps, pps]);
        let input = dir.join("d.h264");
        let output = dir.join("d.mp4");
        std::fs::write(&input, annexb(&cut)).unwrap();
        write_file(&input, &output, 30.0).unwrap();
        let mp4 = std::fs::read(&output).unwrap();
        let stbl = find(
            find(
                find(find(&mp4, b"moov").unwrap(), b"trak").unwrap(),
                b"mdia",
            )
            .unwrap(),
            b"minf",
        )
        .and_then(|m| find(m, b"stbl"))
        .unwrap();
        assert_eq!(u32_at(find(stbl, b"stsz").unwrap(), 8) as usize, pictures);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_splitter_finds_nal_units_across_chunk_edges_and_with_both_start_codes() {
        // 3- and 4-byte start codes, trailing zeros, a start code split by the
        // reader's chunks (the reader hands out one byte at a time).
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(1).min(buf.len());
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let stream = [
            0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 4, 5, 6,
        ];
        let mut nals = Nals::new(Slow(&stream));
        let mut got = Vec::new();
        while let Some(n) = nals.next_nal().unwrap() {
            got.push(n);
        }
        assert_eq!(
            got,
            vec![vec![0x67, 1, 2], vec![0x68, 3], vec![0x65, 4, 5, 6]]
        );
    }

    #[test]
    fn a_recording_becomes_an_mp4_with_the_right_pictures_and_timing() {
        let dir = scratch("asset");
        let input = dir.join("in.h264");
        let output = dir.join("out.mp4");
        std::fs::write(&input, ASSET).unwrap();
        write_file(&input, &output, 30.0).unwrap();
        let mp4 = std::fs::read(&output).unwrap();
        assert_eq!(&mp4[4..12], b"ftypisom");
        let moov = find(&mp4, b"moov").expect("moov");
        let mvhd = find(moov, b"mvhd").expect("mvhd");
        // version/flags, creation, modification, timescale, duration (ms)
        assert_eq!(u32_at(mvhd, 12), 1000);
        assert_eq!(u32_at(mvhd, 16), 16_000, "480 pictures at 30 fps are 16 s");
        let trak = find(moov, b"trak").unwrap();
        let mdia = find(trak, b"mdia").unwrap();
        let mdhd = find(mdia, b"mdhd").unwrap();
        assert_eq!(
            u32_at(mdhd, 12),
            30_000,
            "timescale: 1000 ticks per picture"
        );
        assert_eq!(u32_at(mdhd, 16), 480_000);
        let stbl = find(find(mdia, b"minf").unwrap(), b"stbl").unwrap();
        let stsz = find(stbl, b"stsz").unwrap();
        assert_eq!(u32_at(stsz, 8), 480, "480 samples");
        let total: u64 = (0..480).map(|i| u64::from(u32_at(stsz, 12 + 4 * i))).sum();
        let stss = find(stbl, b"stss").unwrap();
        assert_eq!(u32_at(stss, 4), 16, "16 sync samples");
        assert_eq!(u32_at(stss, 8), 1, "the first picture is a sync sample");
        // The one chunk starts at the data of mdat, with a length-prefixed SPS.
        let stco = find(stbl, b"stco").unwrap();
        let offset = u32_at(stco, 8) as usize;
        assert_eq!(
            mp4[offset + 4] & 31,
            7,
            "the first NAL in the data is the SPS"
        );
        let mdat_start = mp4.windows(4).position(|w| w == b"mdat").expect("mdat") - 4;
        assert_eq!(
            mdat_start + 8,
            offset,
            "the chunk offset is the mdat payload"
        );
        assert_eq!(u64::from(u32_at(&mp4, mdat_start)), 8 + total);
        assert_eq!(
            mp4.len() as u64,
            offset as u64 + total,
            "nothing after the data"
        );
        // avcC carries the stream's own parameter sets.
        let stsd = find(stbl, b"stsd").unwrap();
        let avcc = stsd.windows(4).position(|w| w == b"avcC").expect("avcC");
        assert_eq!(stsd[avcc + 4], 1, "configuration version");
        // A different rate changes the timing only.
        write_file(&input, &output, 60.0).unwrap();
        let mp4 = std::fs::read(&output).unwrap();
        let mvhd = find(find(&mp4, b"moov").unwrap(), b"mvhd").unwrap();
        assert_eq!(u32_at(mvhd, 16), 8_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn all_nals(bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut nals = Nals::new(std::io::Cursor::new(bytes.to_vec()));
        let mut out = Vec::new();
        while let Some(n) = nals.next_nal().unwrap() {
            if !n.is_empty() {
                out.push(n);
            }
        }
        out
    }
    fn annexb(nals: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for n in nals {
            out.extend([0, 0, 0, 1]);
            out.extend(n);
        }
        out
    }

    #[test]
    fn what_comes_before_the_first_keyframe_is_left_out_and_empty_input_is_refused() {
        let dir = scratch("midstream");
        let nals = all_nals(ASSET);
        let kind = |i: usize| nals[i][0] & 31;
        let idrs: Vec<usize> = (0..nals.len()).filter(|&i| kind(i) == 5).collect();
        // The second GOP starts at the parameter sets in front of its IDR slice.
        let mut second = idrs[1];
        while second > 0 && matches!(kind(second - 1), 6..=9) {
            second -= 1;
        }
        // A stream that begins in the middle of a GOP: a few P slices, then the
        // second GOP onward.
        let mut cut: Vec<Vec<u8>> = (idrs[0]..idrs[1])
            .filter(|&i| kind(i) == 1)
            .take(3)
            .map(|i| nals[i].clone())
            .collect();
        let leading = cut.len();
        assert_eq!(leading, 3);
        cut.extend(nals[second..].iter().cloned());
        let expected = nals[second..].iter().filter(|n| n[0] & 31 == 9).count();
        let input = dir.join("mid.h264");
        std::fs::write(&input, annexb(&cut)).unwrap();
        let output = dir.join("mid.mp4");
        write_file(&input, &output, 30.0).unwrap();
        let mp4 = std::fs::read(&output).unwrap();
        let stbl = find(
            find(
                find(find(&mp4, b"moov").unwrap(), b"trak").unwrap(),
                b"mdia",
            )
            .unwrap(),
            b"minf",
        )
        .and_then(|m| find(m, b"stbl"))
        .unwrap();
        let stss = find(stbl, b"stss").unwrap();
        assert_eq!(u32_at(stss, 8), 1, "the first sample is a keyframe");
        let n = u32_at(find(stbl, b"stsz").unwrap(), 8) as usize;
        assert_eq!(
            n, expected,
            "the leading pictures that cannot be decoded were dropped"
        );
        // Nothing usable.
        std::fs::write(&input, b"not a video").unwrap();
        assert!(write_file(&input, &output, 30.0).is_err());
        std::fs::write(&input, []).unwrap();
        assert!(write_file(&input, &output, 30.0).is_err());
        std::fs::write(&input, annexb(&nals[..1])).unwrap();
        assert!(
            write_file(&input, &output, 30.0).is_err(),
            "a lone parameter set is no picture"
        );
        std::fs::write(&input, ASSET).unwrap();
        assert!(
            write_file(&input, &output, 0.5).is_err(),
            "an implausible rate"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
