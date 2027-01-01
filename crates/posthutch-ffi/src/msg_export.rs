//! Minimal, pure-Rust Microsoft Outlook `.msg` (CFBF / OLE2 v3) exporter.
//!
//! Writes a spec-compliant Compound File Binary Format v3 container
//! (`512`-byte sectors, `64`-byte mini-sectors, `4096`-byte mini-stream
//! cutoff) containing the standard MAPI property streams required by
//! Outlook and `.msg` readers (`[MS-CFB]` and `[MS-OXMSG]`).

const SECTOR_SIZE: usize = 512;
const MINI_SECTOR_SIZE: usize = 64;
const MINI_STREAM_CUTOFF: usize = 4096;
const DIR_ENTRY_SIZE: usize = 128;
const DIR_ENTRIES_PER_SECTOR: usize = SECTOR_SIZE / DIR_ENTRY_SIZE;
const U32S_PER_SECTOR: usize = SECTOR_SIZE / 4;
const HEADER_DIFAT_SLOTS: usize = 109;
const DIFAT_ENTRIES_PER_SECTOR: usize = U32S_PER_SECTOR - 1;

const DIFSECT: u32 = 0xFFFF_FFFC;
const FATSECT: u32 = 0xFFFF_FFFD;
const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
const FREESECT: u32 = 0xFFFF_FFFF;
const NOSTREAM: u32 = 0xFFFF_FFFF;

const OBJ_ROOT_STORAGE: u8 = 5;
const OBJ_STREAM: u8 = 2;
const COLOR_RED: u8 = 0;
const COLOR_BLACK: u8 = 1;

const CFBF_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

// MAPI property tags: (prop_id << 16) | prop_type
const PT_LONG: u32 = 0x0003;
const PT_UNICODE: u32 = 0x001F;
const PT_BINARY: u32 = 0x0102;

const PROP_FLAG_READABLE_WRITABLE: u32 = 0x0000_0006;

const PR_MESSAGE_CLASS_W: u32 = (0x001A << 16) | PT_UNICODE;
const PR_SUBJECT_W: u32 = (0x0037 << 16) | PT_UNICODE;
const PR_TRANSPORT_MESSAGE_HEADERS_W: u32 = (0x007D << 16) | PT_UNICODE;
const PR_SENDER_NAME_W: u32 = (0x0C1A << 16) | PT_UNICODE;
const PR_SENDER_EMAIL_ADDRESS_W: u32 = (0x0C1F << 16) | PT_UNICODE;
const PR_DISPLAY_CC_W: u32 = (0x0E03 << 16) | PT_UNICODE;
const PR_DISPLAY_TO_W: u32 = (0x0E04 << 16) | PT_UNICODE;
const PR_MESSAGE_FLAGS: u32 = (0x0E07 << 16) | PT_LONG;
const PR_BODY_W: u32 = (0x1000 << 16) | PT_UNICODE;
const PR_HTML: u32 = (0x1013 << 16) | PT_BINARY;
const PR_STORE_SUPPORT_MASK: u32 = (0x340D << 16) | PT_LONG;

const MSGFLAG_READ: u32 = 0x0000_0001;
const STORE_UNICODE_OK: u32 = 0x0004_0000;

struct StreamEntry {
    name: String,
    data: Vec<u8>,
    start_sector: u32,
    is_mini: bool,
}

fn utf16le_bytes(s: &str, null_terminate: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len().saturating_mul(2).saturating_add(2));
    for unit in s.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    if null_terminate {
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

fn substg_name(tag: u32) -> String {
    format!("__substg1.0_{tag:08X}")
}

fn push_fixed_prop(buf: &mut Vec<u8>, tag: u32, value: u32) {
    buf.extend_from_slice(&tag.to_le_bytes());
    buf.extend_from_slice(&PROP_FLAG_READABLE_WRITABLE.to_le_bytes());
    buf.extend_from_slice(&value.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
}

fn push_var_prop(buf: &mut Vec<u8>, tag: u32, byte_len: u32) {
    buf.extend_from_slice(&tag.to_le_bytes());
    buf.extend_from_slice(&PROP_FLAG_READABLE_WRITABLE.to_le_bytes());
    buf.extend_from_slice(&byte_len.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
}

/// CFBF directory name comparison per MS-CFB 2.6.4:
/// shorter UTF-16 length first, then uppercase UTF-16 code-unit order.
fn cfb_name_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let a_units: Vec<u16> = a.encode_utf16().collect();
    let b_units: Vec<u16> = b.encode_utf16().collect();
    a_units.len().cmp(&b_units.len()).then_with(|| {
        for (au, bu) in a_units.iter().zip(b_units.iter()) {
            let ac = char::from_u32(u32::from(*au))
                .and_then(|c| c.to_uppercase().next())
                .map_or(*au, |c| c as u16);
            let bc = char::from_u32(u32::from(*bu))
                .and_then(|c| c.to_uppercase().next())
                .map_or(*bu, |c| c as u16);
            let ord = ac.cmp(&bc);
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        }
        std::cmp::Ordering::Equal
    })
}

#[derive(Clone, Copy)]
struct TreeLinks {
    left: u32,
    right: u32,
    color: u8,
}

/// Builds a balanced red-black tree over sorted directory entry indices
/// (`1..=n`). Returns the root stream index (`NOSTREAM` if empty).
fn build_bst(links: &mut [TreeLinks], sorted_indices: &[usize], depth: usize) -> u32 {
    if sorted_indices.is_empty() {
        return NOSTREAM;
    }
    let mid = sorted_indices.len() / 2;
    let Some(&node_pos) = sorted_indices.get(mid) else {
        return NOSTREAM;
    };
    let left_slice = sorted_indices.get(..mid).unwrap_or(&[]);
    let right_slice = sorted_indices.get(mid.saturating_add(1)..).unwrap_or(&[]);
    let left = build_bst(links, left_slice, depth.saturating_add(1));
    let right = build_bst(links, right_slice, depth.saturating_add(1));
    if let Some(link) = links.get_mut(node_pos) {
        link.left = left;
        link.right = right;
        link.color = if depth == 0 {
            COLOR_BLACK
        } else if depth % 2 == 1 {
            COLOR_RED
        } else {
            COLOR_BLACK
        };
    }
    // Directory entry 0 is Root Entry; stream entries start at index 1.
    u32::try_from(node_pos.saturating_add(1)).unwrap_or(NOSTREAM)
}

fn write_u32_le(buf: &mut [u8], offset: usize, val: u32) {
    let bytes = val.to_le_bytes();
    if let Some(dst) = buf.get_mut(offset..offset.saturating_add(4)) {
        dst.copy_from_slice(&bytes);
    }
}

fn write_u16_le(buf: &mut [u8], offset: usize, val: u16) {
    let bytes = val.to_le_bytes();
    if let Some(dst) = buf.get_mut(offset..offset.saturating_add(2)) {
        dst.copy_from_slice(&bytes);
    }
}

fn write_u64_le(buf: &mut [u8], offset: usize, val: u64) {
    let bytes = val.to_le_bytes();
    if let Some(dst) = buf.get_mut(offset..offset.saturating_add(8)) {
        dst.copy_from_slice(&bytes);
    }
}

#[allow(clippy::too_many_arguments)]
fn write_dir_entry(
    buf: &mut Vec<u8>,
    name: &str,
    obj_type: u8,
    color: u8,
    left: u32,
    right: u32,
    child: u32,
    start_sector: u32,
    stream_size: u64,
) {
    let mut entry = [0u8; DIR_ENTRY_SIZE];
    let name_bytes = utf16le_bytes(name, true);
    let copy_len = name_bytes.len().min(64);
    if let (Some(dst), Some(src)) = (entry.get_mut(..copy_len), name_bytes.get(..copy_len)) {
        dst.copy_from_slice(src);
    }
    write_u16_le(&mut entry, 64, u16::try_from(copy_len).unwrap_or(64));
    if let Some(b) = entry.get_mut(66) {
        *b = obj_type;
    }
    if let Some(b) = entry.get_mut(67) {
        *b = color;
    }
    write_u32_le(&mut entry, 68, left);
    write_u32_le(&mut entry, 72, right);
    write_u32_le(&mut entry, 76, child);
    write_u32_le(&mut entry, 116, start_sector);
    write_u64_le(&mut entry, 120, stream_size);
    buf.extend_from_slice(&entry);
}

fn push_padded_sectors(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(data);
    let rem = data.len() % SECTOR_SIZE;
    if rem != 0 {
        out.resize(out.len().saturating_add(SECTOR_SIZE - rem), 0);
    }
}

fn push_fat_chain(fat: &mut Vec<u32>, sector_count: usize) -> u32 {
    if sector_count == 0 {
        return ENDOFCHAIN;
    }
    let start = u32::try_from(fat.len()).unwrap_or(ENDOFCHAIN);
    for i in 0..sector_count {
        let next = if i + 1 == sector_count {
            ENDOFCHAIN
        } else {
            start.saturating_add(u32::try_from(i + 1).unwrap_or(0))
        };
        fat.push(next);
    }
    start
}

fn num_sectors(byte_len: usize, sector_size: usize) -> usize {
    if byte_len == 0 {
        0
    } else {
        byte_len.div_ceil(sector_size)
    }
}

/// Builds a Microsoft Outlook `.msg` file (CFBF / OLE2 v3) representing a
/// single email message.
#[must_use]
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn build_outlook_msg(
    subject: &str,
    from_name: &str,
    from_addr: &str,
    to_display: &str,
    cc_display: &str,
    plain_body: &str,
    html_body: Option<&str>,
    raw_headers: &str,
) -> Vec<u8> {
    let mut streams: Vec<StreamEntry> = Vec::new();
    // [MS-OXMSG] 2.4.1 top-level message properties header (32 bytes).
    let mut props = Vec::with_capacity(256);
    props.resize(32, 0);
    push_fixed_prop(&mut props, PR_STORE_SUPPORT_MASK, STORE_UNICODE_OK);
    push_fixed_prop(&mut props, PR_MESSAGE_FLAGS, MSGFLAG_READ);

    let mut add_unicode = |tag: u32, value: &str| {
        let data = utf16le_bytes(value, true);
        let len = u32::try_from(data.len()).unwrap_or(u32::MAX);
        push_var_prop(&mut props, tag, len);
        streams.push(StreamEntry {
            name: substg_name(tag),
            data,
            start_sector: ENDOFCHAIN,
            is_mini: false,
        });
    };

    add_unicode(PR_MESSAGE_CLASS_W, "IPM.Note");
    add_unicode(PR_SUBJECT_W, subject);
    add_unicode(PR_SENDER_NAME_W, from_name);
    add_unicode(PR_SENDER_EMAIL_ADDRESS_W, from_addr);
    add_unicode(PR_DISPLAY_TO_W, to_display);
    add_unicode(PR_DISPLAY_CC_W, cc_display);
    add_unicode(PR_BODY_W, plain_body);
    add_unicode(PR_TRANSPORT_MESSAGE_HEADERS_W, raw_headers);
    if let Some(html) = html_body {
        let data = html.as_bytes().to_vec();
        let len = u32::try_from(data.len()).unwrap_or(u32::MAX);
        push_var_prop(&mut props, PR_HTML, len);
        streams.push(StreamEntry {
            name: substg_name(PR_HTML),
            data,
            start_sector: ENDOFCHAIN,
            is_mini: false,
        });
    }

    streams.push(StreamEntry {
        name: "__properties_version1.0".to_owned(),
        data: props,
        start_sector: ENDOFCHAIN,
        is_mini: false,
    });

    // Sort streams by CFBF directory name ordering and build balanced BST.
    streams.sort_by(|a, b| cfb_name_cmp(&a.name, &b.name));
    let mut links = vec![
        TreeLinks {
            left: NOSTREAM,
            right: NOSTREAM,
            color: COLOR_BLACK,
        };
        streams.len()
    ];
    let indices: Vec<usize> = (0..streams.len()).collect();
    let root_child = build_bst(&mut links, &indices, 0);

    // Populate Mini Stream (streams < 4096 bytes) and MiniFAT.
    let mut mini_stream: Vec<u8> = Vec::new();
    let mut mini_fat: Vec<u32> = Vec::new();
    for s in &mut streams {
        if s.data.len() < MINI_STREAM_CUTOFF {
            s.is_mini = true;
            if !s.data.is_empty() {
                let count = num_sectors(s.data.len(), MINI_SECTOR_SIZE);
                s.start_sector = push_fat_chain(&mut mini_fat, count);
                mini_stream.extend_from_slice(&s.data);
                let rem = s.data.len() % MINI_SECTOR_SIZE;
                if rem != 0 {
                    mini_stream.resize(mini_stream.len().saturating_add(MINI_SECTOR_SIZE - rem), 0);
                }
            }
        }
    }

    // Build regular FAT chains and sector payload in order:
    // 1. Mini Stream sectors (Root Entry)
    // 2. Large stream sectors (>= 4096 bytes)
    // 3. Directory sectors
    // 4. MiniFAT sectors
    // 5. FAT sectors
    // 6. DIFAT sectors (only if FAT sectors > 109)
    let mut fat: Vec<u32> = Vec::new();
    let mut sector_data: Vec<u8> = Vec::new();

    let mini_stream_len = mini_stream.len();
    let root_start = if mini_stream_len > 0 {
        let start = push_fat_chain(&mut fat, num_sectors(mini_stream_len, SECTOR_SIZE));
        push_padded_sectors(&mut sector_data, &mini_stream);
        start
    } else {
        ENDOFCHAIN
    };

    for s in &mut streams {
        if !s.is_mini && !s.data.is_empty() {
            s.start_sector = push_fat_chain(&mut fat, num_sectors(s.data.len(), SECTOR_SIZE));
            push_padded_sectors(&mut sector_data, &s.data);
        }
    }

    let mut dir_bytes: Vec<u8> = Vec::with_capacity(
        num_sectors(
            streams
                .len()
                .saturating_add(1)
                .saturating_mul(DIR_ENTRY_SIZE),
            SECTOR_SIZE,
        )
        .saturating_mul(SECTOR_SIZE),
    );
    write_dir_entry(
        &mut dir_bytes,
        "Root Entry",
        OBJ_ROOT_STORAGE,
        COLOR_BLACK,
        NOSTREAM,
        NOSTREAM,
        root_child,
        root_start,
        u64::try_from(mini_stream_len).unwrap_or(0),
    );
    for (idx, s) in streams.iter().enumerate() {
        let link = links.get(idx).copied().unwrap_or(TreeLinks {
            left: NOSTREAM,
            right: NOSTREAM,
            color: COLOR_BLACK,
        });
        write_dir_entry(
            &mut dir_bytes,
            &s.name,
            OBJ_STREAM,
            link.color,
            link.left,
            link.right,
            NOSTREAM,
            s.start_sector,
            u64::try_from(s.data.len()).unwrap_or(0),
        );
    }
    let dir_entry_count = streams.len().saturating_add(1);
    let pad_entries = (DIR_ENTRIES_PER_SECTOR - (dir_entry_count % DIR_ENTRIES_PER_SECTOR))
        % DIR_ENTRIES_PER_SECTOR;
    dir_bytes.resize(
        dir_bytes
            .len()
            .saturating_add(pad_entries.saturating_mul(DIR_ENTRY_SIZE)),
        0,
    );
    let dir_sector_count = num_sectors(dir_bytes.len(), SECTOR_SIZE);
    let dir_start = push_fat_chain(&mut fat, dir_sector_count);
    sector_data.extend_from_slice(&dir_bytes);

    let (mini_fat_start, mini_fat_sector_count) = if mini_fat.is_empty() {
        (ENDOFCHAIN, 0usize)
    } else {
        let rem = mini_fat.len() % U32S_PER_SECTOR;
        if rem != 0 {
            mini_fat.resize(
                mini_fat.len().saturating_add(U32S_PER_SECTOR - rem),
                FREESECT,
            );
        }
        let count = mini_fat.len() / U32S_PER_SECTOR;
        let start = push_fat_chain(&mut fat, count);
        for entry in &mini_fat {
            sector_data.extend_from_slice(&entry.to_le_bytes());
        }
        (start, count)
    };

    // Determine exact FAT sector count and DIFAT sector count via fixed-point iteration.
    let base_entries = fat.len();
    let mut fat_sector_count = 1usize;
    let mut difat_sector_count = 0usize;
    loop {
        let needed_difat = if fat_sector_count <= HEADER_DIFAT_SLOTS {
            0
        } else {
            (fat_sector_count - HEADER_DIFAT_SLOTS).div_ceil(DIFAT_ENTRIES_PER_SECTOR)
        };
        let total_entries = base_entries
            .saturating_add(fat_sector_count)
            .saturating_add(needed_difat);
        let needed_fat = total_entries.div_ceil(U32S_PER_SECTOR);
        if needed_fat == fat_sector_count && needed_difat == difat_sector_count {
            break;
        }
        fat_sector_count = needed_fat;
        difat_sector_count = needed_difat;
    }

    let first_fat_sector = u32::try_from(fat.len()).unwrap_or(0);
    let mut fat_sector_ids: Vec<u32> = Vec::with_capacity(fat_sector_count);
    for i in 0..fat_sector_count {
        let sid = first_fat_sector.saturating_add(u32::try_from(i).unwrap_or(0));
        fat_sector_ids.push(sid);
        fat.push(FATSECT);
    }

    let first_difat_sector = if difat_sector_count > 0 {
        u32::try_from(fat.len()).unwrap_or(ENDOFCHAIN)
    } else {
        ENDOFCHAIN
    };
    fat.extend(std::iter::repeat_n(DIFSECT, difat_sector_count));

    // Pad FAT table to a multiple of U32S_PER_SECTOR.
    let fat_rem = fat.len() % U32S_PER_SECTOR;
    if fat_rem != 0 {
        fat.resize(
            fat.len().saturating_add(U32S_PER_SECTOR - fat_rem),
            FREESECT,
        );
    }
    for entry in &fat {
        sector_data.extend_from_slice(&entry.to_le_bytes());
    }

    // Append any overflow DIFAT sectors.
    for d in 0..difat_sector_count {
        let slice_start =
            HEADER_DIFAT_SLOTS.saturating_add(d.saturating_mul(DIFAT_ENTRIES_PER_SECTOR));
        for slot in 0..DIFAT_ENTRIES_PER_SECTOR {
            let sid = fat_sector_ids
                .get(slice_start.saturating_add(slot))
                .copied()
                .unwrap_or(FREESECT);
            sector_data.extend_from_slice(&sid.to_le_bytes());
        }
        let next_difat = if d + 1 < difat_sector_count {
            first_difat_sector.saturating_add(u32::try_from(d + 1).unwrap_or(0))
        } else {
            ENDOFCHAIN
        };
        sector_data.extend_from_slice(&next_difat.to_le_bytes());
    }

    // Build 512-byte CFBF v3 header.
    let mut header = [0u8; SECTOR_SIZE];
    if let Some(dst) = header.get_mut(0..8) {
        dst.copy_from_slice(&CFBF_MAGIC);
    }
    // Minor version 0x003E, Major version 0x0003, Byte order 0xFFFE
    write_u16_le(&mut header, 24, 0x003E);
    write_u16_le(&mut header, 26, 0x0003);
    write_u16_le(&mut header, 28, 0xFFFE);
    // Sector shift 9 (512B), Mini sector shift 6 (64B)
    write_u16_le(&mut header, 30, 0x0009);
    write_u16_le(&mut header, 32, 0x0006);
    // Number of directory sectors (0 for v3)
    write_u32_le(&mut header, 40, 0);
    // Number of FAT sectors
    write_u32_le(
        &mut header,
        44,
        u32::try_from(fat_sector_count).unwrap_or(0),
    );
    // First directory sector location
    write_u32_le(&mut header, 48, dir_start);
    // Transaction signature number (0)
    write_u32_le(&mut header, 52, 0);
    // Mini stream cutoff size (4096)
    write_u32_le(
        &mut header,
        56,
        u32::try_from(MINI_STREAM_CUTOFF).unwrap_or(4096),
    );
    // First MiniFAT sector location & count
    write_u32_le(&mut header, 60, mini_fat_start);
    write_u32_le(
        &mut header,
        64,
        u32::try_from(mini_fat_sector_count).unwrap_or(0),
    );
    // First DIFAT sector location & count
    write_u32_le(&mut header, 68, first_difat_sector);
    write_u32_le(
        &mut header,
        72,
        u32::try_from(difat_sector_count).unwrap_or(0),
    );
    // Header DIFAT array (109 slots starting at offset 76)
    for i in 0..HEADER_DIFAT_SLOTS {
        let sid = fat_sector_ids.get(i).copied().unwrap_or(FREESECT);
        write_u32_le(&mut header, 76 + i * 4, sid);
    }

    let mut out = Vec::with_capacity(SECTOR_SIZE.saturating_add(sector_data.len()));
    out.extend_from_slice(&header);
    out.extend_from_slice(&sector_data);
    out
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
mod tests {
    use super::*;

    fn read_u16(buf: &[u8], off: usize) -> u16 {
        u16::from_le_bytes([buf[off], buf[off + 1]])
    }

    fn read_u32(buf: &[u8], off: usize) -> u32 {
        u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
    }

    fn read_u64(buf: &[u8], off: usize) -> u64 {
        u64::from_le_bytes([
            buf[off],
            buf[off + 1],
            buf[off + 2],
            buf[off + 3],
            buf[off + 4],
            buf[off + 5],
            buf[off + 6],
            buf[off + 7],
        ])
    }

    fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
        !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn builds_valid_cfbf_v3_msg_with_minifat_and_properties() {
        let subject = "Quarterly Report — Q4";
        let plain = "Hello Bob,\r\nPlease see the report.\r\n";
        let html = "<html><body><p>Hello Bob</p></body></html>";
        let headers = "From: Alice <alice@example.com>\r\nTo: Bob <bob@example.com>\r\n";

        let bytes = build_outlook_msg(
            subject,
            "Alice",
            "alice@example.com",
            "Bob <bob@example.com>",
            "",
            plain,
            Some(html),
            headers,
        );

        // Total length is a multiple of 512 bytes.
        assert_eq!(bytes.len() % SECTOR_SIZE, 0);
        // Header magic and core v3 parameters.
        assert_eq!(&bytes[0..8], &CFBF_MAGIC);
        assert_eq!(read_u16(&bytes, 24), 0x003E);
        assert_eq!(read_u16(&bytes, 26), 0x0003);
        assert_eq!(read_u16(&bytes, 28), 0xFFFE);
        assert_eq!(read_u16(&bytes, 30), 0x0009);
        assert_eq!(read_u16(&bytes, 32), 0x0006);
        assert_eq!(read_u32(&bytes, 56), 4096);

        let fat_sector_count = read_u32(&bytes, 44) as usize;
        let dir_start = read_u32(&bytes, 48);
        let mini_fat_start = read_u32(&bytes, 60);
        let mini_fat_count = read_u32(&bytes, 64) as usize;
        assert!(fat_sector_count >= 1);
        assert!(mini_fat_count >= 1);
        assert_ne!(dir_start, ENDOFCHAIN);
        assert_ne!(mini_fat_start, ENDOFCHAIN);

        // Reconstruct FAT and verify every FAT sector is marked FATSECT.
        let mut fat = Vec::new();
        for i in 0..fat_sector_count {
            let sid = read_u32(&bytes, 76 + i * 4);
            assert_ne!(sid, FREESECT);
            let off = (sid as usize + 1) * SECTOR_SIZE;
            for j in 0..U32S_PER_SECTOR {
                fat.push(read_u32(&bytes, off + j * 4));
            }
        }
        for i in 0..fat_sector_count {
            let sid = read_u32(&bytes, 76 + i * 4) as usize;
            assert_eq!(fat[sid], FATSECT);
        }

        // Verify directory sector chain and Root Entry.
        let mut dir_data = Vec::new();
        let mut cur = dir_start;
        while cur != ENDOFCHAIN {
            let off = (cur as usize + 1) * SECTOR_SIZE;
            dir_data.extend_from_slice(&bytes[off..off + SECTOR_SIZE]);
            cur = fat[cur as usize];
        }
        let root_name_len = read_u16(&dir_data, 64) as usize;
        assert_eq!(
            &dir_data[0..root_name_len],
            &utf16le_bytes("Root Entry", true)
        );
        assert_eq!(dir_data[66], OBJ_ROOT_STORAGE);
        let root_start = read_u32(&dir_data, 116);
        let root_size = read_u64(&dir_data, 120);
        assert_ne!(root_start, ENDOFCHAIN);
        assert!(root_size > 0);

        // Verify MiniFAT chain is valid.
        let mut mf_cur = mini_fat_start;
        let mut mf_sectors = 0usize;
        while mf_cur != ENDOFCHAIN {
            mf_cur = fat[mf_cur as usize];
            mf_sectors += 1;
        }
        assert_eq!(mf_sectors, mini_fat_count);

        // Verify UTF-16LE subject, plain body, message class, and HTML bytes exist.
        assert!(contains_bytes(&bytes, &utf16le_bytes("IPM.Note", true)));
        assert!(contains_bytes(&bytes, &utf16le_bytes(subject, true)));
        assert!(contains_bytes(&bytes, &utf16le_bytes(plain, true)));
        assert!(contains_bytes(&bytes, html.as_bytes()));
    }

    #[test]
    fn supports_large_body_outside_minifat() {
        let large_plain = "A".repeat(6000);
        let bytes = build_outlook_msg(
            "Big",
            "Alice",
            "alice@example.com",
            "Bob",
            "",
            &large_plain,
            None,
            "Subject: Big\r\n",
        );
        assert_eq!(&bytes[0..8], &CFBF_MAGIC);
        assert_eq!(bytes.len() % SECTOR_SIZE, 0);
        assert!(contains_bytes(&bytes, &utf16le_bytes(&large_plain, true)));
    }
}
