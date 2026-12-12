//! Stream-copy assembler for unfragmented MP4 parts written by Orbit's recorder.
//! Unrecognized track layouts and codec changes are handed back to the Windows renderer.

use std::{
    fs::File,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const MAX_HEADER: u64 = 4 * 1024 * 1024;
const MAX_SAMPLES: usize = 65_536;
type Tag = [u8; 4];
type Boxes<'a> = Vec<(Tag, &'a [u8])>;

struct Part {
    file: File,
    file_type: Vec<u8>,
    movie: Vec<u8>,
    scale: u32,
    duration: u32,
    data: (u64, u64),
    tracks: Vec<Track>,
}

struct Track {
    header: Vec<u8>,
    media_header: Vec<u8>,
    handler: Vec<u8>,
    media_info: Vec<(Tag, Vec<u8>)>,
    description: Vec<u8>,
    scale: u32,
    video: bool,
    duration: u32,
    sizes: Vec<u32>,
    timing: Vec<[u32; 2]>,
    chunks: Vec<(u64, u32)>,
    sync: Vec<u32>,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(array(bytes, at)?))
}

fn boxes(mut bytes: &[u8]) -> Option<Boxes<'_>> {
    let mut result = Vec::new();
    while !bytes.is_empty() {
        let size = word(bytes, 0)? as usize;
        if size < 8 || result.len() >= 32 {
            return None;
        }
        result.push((array(bytes, 4)?, bytes.get(8..size)?));
        bytes = bytes.get(size..)?;
    }
    Some(result)
}

fn child<'a>(boxes: &[(Tag, &'a [u8])], tag: &Tag) -> Option<&'a [u8]> {
    let mut matching = boxes.iter().filter(|(name, _)| name == tag);
    let data = matching.next()?.1;
    matching.next().is_none().then_some(data)
}

fn rows<'a>(data: &'a [u8], offset: usize, width: usize) -> Option<impl Iterator<Item = &'a [u8]>> {
    let count = word(data, offset)? as usize;
    let bytes = data.get(offset + 4..)?;
    if word(data, 0)? != 0 || count > MAX_SAMPLES || count.checked_mul(width)? != bytes.len() {
        return None;
    }
    Some(bytes.chunks_exact(width))
}

fn table<const N: usize>(data: &[u8], offset: usize) -> Option<Vec<[u32; N]>> {
    rows(data, offset, 4 * N)?
        .map(|row| {
            let mut values = [0; N];
            for (index, value) in values.iter_mut().enumerate() {
                *value = word(row, index * 4)?;
            }
            Some(values)
        })
        .collect()
}

fn clock(bytes: &[u8]) -> Option<(u32, u32)> {
    let scale = word(bytes, 12)?;
    let duration = word(bytes, 16)?;
    (word(bytes, 0)? == 0 && scale > 0 && duration > 0).then_some((scale, duration))
}

impl Track {
    fn read(data: &[u8], media: (u64, u64)) -> Option<Self> {
        let children = boxes(data)?;
        if children.len() != 2 {
            return None;
        }
        let header = child(&children, b"tkhd")?;
        let track_id = word(header, 12)?;
        if header.first() != Some(&0) || track_id == 0 {
            return None;
        }
        let mdia = boxes(child(&children, b"mdia")?)?;
        let media_header = child(&mdia, b"mdhd")?;
        let (scale, duration) = clock(media_header)?;
        let handler = child(&mdia, b"hdlr")?;
        let video = match &array::<4>(handler, 8)? {
            b"vide" => true,
            b"soun" => false,
            _ => return None,
        };
        let info = boxes(child(&mdia, b"minf")?)?;
        let media_info: Vec<_> = info
            .iter()
            .filter(|(tag, _)| tag != b"stbl")
            .map(|(tag, data)| (*tag, data.to_vec()))
            .collect();
        if media_info.len() != 2 || child(&info, if video { b"vmhd" } else { b"smhd" }).is_none() {
            return None;
        }
        let references = boxes(child(&info, b"dinf")?)?;
        let local = child(&references, b"dref")?;
        let urls = boxes(local.get(8..)?)?;
        if word(local, 0)? != 0
            || word(local, 4)? != 1
            || urls.as_slice() != [(*b"url ", &[0u8, 0, 0, 1][..])]
        {
            return None;
        }
        let tables = boxes(child(&info, b"stbl")?)?;
        if tables.iter().any(|(tag, _)| {
            !matches!(
                tag,
                b"stsd" | b"stts" | b"stsc" | b"stsz" | b"stco" | b"co64" | b"stss" | b"ctts"
            )
        }) {
            return None;
        }
        let description = child(&tables, b"stsd")?;
        let entries = boxes(description.get(8..)?)?;
        let codec = if video { b"avc1" } else { b"mp4a" };
        if word(description, 0)? != 0
            || word(description, 4)? != 1
            || word(child(&entries, codec)?, 4)? != 1
        {
            return None;
        }
        let timing = table::<2>(child(&tables, b"stts")?, 4)?;
        let sizes_box = child(&tables, b"stsz")?;
        let sizes = if word(sizes_box, 4)? == 0 {
            table::<1>(sizes_box, 8)?
                .into_iter()
                .map(|[size]| size)
                .collect::<Vec<_>>()
        } else {
            let count = word(sizes_box, 8)? as usize;
            if count > MAX_SAMPLES || sizes_box.len() != 12 || word(sizes_box, 0)? != 0 {
                return None;
            }
            vec![word(sizes_box, 4)?; count]
        };
        let samples = sizes.len() as u32;
        let (timed_samples, timed_duration) =
            timing
                .iter()
                .try_fold((0u32, 0u32), |(samples, time), &[count, delta]| {
                    if count == 0 || delta == 0 {
                        return None;
                    }
                    Some((
                        samples.checked_add(count)?,
                        time.checked_add(count.checked_mul(delta)?)?,
                    ))
                })?;
        if samples == 0
            || sizes.contains(&0)
            || timed_samples != samples
            || timed_duration.abs_diff(duration) > 1
        {
            return None;
        }
        if let Some(offsets) = child(&tables, b"ctts") {
            let offsets = table::<2>(offsets, 4)?;
            let count = offsets.iter().try_fold(0u32, |sum, &[count, delta]| {
                (delta == 0).then(|| sum.checked_add(count)).flatten()
            })?;
            if count != samples {
                return None;
            }
        }
        let sync = match child(&tables, b"stss") {
            Some(sync) => table::<1>(sync, 4)?
                .into_iter()
                .map(|[n]| n)
                .collect::<Vec<_>>(),
            None if video => (1..=samples).collect(),
            None => Vec::new(),
        };
        if video
            && (sync.first() != Some(&1)
                || *sync.last()? > samples
                || sync.windows(2).any(|pair| pair[0] >= pair[1]))
        {
            return None;
        }
        let chunks_table = table::<3>(child(&tables, b"stsc")?, 4)?;
        let offsets: Vec<u64> = match (child(&tables, b"stco"), child(&tables, b"co64")) {
            (Some(data), None) => table::<1>(data, 4)?
                .into_iter()
                .map(|[x]| u64::from(x))
                .collect(),
            (None, Some(data)) => rows(data, 4, 8)?
                .map(|bytes| Some(u64::from_be_bytes(array(bytes, 0)?)))
                .collect::<Option<_>>()?,
            _ => return None,
        };
        if chunks_table.first()?[0] != 1
            || chunks_table.last()?[0] as usize > offsets.len()
            || chunks_table.windows(2).any(|pair| pair[0][0] >= pair[1][0])
            || chunks_table
                .iter()
                .any(|&[_, count, desc]| count == 0 || desc != 1)
        {
            return None;
        }
        let mut mapping = chunks_table.into_iter().peekable();
        let mut count_per_chunk = 0;
        let mut used = 0usize;
        let mut chunks = Vec::new();
        for (index, offset) in offsets.into_iter().enumerate() {
            if mapping
                .peek()
                .is_some_and(|row| row[0] as usize == index + 1)
            {
                count_per_chunk = mapping.next()?[1];
            }
            let end = used.checked_add(count_per_chunk as usize)?;
            let length: u64 = sizes
                .get(used..end)?
                .iter()
                .map(|&size| u64::from(size))
                .sum();
            if offset < media.0 || offset.checked_add(length)? > media.0.checked_add(media.1)? {
                return None;
            }
            chunks.push((offset - media.0, count_per_chunk));
            used = end;
        }
        if used != sizes.len() {
            return None;
        }
        Some(Self {
            header: header.to_vec(),
            media_header: media_header.to_vec(),
            handler: handler.to_vec(),
            media_info,
            description: description.to_vec(),
            scale,
            video,
            duration: timed_duration,
            sizes,
            timing,
            chunks,
            sync,
        })
    }

    fn compatible(&self, other: &Self) -> bool {
        self.video == other.video
            && self.scale == other.scale
            && self.description == other.description
            && self.header.get(12..20) == other.header.get(12..20)
            && self.header.get(24..) == other.header.get(24..)
    }
}

impl Part {
    fn open(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let end = file.metadata().ok()?.len();
        let mut offset = 0u64;
        let (mut file_type, mut moov, mut data) = (None, None, None);
        while offset < end {
            file.seek(SeekFrom::Start(offset)).ok()?;
            let mut head = [0; 8];
            file.read_exact(&mut head).ok()?;
            let mut size = u64::from(word(&head, 0)?);
            let mut header = 8;
            if size == 1 {
                let mut large = [0; 8];
                file.read_exact(&mut large).ok()?;
                size = u64::from_be_bytes(large);
                header = 16;
            }
            if size < header || offset.checked_add(size)? > end {
                return None;
            }
            let payload = size - header;
            match head.get(4..)? {
                b"mdat" if data.is_none() => data = Some((offset + header, payload)),
                b"moov" if moov.is_none() && payload <= MAX_HEADER => {
                    let mut bytes = vec![0; payload as usize];
                    file.read_exact(&mut bytes).ok()?;
                    moov = Some(bytes);
                }
                b"ftyp" if file_type.is_none() && (8..512).contains(&payload) => {
                    let mut bytes = vec![0; payload as usize];
                    file.read_exact(&mut bytes).ok()?;
                    file_type = Some(bytes);
                }
                b"uuid" | b"free" | b"skip" => {}
                _ => return None,
            }
            offset += size;
        }
        let data = data?;
        let movie_data = moov?;
        let children = boxes(&movie_data)?;
        let movie = child(&children, b"mvhd")?.to_vec();
        let (scale, duration) = clock(&movie)?;
        let tracks = children
            .iter()
            .filter(|(tag, _)| tag == b"trak")
            .map(|(_, child)| Track::read(child, data))
            .collect::<Option<Vec<_>>>()?;
        if tracks.iter().filter(|track| track.video).count() != 1
            || !(1..=2).contains(&tracks.len())
        {
            return None;
        }
        Some(Self {
            file,
            file_type: file_type?,
            movie,
            scale,
            duration,
            data,
            tracks,
        })
    }
}

fn append(out: &mut Vec<u8>, tag: &Tag, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
}

fn entries<const N: usize>(values: &[[u32; N]]) -> Vec<u8> {
    let mut bytes = vec![0; 4];
    bytes.extend_from_slice(&(values.len() as u32).to_be_bytes());
    for row in values {
        for word in row {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
    }
    bytes
}

fn rescale(value: u64, from: u32, to: u32) -> Option<u32> {
    let from = u64::from(from);
    (value.checked_mul(u64::from(to))?.checked_add(from / 2)? / from)
        .try_into()
        .ok()
}

fn track_box(
    parts: &[Part],
    track_index: usize,
    first_data: u64,
    duration: u32,
) -> Option<Vec<u8>> {
    let first = &parts.first()?.tracks[track_index];
    let movie_scale = parts.first()?.scale;
    let (mut movie_time, mut track_time, mut samples, mut chunk_owner) = (0u64, 0u32, 0u32, 0u32);
    let (mut timing, mut mapping, mut sizes, mut sync) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut offsets = vec![0; 8];
    let mut offset = first_data;
    for part in parts {
        let track = part.tracks.get(track_index)?;
        if !first.compatible(track) {
            return None;
        }
        movie_time += u64::from(part.duration);
        let end = rescale(movie_time, movie_scale, first.scale)?;
        // Keep each independently encoded segment aligned to the same movie
        // boundary. Windows can pad one track by up to one encoded sample.
        let desired = end.checked_sub(track_time)?;
        let (&[count, last], earlier) = track.timing.split_last()?;
        let delta = desired.abs_diff(track.duration);
        if delta > last {
            return None;
        }
        let end_sample = desired.checked_sub(track.duration.checked_sub(last)?)?;
        if end_sample == 0 {
            return None;
        }
        timing.extend_from_slice(earlier);
        if desired == track.duration {
            timing.push([count, last]);
        } else {
            if count > 1 {
                timing.push([count - 1, last]);
            }
            timing.push([1, end_sample]);
        }
        track_time = end;

        for &(relative, count) in &track.chunks {
            chunk_owner += 1;
            if mapping.last().is_none_or(|row: &[u32; 3]| row[1] != count) {
                mapping.push([chunk_owner, count, 1]);
            }
            offsets.extend_from_slice(&offset.checked_add(relative)?.to_be_bytes());
        }
        sync.extend(track.sync.iter().map(|n| n + samples));
        sizes.extend(track.sizes.iter().map(|&size| [size]));
        samples += track.sizes.len() as u32;
        offset = offset.checked_add(part.data.1)?;
    }

    let mut sample_sizes = entries(&sizes);
    sample_sizes.splice(4..4, [0; 4]);
    offsets[4..8].copy_from_slice(&chunk_owner.to_be_bytes());
    let mut sample_table = Vec::new();
    append(&mut sample_table, b"stsd", &first.description);
    append(&mut sample_table, b"stts", &entries(&timing));
    append(&mut sample_table, b"stsc", &entries(&mapping));
    append(&mut sample_table, b"stsz", &sample_sizes);
    append(&mut sample_table, b"co64", &offsets);
    if first.video {
        let sync: Vec<_> = sync.into_iter().map(|n| [n]).collect();
        append(&mut sample_table, b"stss", &entries(&sync));
    }
    let mut info = Vec::new();
    for (tag, data) in &first.media_info {
        append(&mut info, tag, data);
    }
    append(&mut info, b"stbl", &sample_table);
    let mut media = Vec::new();
    let mut media_header = first.media_header.clone();
    media_header
        .get_mut(16..20)?
        .copy_from_slice(&track_time.to_be_bytes());
    append(&mut media, b"mdhd", &media_header);
    append(&mut media, b"hdlr", &first.handler);
    append(&mut media, b"minf", &info);
    let mut track = Vec::new();
    let mut header = first.header.clone();
    header
        .get_mut(20..24)?
        .copy_from_slice(&duration.to_be_bytes());
    append(&mut track, b"tkhd", &header);
    append(&mut track, b"mdia", &media);
    Some(track)
}

/// Render only the part containing a non-aligned opening cut. The staged head
/// is eligible for stream copying only when its actual timing and codec match.
pub(super) fn assemble<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    output: &Path,
    requested: f64,
    render_head: impl FnOnce(usize, f64) -> Option<PathBuf>,
) -> Option<f64> {
    let mut parts = paths
        .into_iter()
        .map(Part::open)
        .collect::<Option<Vec<_>>>()?;
    let scale = parts.first()?.scale;
    if parts
        .iter()
        .any(|part| part.scale != scale || part.tracks.len() != parts[0].tracks.len())
    {
        return None;
    }
    let total: u64 = parts.iter().map(|part| u64::from(part.duration)).sum();
    let desired = total.min((requested * f64::from(scale)).round() as u64);
    let mut trim = total - desired;
    let mut start = 0;
    while trim >= u64::from(parts.get(start)?.duration) {
        trim -= u64::from(parts[start].duration);
        start += 1;
    }
    let reference = &parts[start].tracks;
    if parts[start..].iter().any(|part| {
        reference
            .iter()
            .zip(&part.tracks)
            .any(|(a, b)| !a.compatible(b))
    }) {
        return None;
    }
    if trim != 0 {
        let remaining = u64::from(parts[start].duration) - trim;
        let head = Part::open(&render_head(start, remaining as f64 / f64::from(scale))?)?;
        if head.scale != scale || head.tracks.len() != parts[start].tracks.len() {
            return None;
        }
        let video = head.tracks.iter().find(|track| track.video)?;
        let frame = rescale(
            u64::from(video.timing.iter().map(|&[_, delta]| delta).max()?),
            video.scale,
            scale,
        )?;
        if u64::from(head.duration).abs_diff(remaining) > u64::from(frame) {
            return None;
        }
        parts[start] = head;
        // Use the chosen duration and validate each track can represent it.
        parts[start].duration = remaining.try_into().ok()?;
    }
    let parts = &mut parts[start..];
    let mut prefix = Vec::new();
    let first = parts.first()?;
    append(&mut prefix, b"ftyp", &first.file_type);
    let media_size = parts
        .iter()
        .try_fold(16u64, |sum, part| sum.checked_add(part.data.1))?;
    // Keep the large media data in its original interleaved order. Only
    // sample tables are held in memory, regardless of the recording bitrate.
    let first_data = prefix.len() as u64 + 16;
    let duration = u32::try_from(desired).ok()?;
    let mut movie = first.movie.clone();
    movie
        .get_mut(16..20)?
        .copy_from_slice(&duration.to_be_bytes());
    let mut metadata = Vec::new();
    append(&mut metadata, b"mvhd", &movie);
    for index in 0..first.tracks.len() {
        append(
            &mut metadata,
            b"trak",
            &track_box(parts, index, first_data, duration)?,
        );
    }
    let mut footer = Vec::new();
    append(&mut footer, b"moov", &metadata);

    let mut target = BufWriter::with_capacity(256 * 1024, File::create(output).ok()?);
    target.write_all(&prefix).ok()?;
    target.write_all(b"\0\0\0\x01mdat").ok()?;
    target.write_all(&media_size.to_be_bytes()).ok()?;
    for part in parts {
        part.file.seek(SeekFrom::Start(part.data.0)).ok()?;
        if io::copy(&mut (&mut part.file).take(part.data.1), &mut target).ok()? != part.data.1 {
            return None;
        }
    }
    target.write_all(&footer).ok()?;
    target.flush().ok()?;
    Some(f64::from(duration) / f64::from(scale))
}
