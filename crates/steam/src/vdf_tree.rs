//! Lossless binary VDF tree, for editing `shortcuts.vdf` without dropping
//! fields we don't model (`FlatpakAppID`, `sortas`, whatever Steam adds next).

use crate::SteamError;

const TYPE_MAP: u8 = 0x00;
const TYPE_STRING: u8 = 0x01;
const TYPE_INT32: u8 = 0x02;
const TYPE_FLOAT32: u8 = 0x03;
const TYPE_UINT64: u8 = 0x07;
const TYPE_END: u8 = 0x08;
const TYPE_INT64: u8 = 0x0A;

/// The file comes from the target and is hostile: bound the nesting.
const MAX_DEPTH: usize = 32;

/// Ordered key/value pairs; keys and strings stay raw bytes so a rewrite is exact.
pub type VdfMap = Vec<(Vec<u8>, VdfValue)>;

/// A binary VDF value.
#[derive(Debug, Clone, PartialEq)]
pub enum VdfValue {
    Map(VdfMap),
    Str(Vec<u8>),
    Int(i32),
    Float(f32),
    U64(u64),
    I64(i64),
}

/// Parses a binary VDF document (the top-level map, up to its end marker).
pub fn parse_tree(data: &[u8]) -> Result<VdfMap, SteamError> {
    let mut pos = 0;
    let map = read_map(data, &mut pos, 0)?;
    Ok(map)
}

/// Serializes a tree back to the exact binary layout Steam reads.
pub fn write_tree(map: &VdfMap) -> Vec<u8> {
    let mut out = Vec::new();
    write_map(map, &mut out);
    out
}

/// Finds a value by key, case-insensitively (Steam itself mixes `appid`/`AppName`).
pub fn get<'a>(map: &'a VdfMap, key: &str) -> Option<&'a VdfValue> {
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key.as_bytes()))
        .map(|(_, v)| v)
}

/// Sets a value by key, replacing the existing one or appending it.
pub fn set(map: &mut VdfMap, key: &str, value: VdfValue) {
    match map
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(key.as_bytes()))
    {
        Some((_, v)) => *v = value,
        None => map.push((key.as_bytes().to_vec(), value)),
    }
}

/// Sets the `icon` of the shortcut whose appid matches, as the Decky plugin does.
/// Returns false when Steam has not flushed that shortcut to disk yet.
pub fn set_shortcut_icon(root: &mut VdfMap, app_id: u32, icon_path: &str) -> bool {
    let Some(VdfValue::Map(shortcuts)) = root
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(b"shortcuts"))
        .map(|(_, v)| v)
    else {
        return false;
    };

    for (_, entry) in shortcuts.iter_mut() {
        let VdfValue::Map(fields) = entry else {
            continue;
        };
        // Stored signed; Steam's 32-bit shortcut ids always have the top bit set.
        let Some(VdfValue::Int(raw)) = get(fields, "appid") else {
            continue;
        };
        if (*raw as u32) | 0x8000_0000 == app_id {
            set(fields, "icon", VdfValue::Str(icon_path.as_bytes().to_vec()));
            return true;
        }
    }
    false
}

fn read_map(data: &[u8], pos: &mut usize, depth: usize) -> Result<VdfMap, SteamError> {
    if depth > MAX_DEPTH {
        return Err(invalid("nesting too deep"));
    }
    let mut map = Vec::new();
    loop {
        let tag = take_u8(data, pos)?;
        if tag == TYPE_END {
            return Ok(map);
        }
        let key = take_cstr(data, pos)?;
        let value = match tag {
            TYPE_MAP => VdfValue::Map(read_map(data, pos, depth + 1)?),
            TYPE_STRING => VdfValue::Str(take_cstr(data, pos)?),
            TYPE_INT32 => VdfValue::Int(i32::from_le_bytes(take_array(data, pos)?)),
            TYPE_FLOAT32 => VdfValue::Float(f32::from_le_bytes(take_array(data, pos)?)),
            TYPE_UINT64 => VdfValue::U64(u64::from_le_bytes(take_array(data, pos)?)),
            TYPE_INT64 => VdfValue::I64(i64::from_le_bytes(take_array(data, pos)?)),
            other => return Err(invalid(&format!("unknown type tag 0x{other:02x}"))),
        };
        map.push((key, value));
    }
}

fn write_map(map: &VdfMap, out: &mut Vec<u8>) {
    for (key, value) in map {
        let tag = match value {
            VdfValue::Map(_) => TYPE_MAP,
            VdfValue::Str(_) => TYPE_STRING,
            VdfValue::Int(_) => TYPE_INT32,
            VdfValue::Float(_) => TYPE_FLOAT32,
            VdfValue::U64(_) => TYPE_UINT64,
            VdfValue::I64(_) => TYPE_INT64,
        };
        out.push(tag);
        put_cstr(out, key);
        match value {
            VdfValue::Map(m) => write_map(m, out),
            VdfValue::Str(s) => put_cstr(out, s),
            VdfValue::Int(v) => out.extend_from_slice(&v.to_le_bytes()),
            VdfValue::Float(v) => out.extend_from_slice(&v.to_le_bytes()),
            VdfValue::U64(v) => out.extend_from_slice(&v.to_le_bytes()),
            VdfValue::I64(v) => out.extend_from_slice(&v.to_le_bytes()),
        }
    }
    out.push(TYPE_END);
}

fn put_cstr(out: &mut Vec<u8>, s: &[u8]) {
    // An interior NUL would end the string early and shift everything after it.
    out.extend(s.iter().copied().filter(|b| *b != 0));
    out.push(0);
}

fn take_u8(data: &[u8], pos: &mut usize) -> Result<u8, SteamError> {
    let b = *data
        .get(*pos)
        .ok_or_else(|| invalid("unexpected end of data"))?;
    *pos += 1;
    Ok(b)
}

fn take_array<const N: usize>(data: &[u8], pos: &mut usize) -> Result<[u8; N], SteamError> {
    let end = pos
        .checked_add(N)
        .ok_or_else(|| invalid("offset overflow"))?;
    let bytes = data
        .get(*pos..end)
        .ok_or_else(|| invalid("unexpected end of data"))?;
    *pos = end;
    let mut arr = [0u8; N];
    arr.copy_from_slice(bytes);
    Ok(arr)
}

fn take_cstr(data: &[u8], pos: &mut usize) -> Result<Vec<u8>, SteamError> {
    let rest = data
        .get(*pos..)
        .ok_or_else(|| invalid("unexpected end of data"))?;
    let len = rest
        .iter()
        .position(|b| *b == 0)
        .ok_or_else(|| invalid("unterminated string"))?;
    let s = rest.get(..len).unwrap_or_default().to_vec();
    *pos += len + 1;
    Ok(s)
}

fn invalid(msg: &str) -> SteamError {
    SteamError::Vdf(format!("invalid binary VDF: {msg}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut d = vec![TYPE_MAP];
        d.extend_from_slice(b"shortcuts\0");
        d.push(TYPE_MAP);
        d.extend_from_slice(b"0\0");
        d.push(TYPE_INT32);
        d.extend_from_slice(b"appid\0");
        d.extend_from_slice(&(0x9234_5678u32 as i32).to_le_bytes());
        d.push(TYPE_STRING);
        d.extend_from_slice(b"FlatpakAppID\0\0");
        d.push(TYPE_STRING);
        d.extend_from_slice(b"sortas\0Zelda\0");
        d.extend_from_slice(&[TYPE_END, TYPE_END, TYPE_END]);
        d
    }

    #[test]
    fn unknown_fields_round_trip() {
        let data = sample();
        let tree = parse_tree(&data).unwrap();
        assert_eq!(write_tree(&tree), data);
    }

    #[test]
    fn icon_lands_on_matching_shortcut() {
        let mut tree = parse_tree(&sample()).unwrap();
        assert!(!set_shortcut_icon(&mut tree, 0x8000_0001, "/x.png"));
        assert!(set_shortcut_icon(&mut tree, 0x9234_5678, "/g/1_icon.png"));
        let reparsed = parse_tree(&write_tree(&tree)).unwrap();
        let Some(VdfValue::Map(sc)) = get(&reparsed, "shortcuts") else {
            panic!("no shortcuts");
        };
        let Some((_, VdfValue::Map(entry))) = sc.first() else {
            panic!("no entry");
        };
        assert_eq!(
            get(entry, "icon"),
            Some(&VdfValue::Str(b"/g/1_icon.png".to_vec()))
        );
        assert_eq!(
            get(entry, "sortas"),
            Some(&VdfValue::Str(b"Zelda".to_vec()))
        );
    }

    #[test]
    fn hostile_input_errors() {
        assert!(parse_tree(&[]).is_err());
        assert!(parse_tree(&[TYPE_STRING, b'k']).is_err());
        assert!(parse_tree(&[0x42, b'k', 0]).is_err());
        assert!(parse_tree(&[TYPE_INT32, b'k', 0, 1, 2]).is_err());
        let deep: Vec<u8> = std::iter::repeat_n([TYPE_MAP, b'k', 0], 64)
            .flatten()
            .collect();
        assert!(parse_tree(&deep).is_err());
    }
}
