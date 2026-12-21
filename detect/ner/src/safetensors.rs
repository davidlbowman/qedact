//! Tensors from a `.safetensors` file: an 8-byte little-endian header length, a JSON header that
//! names each tensor's type, shape and byte range, and then the data.

use std::collections::HashMap;

/// The file's bytes, and where each tensor lies in them.
pub struct Tensors {
    data: Vec<u8>,
    entries: HashMap<String, Entry>,
}

struct Entry {
    dtype: String,
    shape: Vec<usize>,
    begin: usize,
    end: usize,
}

impl Tensors {
    pub fn read(path: &str) -> Result<Tensors, String> {
        let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        Tensors::parse(data).map_err(|e| format!("{path}: {e}"))
    }

    pub fn parse(data: Vec<u8>) -> Result<Tensors, String> {
        if data.len() < 8 {
            return Err("too short for a header".to_string());
        }
        let mut length = [0u8; 8];
        length.copy_from_slice(&data[..8]);
        let length = u64::from_le_bytes(length);
        if length > (data.len() - 8) as u64 {
            return Err("the header runs past the end".to_string());
        }
        let body = 8 + length as usize;
        let header = std::str::from_utf8(&data[8..body]).map_err(|_| "the header isn't UTF-8".to_string())?;
        let header = json::parse(header).map_err(|e| format!("header, byte {}: {}", e.at, e.reason))?;
        let json::Value::Object(members) = header else {
            return Err("the header isn't an object".to_string());
        };
        let mut entries = HashMap::new();
        for (name, value) in members {
            if name == "__metadata__" {
                continue;
            }
            let entry = entry(&value, data.len() - body).map_err(|e| format!("{name}: {e}"))?;
            entries.insert(name, Entry { begin: body + entry.begin, end: body + entry.end, ..entry });
        }
        Ok(Tensors { data, entries })
    }

    /// The tensor `name` as floats; it must be F32 and have `shape`.
    pub fn floats(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, String> {
        let entry = self.entries.get(name).ok_or_else(|| format!("no tensor {name}"))?;
        if entry.dtype != "F32" {
            return Err(format!("{name} is {}, not F32", entry.dtype));
        }
        if entry.shape != shape {
            return Err(format!("{name} has shape {:?}, not {shape:?}", entry.shape));
        }
        let bytes = &self.data[entry.begin..entry.end];
        if bytes.len() != 4 * shape.iter().product::<usize>() {
            return Err(format!("{name} has {} bytes for shape {shape:?}", bytes.len()));
        }
        let mut out = Vec::with_capacity(bytes.len() / 4);
        for quad in bytes.chunks_exact(4) {
            out.push(f32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]));
        }
        Ok(out)
    }
}

/// One tensor's header, with offsets relative to the data.
fn entry(value: &json::Value, data_len: usize) -> Result<Entry, String> {
    let dtype = value.get("dtype").and_then(|d| d.as_str()).ok_or("no dtype")?.to_string();
    let mut shape = Vec::new();
    for size in value.get("shape").and_then(|s| s.as_array()).ok_or("no shape")? {
        shape.push(size.as_u64().ok_or("a size isn't a number")? as usize);
    }
    let offsets = value.get("data_offsets").and_then(|o| o.as_array()).ok_or("no data_offsets")?;
    if offsets.len() != 2 {
        return Err("data_offsets isn't a pair".to_string());
    }
    let begin = offsets[0].as_u64().ok_or("bad offset")? as usize;
    let end = offsets[1].as_u64().ok_or("bad offset")? as usize;
    if begin > end || end > data_len {
        return Err("its bytes lie outside the file".to_string());
    }
    Ok(Entry { dtype, shape, begin, end })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(header: &str, data: &[u8]) -> Vec<u8> {
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn reads_floats() {
        let header = r#"{"__metadata__":{"format":"pt"},"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        let mut data = 1.5f32.to_le_bytes().to_vec();
        data.extend_from_slice(&(-2.0f32).to_le_bytes());
        let tensors = Tensors::parse(file(header, &data)).unwrap();
        assert_eq!(tensors.floats("w", &[2]).unwrap(), vec![1.5, -2.0]);
        assert!(tensors.floats("w", &[1, 2]).is_err());
        assert!(tensors.floats("v", &[2]).is_err());
    }

    #[test]
    fn refuses_bad_files() {
        assert!(Tensors::parse(vec![1, 2, 3]).is_err());
        assert!(Tensors::parse(file("[]", &[])).is_err());
        let past = r#"{"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        assert!(Tensors::parse(file(past, &[0; 4])).is_err());
        let mut long = file("{}", &[]);
        long[0] = 200;
        assert!(Tensors::parse(long).is_err());
    }
}
