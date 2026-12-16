use std::io::{Error, ErrorKind, Result};

const ORIGINAL: &[u8] = b"rust_eh_personality";
const ISOLATED: &[u8] = b"jade_eh_personality";

/// The Rust staticlib embeds std. Isolate the small set of std symbols shared
/// with the host on MSVC, including when both use the same Rust toolchain.
/// Keep the archive's raw file and every member offset unchanged.
pub fn isolate_personality(bytes: &mut [u8]) -> Result<()> {
    if !bytes.starts_with(b"!<arch>\n") {
        return Err(invalid("expected a COFF static .lib archive"));
    }
    let import_descriptor = b"__IMPORT_DESCRIPTOR_JadeView\0";
    if bytes
        .windows(import_descriptor.len())
        .any(|name| name == import_descriptor)
    {
        return Err(invalid(
            "select JadeView_<arch>.lib, the .dll.lib import library requires a DLL",
        ));
    }
    let mut position = 8usize;
    let mut linker_member = 0;
    while position < bytes.len() {
        let header = bytes
            .get(position..position + 60)
            .ok_or_else(|| invalid("short archive member header"))?;
        if &header[58..60] != b"`\n" {
            return Err(invalid("invalid archive member header"));
        }
        let name = std::str::from_utf8(&header[..16])
            .map_err(|_| invalid("invalid archive member name"))?
            .trim();
        let is_linker_member = name == "/";
        let is_names = name == "//";
        let length: usize = std::str::from_utf8(&header[48..58])
            .map_err(|_| invalid("invalid archive member length"))?
            .trim()
            .parse()
            .map_err(|_| invalid("invalid archive member length"))?;
        let start = position + 60;
        let end = start
            .checked_add(length)
            .ok_or_else(|| invalid("archive member length overflow"))?;
        let member = bytes
            .get_mut(start..end)
            .ok_or_else(|| invalid("truncated archive member"))?;
        if is_linker_member {
            linker_member += 1;
            match linker_member {
                1 => {
                    let count = number(member, 0, true)? as usize;
                    let strings = member
                        .get_mut(table_end(4, count, 4)?..)
                        .ok_or_else(|| invalid("truncated linker names"))?;
                    rewrite_names(strings);
                }
                2 => {
                    let objects = number(member, 0, false)? as usize;
                    let offset = table_end(4, objects, 4)?;
                    let symbols = number(member, offset, false)? as usize;
                    rewrite_sorted_index(member, offset + 4, symbols)?;
                }
                _ => return Err(invalid("unexpected extra COFF linker index")),
            }
        } else if !is_names {
            rewrite_object(member)?;
        }
        position = end + (length & 1);
    }
    if linker_member == 0 {
        return Err(invalid(
            "the JadeView archive is missing its COFF linker index",
        ));
    }
    Ok(())
}

// The second linker index is sorted by name and stores a parallel array of
// object numbers. Keep both arrays aligned after renaming a symbol.
fn rewrite_sorted_index(member: &mut [u8], index_start: usize, count: usize) -> Result<()> {
    let string_start = table_end(index_start, count, 2)?;
    let (header, strings) = member
        .split_at_mut_checked(string_start)
        .ok_or_else(|| invalid("truncated sorted linker index"))?;
    if !strings.split(|byte| *byte == 0).take(count).any(needs_rewrite) {
        return Ok(());
    }
    let indices = header
        .get_mut(index_start..)
        .ok_or_else(|| invalid("truncated linker indices"))?;
    let mut entries = Vec::with_capacity(count);
    for (part, index) in strings
        .split_inclusive(|byte| *byte == 0)
        .take(count)
        .zip(indices.chunks_exact(2))
    {
        if !part.ends_with(&[0]) {
            return Err(invalid("unterminated linker symbol"));
        }
        let mut name = part.to_vec();
        rewrite_names(&mut name);
        entries.push((name, [index[0], index[1]]));
    }
    if entries.len() != count {
        return Err(invalid("truncated sorted linker names"));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut offset = 0;
    for ((name, index), slot) in entries.into_iter().zip(indices.chunks_exact_mut(2)) {
        strings[offset..offset + name.len()].copy_from_slice(&name);
        offset += name.len();
        slot.copy_from_slice(&index);
    }
    Ok(())
}

fn rewrite_object(object: &mut [u8]) -> Result<()> {
    let (pointer, count, entry_size) = match object {
        [0, 0, 0xff, 0xff, 2, 0, ..] => (48, 52, 20),
        [0x4c, 0x01, ..] | [0x64, 0x86, ..] | [0x64, 0xaa, ..] => (8, 12, 18),
        _ => return Ok(()),
    };
    let symbols = number(object, pointer, false)? as usize;
    if symbols == 0 {
        return Ok(());
    }
    let count = number(object, count, false)? as usize;
    let start = table_end(symbols, count, entry_size)?;
    let length = number(object, start, false)? as usize;
    if length == 0 {
        return Ok(());
    }
    if length < 4 {
        return Err(invalid("invalid COFF string table length"));
    }
    let end = table_end(start, length, 1)?;
    let names = object
        .get_mut(start + 4..end)
        .ok_or_else(|| invalid("truncated COFF string table"))?;
    rewrite_names(names);
    Ok(())
}

fn table_end(start: usize, count: usize, stride: usize) -> Result<usize> {
    count
        .checked_mul(stride)
        .and_then(|bytes| start.checked_add(bytes))
        .ok_or_else(|| invalid("COFF table offset overflow"))
}

fn panic_sentinel(name: &[u8]) -> bool {
    // Match std::panicking::EMPTY_PANIC, allowing the compiler's crate hash
    // and the optional x86 COFF underscore, but not similarly named symbols.
    let name = name.strip_prefix(b"__RN").map_or(name, |_| &name[1..]);
    name.strip_prefix(b"_RNvNtCs")
        .and_then(|name| name.strip_suffix(b"_3std9panicking11EMPTY_PANIC"))
        .is_some_and(|hash| !hash.is_empty() && hash.iter().all(u8::is_ascii_alphanumeric))
}

fn needs_rewrite(name: &[u8]) -> bool {
    name == ORIGINAL || name.strip_prefix(b"_") == Some(ORIGINAL) || panic_sentinel(name)
}

fn rewrite_names(bytes: &mut [u8]) {
    for name in bytes.split_mut(|byte| *byte == 0) {
        if name == ORIGINAL {
            name.copy_from_slice(ISOLATED);
        } else if name.strip_prefix(b"_") == Some(ORIGINAL) {
            name[1..].copy_from_slice(ISOLATED);
        } else if panic_sentinel(name) {
            let start = name.len() - b"EMPTY_PANIC".len();
            name[start..].copy_from_slice(b"JADEV_PANIC");
        }
    }
}

fn number(bytes: &[u8], offset: usize, big: bool) -> Result<u32> {
    let value: [u8; 4] = bytes
        .get(offset..offset + 4)
        .and_then(|part| part.try_into().ok())
        .ok_or_else(|| invalid("short COFF offset"))?;
    Ok(if big {
        u32::from_be_bytes(value)
    } else {
        u32::from_le_bytes(value)
    })
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_exact_rust_symbol_names_without_moving_offsets() {
        let mut names = *b"rust_eh_personality\0_rust_eh_personality\0not_rust_eh_personality\0";
        rewrite_names(&mut names);
        assert_eq!(
            &names,
            b"jade_eh_personality\0_jade_eh_personality\0not_rust_eh_personality\0"
        );
    }

    #[test]
    fn isolates_std_panic_sentinel_without_touching_other_crates() {
        let mut names = *b"_RNvNtCse32JJ5O6R1_3std9panicking11EMPTY_PANIC\0__RNvNtCs2a_3std9panicking11EMPTY_PANIC\0_RNvNtCs2a_5other9panicking11EMPTY_PANIC\0";
        assert!(names.split(|byte| *byte == 0).any(needs_rewrite));
        rewrite_names(&mut names);
        assert_eq!(
            &names,
            b"_RNvNtCse32JJ5O6R1_3std9panicking11JADEV_PANIC\0__RNvNtCs2a_3std9panicking11JADEV_PANIC\0_RNvNtCs2a_5other9panicking11EMPTY_PANIC\0"
        );
        assert!(!names.split(|byte| *byte == 0).any(needs_rewrite));
    }
}
