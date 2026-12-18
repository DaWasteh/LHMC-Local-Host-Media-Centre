use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Canon CR3 `uuid` box identifier for preview/metadata container (`85c0b687-820f-11e0-8111-f4ce462b6a48`).
const CANON_MOOV_UUID: [u8; 16] = [
    0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
];

/// Canon CR3 `uuid` box identifier for `PRVW` large preview (`eaf42b5e-1c98-4b88-b9fb-b7dc406e4d16`).
const CANON_PRVW_UUID: [u8; 16] = [
    0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16,
];

/// Maximum prefix read when falling back to generic embedded-JPEG scan (6 MiB, single sequential HDD read).
const MAX_FALLBACK_SCAN_BYTES: usize = 6 * 1024 * 1024;

/// Extracts the camera-rendered embedded JPEG preview from a RAW photo file
/// (Canon EOS R5 `.CR3`, `.CR2`, Nikon `.NEF`, Sony `.ARW`, Adobe `.DNG`, Fuji `.RAF`, etc.)
/// without slow Bayer sensor demosaicing.
pub fn extract_embedded_jpeg(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    if file_len < 32 {
        return None;
    }

    // 1. Fast structured ISO-BMFF box walk for Canon `.CR3` (`ftyp crx `).
    let mut magic = [0u8; 12];
    file.read_exact(&mut magic).ok()?;
    let orientation = read_raw_exif_orientation(&mut file, file_len).unwrap_or(1);

    let extracted = if &magic[4..8] == b"ftyp"
        && (&magic[8..12] == b"crx " || &magic[8..11] == b"crx")
    {
        extract_canon_cr3_preview(&mut file, file_len)
    } else {
        None
    };

    let raw_jpeg = match extracted {
        Some(jpeg) => jpeg,
        None => {
            // 2. Universal fallback for CR2 / NEF / ARW / DNG / ORF / RW2 / RAF:
            //    Single sequential read of first 6 MiB to find the largest embedded JPEG preview.
            file.seek(SeekFrom::Start(0)).ok()?;
            let read_len = (file_len as usize).min(MAX_FALLBACK_SCAN_BYTES);
            let mut buf = vec![0u8; read_len];
            file.read_exact(&mut buf).ok()?;
            find_largest_embedded_jpeg(&buf)?
        }
    };

    // Canon CR3 stores EXIF Orientation (tag 0x0112) in `CMT1`, NOT inside the embedded `PRVW` JPEG!
    // Auto-rotate portrait shots right here so galleries and lightboxes render 100% upright.
    if (2..=8).contains(&orientation) {
        if let Some(rotated) = apply_exif_orientation_to_jpeg(&raw_jpeg, orientation as u8) {
            return Some(rotated);
        }
    }
    Some(raw_jpeg)
}

fn read_raw_exif_orientation(file: &mut File, file_len: u64) -> Option<u16> {
    let read_len = (file_len as usize).min(64 * 1024);
    if read_len < 16 {
        return None;
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut head = vec![0u8; read_len];
    file.read_exact(&mut head).ok()?;

    // Case A: Direct TIFF/EXIF header (CR2, NEF, ARW, DNG, ORF)
    if let Some(ori) = parse_tiff_orientation(&head) {
        return Some(ori);
    }
    // Case B: Canon CR3 `CMT1` box (stores primary IFD0 TIFF header)
    if let Some(pos) = head.windows(4).position(|w| w == b"CMT1") {
        if pos + 16 < head.len() {
            return parse_tiff_orientation(&head[pos + 4..]);
        }
    }
    None
}

fn parse_tiff_orientation(tiff: &[u8]) -> Option<u16> {
    if tiff.len() < 16 {
        return None;
    }
    let little = match &tiff[0..4] {
        [b'I', b'I', 0x2A, 0x00] => true,
        [b'M', b'M', 0x00, 0x2A] => false,
        _ => return None,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let b = tiff.get(off..off + 2)?;
        Some(if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let b = tiff.get(off..off + 4)?;
        Some(if little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };

    let ifd0 = read_u32(4)? as usize;
    let count = read_u16(ifd0)? as usize;
    for i in 0..count.min(128) {
        let entry = ifd0.checked_add(2)?.checked_add(i * 12)?;
        if entry + 12 > tiff.len() {
            break;
        }
        let tag = read_u16(entry)?;
        if tag == 0x0112 {
            let val = read_u16(entry + 8)?;
            if (1..=8).contains(&val) {
                return Some(val);
            }
        }
    }
    None
}

fn apply_exif_orientation_to_jpeg(bytes: &[u8], exif_val: u8) -> Option<Vec<u8>> {
    let orientation = image::metadata::Orientation::from_exif(exif_val)?;
    if orientation == image::metadata::Orientation::NoTransforms {
        return None;
    }
    let mut img = image::load_from_memory(bytes).ok()?;
    img.apply_orientation(orientation);
    let rgb = img.to_rgb8();
    let mut out = Vec::with_capacity(bytes.len());
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    encoder.encode_image(&rgb).ok()?;
    Some(out)
}

/// Parses Canon `.CR3` ISO-BMFF top-level boxes to locate the embedded `PRVW` (full-HD preview)
/// or `THMB` (thumbnail) JPEG without reading the 40-50 MB raw `mdat` sensor payload!
fn extract_canon_cr3_preview(file: &mut File, file_len: u64) -> Option<Vec<u8>> {
    let mut offset = 0u64;
    let mut best_thumb: Option<Vec<u8>> = None;

    while offset + 8 <= file_len {
        let Some((box_type, header_len, box_size)) = read_iso_box_header(file, offset, file_len)
        else {
            break;
        };
        let payload_start = offset + header_len;
        let payload_len = box_size.saturating_sub(header_len);

        if &box_type == b"uuid" && payload_len >= 16 {
            let mut uuid = [0u8; 16];
            file.seek(SeekFrom::Start(payload_start)).ok()?;
            file.read_exact(&mut uuid).ok()?;

            if uuid == CANON_PRVW_UUID {
                // Inside PRVW uuid box: nested `PRVW` child box contains the high-res JPEG preview!
                if let Some(jpg) = scan_cr3_children_for_jpeg(
                    file,
                    payload_start + 16,
                    offset + box_size,
                ) {
                    return Some(jpg);
                }
            } else if uuid == CANON_MOOV_UUID {
                if let Some(jpg) = scan_cr3_children_for_jpeg(
                    file,
                    payload_start + 16,
                    offset + box_size,
                ) {
                    best_thumb = pick_larger(best_thumb, jpg);
                }
            }
        } else if &box_type == b"moov" {
            // Walk children of `moov` (Canon stores `uuid` + `THMB` inside `moov`)
            if let Some(jpg) = scan_cr3_moov(file, payload_start, offset + box_size) {
                best_thumb = pick_larger(best_thumb, jpg);
            }
        }

        if box_size == 0 {
            break;
        }
        offset = offset.saturating_add(box_size);
    }

    best_thumb
}

fn scan_cr3_moov(file: &mut File, start: u64, end: u64) -> Option<Vec<u8>> {
    let mut pos = start;
    let mut best: Option<Vec<u8>> = None;
    while pos + 8 <= end {
        let Some((box_type, header_len, box_size)) = read_iso_box_header(file, pos, end) else {
            break;
        };
        let payload_start = pos + header_len;
        let payload_end = pos.saturating_add(box_size).min(end);
        let payload_len = payload_end.saturating_sub(payload_start);

        if &box_type == b"uuid" && payload_len >= 16 {
            let mut uuid = [0u8; 16];
            if file.seek(SeekFrom::Start(payload_start)).is_ok()
                && file.read_exact(&mut uuid).is_ok()
                && (uuid == CANON_MOOV_UUID || uuid == CANON_PRVW_UUID)
            {
                if let Some(jpg) =
                    scan_cr3_children_for_jpeg(file, payload_start + 16, payload_end)
                {
                    best = pick_larger(best, jpg);
                }
            }
        }
        if box_size == 0 {
            break;
        }
        pos = pos.saturating_add(box_size);
    }
    best
}

fn scan_cr3_children_for_jpeg(file: &mut File, start: u64, end: u64) -> Option<Vec<u8>> {
    let mut pos = start;
    let mut best: Option<Vec<u8>> = None;

    // Some Canon uuid containers have an 8-byte extra header before child boxes (`PRVW` inside `eaf42b5e...`).
    // Check direct child first; if box type isn't printable ASCII, try skipping 8 bytes.
    if pos + 8 <= end {
        if let Some((bt, _, _)) = read_iso_box_header(file, pos, end) {
            if !bt.iter().all(|b| b.is_ascii_graphic() || *b == b' ') && pos + 16 <= end {
                pos += 8;
            }
        }
    }

    while pos + 8 <= end {
        let Some((box_type, header_len, box_size)) = read_iso_box_header(file, pos, end) else {
            break;
        };
        let payload_start = pos + header_len;
        let payload_end = pos.saturating_add(box_size).min(end);
        let payload_len = payload_end.saturating_sub(payload_start);

        if (&box_type == b"PRVW" || &box_type == b"THMB") && payload_len > 16 && payload_len <= 16 * 1024 * 1024 {
            let mut raw = vec![0u8; payload_len as usize];
            if file.seek(SeekFrom::Start(payload_start)).is_ok() && file.read_exact(&mut raw).is_ok()
            {
                if let Some(jpg) = extract_jpeg_from_slice(&raw) {
                    if &box_type == b"PRVW" {
                        return Some(jpg);
                    }
                    best = pick_larger(best, jpg);
                }
            }
        }

        if box_size == 0 {
            break;
        }
        pos = pos.saturating_add(box_size);
    }

    best
}

fn read_iso_box_header(file: &mut File, offset: u64, limit: u64) -> Option<([u8; 4], u64, u64)> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut hdr = [0u8; 8];
    file.read_exact(&mut hdr).ok()?;
    let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
    let box_type = [hdr[4], hdr[5], hdr[6], hdr[7]];

    let (header_len, box_size) = if size32 == 1 {
        if offset + 16 > limit {
            return None;
        }
        let mut ext = [0u8; 8];
        file.read_exact(&mut ext).ok()?;
        (16u64, u64::from_be_bytes(ext))
    } else if size32 == 0 {
        (8u64, limit.saturating_sub(offset))
    } else {
        (8u64, size32)
    };

    if box_size < header_len || offset.saturating_add(box_size) > limit {
        return None;
    }
    Some((box_type, header_len, box_size))
}

fn extract_jpeg_from_slice(data: &[u8]) -> Option<Vec<u8>> {
    let start = data.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF])?;
    let end_rel = data[start + 2..]
        .windows(2)
        .rposition(|w| w == [0xFF, 0xD9])?;
    let end = start + 2 + end_rel + 2;
    if end > start + 64 {
        Some(data[start..end].to_vec())
    } else {
        None
    }
}

/// Scans a RAW header buffer for embedded JPEGs (`FF D8 FF ... FF D9`) and returns the largest valid one.
fn find_largest_embedded_jpeg(buf: &[u8]) -> Option<Vec<u8>> {
    let mut best_range: Option<(usize, usize)> = None;
    let mut i = 0usize;

    while i + 4 < buf.len() {
        if buf[i] == 0xFF && buf[i + 1] == 0xD8 && buf[i + 2] == 0xFF
            && matches!(buf[i + 3], 0xE0 | 0xE1 | 0xDB | 0xC0 | 0xC4)
        {
            // Find matching EOI `FF D9` following this SOI
            if let Some(eoi_rel) = buf[i + 4..].windows(2).position(|w| w == [0xFF, 0xD9]) {
                let end = i + 4 + eoi_rel + 2;
                let len = end - i;
                if len >= 2048 {
                    let is_bigger = best_range
                        .map(|(bs, be)| len > (be - bs))
                        .unwrap_or(true);
                    if is_bigger {
                        best_range = Some((i, end));
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    best_range.map(|(s, e)| buf[s..e].to_vec())
}

fn pick_larger(current: Option<Vec<u8>>, candidate: Vec<u8>) -> Option<Vec<u8>> {
    match current {
        Some(prev) if prev.len() >= candidate.len() => Some(prev),
        _ => Some(candidate),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn extracts_jpeg_from_synthetic_canon_cr3_prvw_box() {
        // Build minimal Canon CR3 ISO-BMFF layout: ftyp(crx ) + uuid(PRVW_UUID) -> PRVW -> fake JPEG
        let mut fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        fake_jpeg.extend(vec![0x11; 128]);
        fake_jpeg.extend([0xFF, 0xD9]);

        let mut prvw_payload = vec![0u8; 16]; // PRVW header bytes
        prvw_payload.extend(&fake_jpeg);
        let prvw_box_len = (8 + prvw_payload.len()) as u32;
        let mut prvw_box = Vec::new();
        prvw_box.extend(&prvw_box_len.to_be_bytes());
        prvw_box.extend(b"PRVW");
        prvw_box.extend(&prvw_payload);

        let uuid_box_len = (8 + 16 + 8 + prvw_box.len()) as u32;
        let mut cr3 = Vec::new();
        // ftyp box (16 bytes)
        cr3.extend(&16u32.to_be_bytes());
        cr3.extend(b"ftypcrx ");
        cr3.extend(&0u32.to_be_bytes());
        // uuid PRVW container box (with 8-byte Canon preamble before child PRVW box)
        cr3.extend(&uuid_box_len.to_be_bytes());
        cr3.extend(b"uuid");
        cr3.extend(&CANON_PRVW_UUID);
        cr3.extend(&[0u8; 8]);
        cr3.extend(&prvw_box);

        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(&cr3).unwrap();

        let extracted = extract_embedded_jpeg(tmp.path()).expect("must extract PRVW JPEG");
        assert_eq!(extracted, fake_jpeg);
    }
}
