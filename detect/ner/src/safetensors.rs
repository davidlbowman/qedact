use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};

const HEADER_LENGTH_BYTES: usize = 8;
const METADATA_KEY: &str = "__metadata__";
const BYTES_PER_READ: usize = 1 << 20;
const F32: &str = "F32";
const I16: &str = "I16";
const I8: &str = "I8";

pub struct Tensors {
    path: String,
    tensors: HashMap<String, TensorEntry>,
}

struct TensorEntry {
    dtype: String,
    shape: Vec<usize>,
    begin: usize,
    end: usize,
}

pub enum Values<'values> {
    F32(&'values [f32]),
    I16(&'values [i16]),
    I8(&'values [u8]),
}

impl Values<'_> {
    fn dtype(&self) -> &'static str {
        match self {
            Values::F32(_) => F32,
            Values::I16(_) => I16,
            Values::I8(_) => I8,
        }
    }

    fn count(&self) -> usize {
        match self {
            Values::F32(values) => values.len(),
            Values::I16(values) => values.len(),
            Values::I8(values) => values.len(),
        }
    }

    fn width(&self) -> usize {
        match self {
            Values::F32(_) => std::mem::size_of::<f32>(),
            Values::I16(_) => std::mem::size_of::<i16>(),
            Values::I8(_) => 1,
        }
    }

    fn write(&self, file: &mut impl Write) -> std::io::Result<()> {
        match self {
            Values::F32(values) => values.iter().try_for_each(|value| file.write_all(&value.to_le_bytes())),
            Values::I16(values) => values.iter().try_for_each(|value| file.write_all(&value.to_le_bytes())),
            Values::I8(values) => file.write_all(values),
        }
    }
}

impl Tensors {
    pub fn read(path: &str) -> Result<Tensors, String> {
        Tensors::read_header(path).map_err(|error| format!("{path}: {error}"))
    }

    fn read_header(path: &str) -> Result<Tensors, String> {
        let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let file_length = file.metadata().map_err(|error| error.to_string())?.len();
        let mut length = [0u8; HEADER_LENGTH_BYTES];
        file.read_exact(&mut length).map_err(|_| "too short for a header".to_string())?;
        let header_length = u64::from_le_bytes(length);
        if header_length > file_length - HEADER_LENGTH_BYTES as u64 {
            return Err("the header runs past the end".to_string());
        }
        let mut header = vec![0u8; header_length as usize];
        file.read_exact(&mut header).map_err(|error| error.to_string())?;
        let header = std::str::from_utf8(&header).map_err(|_| "the header isn't UTF-8".to_string())?;
        let header = json::parse(header).map_err(|error| format!("header, byte {}: {}", error.at, error.reason))?;
        let json::Value::Object(members) = header else {
            return Err("the header isn't an object".to_string());
        };
        let data_start = HEADER_LENGTH_BYTES + header_length as usize;
        let data_length = file_length as usize - data_start;
        let mut tensors = HashMap::new();
        for (name, value) in members {
            if name == METADATA_KEY {
                continue;
            }
            let entry = tensor_entry(&value, data_length).map_err(|error| format!("{name}: {error}"))?;
            tensors.insert(name, TensorEntry { begin: data_start + entry.begin, end: data_start + entry.end, ..entry });
        }
        Ok(Tensors { path: path.to_string(), tensors })
    }

    pub fn names_in_file_order(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.tensors.keys().map(String::as_str).collect();
        names.sort_by_key(|name| (self.tensors[*name].begin, *name));
        names
    }

    pub fn shape(&self, name: &str) -> Option<&[usize]> {
        self.tensors.get(name).map(|entry| entry.shape.as_slice())
    }

    pub fn holds(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    pub fn floats(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, String> {
        let mut floats = Vec::with_capacity(shape.iter().product());
        self.read_values(name, F32, shape, |bytes| floats.extend(bytes.chunks_exact(4).map(|float| f32::from_le_bytes([float[0], float[1], float[2], float[3]]))))?;
        Ok(floats)
    }

    pub fn int16s(&self, name: &str, shape: &[usize]) -> Result<Vec<i16>, String> {
        let mut integers = Vec::with_capacity(shape.iter().product());
        self.read_values(name, I16, shape, |bytes| integers.extend(bytes.chunks_exact(2).map(|integer| i16::from_le_bytes([integer[0], integer[1]]))))?;
        Ok(integers)
    }

    pub fn int8_bytes(&self, name: &str, shape: &[usize]) -> Result<Vec<u8>, String> {
        let mut integers = Vec::with_capacity(shape.iter().product());
        self.read_values(name, I8, shape, |bytes| integers.extend_from_slice(bytes))?;
        Ok(integers)
    }

    fn read_values(&self, name: &str, dtype: &str, shape: &[usize], mut take: impl FnMut(&[u8])) -> Result<(), String> {
        let entry = self.tensors.get(name).ok_or_else(|| format!("no tensor {name}"))?;
        if entry.dtype != dtype {
            return Err(format!("{name} is {}, not {dtype}", entry.dtype));
        }
        if entry.shape != shape {
            return Err(format!("{name} has shape {:?}, not {shape:?}", entry.shape));
        }
        let width = match dtype {
            F32 => std::mem::size_of::<f32>(),
            I16 => std::mem::size_of::<i16>(),
            _ => 1,
        };
        let mut remaining = entry.end - entry.begin;
        if remaining != width * shape.iter().product::<usize>() {
            return Err(format!("{name} has {remaining} bytes for shape {shape:?}"));
        }
        let failed = |error: std::io::Error| format!("{name}: {error}");
        let mut file = std::fs::File::open(&self.path).map_err(failed)?;
        file.seek(SeekFrom::Start(entry.begin as u64)).map_err(failed)?;
        let mut bytes = vec![0u8; remaining.min(BYTES_PER_READ)];
        while remaining > 0 {
            let wanted = remaining.min(bytes.len());
            file.read_exact(&mut bytes[..wanted]).map_err(failed)?;
            take(&bytes[..wanted]);
            remaining -= wanted;
        }
        Ok(())
    }
}

pub fn write_safetensors(path: &str, tensors: &[(&str, Vec<usize>, &[f32])]) -> Result<(), String> {
    let tensors: Vec<(&str, Vec<usize>, Values)> = tensors.iter().map(|(name, shape, values)| (*name, shape.clone(), Values::F32(values))).collect();
    write_tensors(path, &tensors)
}

pub fn write_tensors(path: &str, tensors: &[(&str, Vec<usize>, Values)]) -> Result<(), String> {
    let mut header = String::from("{\"__metadata__\":{\"format\":\"pt\"}");
    let mut offset = 0;
    for (name, shape, values) in tensors {
        if shape.iter().product::<usize>() != values.count() {
            return Err(format!("{name} has {} values for shape {shape:?}", values.count()));
        }
        header.push(',');
        json::write_string(&mut header, name);
        let sizes: Vec<String> = shape.iter().map(usize::to_string).collect();
        let end = offset + values.count() * values.width();
        header.push_str(&format!(":{{\"dtype\":\"{}\",\"shape\":[{}],\"data_offsets\":[{offset},{end}]}}", values.dtype(), sizes.join(",")));
        offset = end;
    }
    header.push('}');
    while (HEADER_LENGTH_BYTES + header.len()) % HEADER_LENGTH_BYTES != 0 {
        header.push(' ');
    }
    let partial = format!("{path}.partial");
    let failed = |error: std::io::Error| format!("{partial}: {error}");
    let mut file = std::io::BufWriter::new(std::fs::File::create(&partial).map_err(failed)?);
    file.write_all(&(header.len() as u64).to_le_bytes()).map_err(failed)?;
    file.write_all(header.as_bytes()).map_err(failed)?;
    for (_, _, values) in tensors {
        values.write(&mut file).map_err(failed)?;
    }
    file.into_inner().map_err(|error| failed(error.into_error()))?.sync_all().map_err(failed)?;
    std::fs::rename(&partial, path).map_err(|error| format!("{path}: {error}"))
}

fn tensor_entry(value: &json::Value, data_length: usize) -> Result<TensorEntry, String> {
    let dtype = value.get("dtype").and_then(json::Value::as_str).ok_or("no dtype")?.to_string();
    let mut shape = Vec::new();
    for size in value.get("shape").and_then(json::Value::as_array).ok_or("no shape")? {
        shape.push(size.as_u64().ok_or("a size isn't a number")? as usize);
    }
    let offsets = value.get("data_offsets").and_then(json::Value::as_array).ok_or("no data_offsets")?;
    let [begin, end] = offsets.as_slice() else {
        return Err("data_offsets isn't a pair".to_string());
    };
    let begin = begin.as_u64().ok_or("bad offset")? as usize;
    let end = end.as_u64().ok_or("bad offset")? as usize;
    if begin > end || end > data_length {
        return Err("its bytes lie outside the file".to_string());
    }
    Ok(TensorEntry { dtype, shape, begin, end })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_path(name: &str) -> String {
        std::env::temp_dir().join(format!("ner-safetensors-{name}-{}", std::process::id())).to_string_lossy().to_string()
    }

    fn file_of(header: &str, data: &[u8]) -> Vec<u8> {
        let mut file = (header.len() as u64).to_le_bytes().to_vec();
        file.extend_from_slice(header.as_bytes());
        file.extend_from_slice(data);
        file
    }

    fn read_bytes(name: &str, file: &[u8]) -> Result<Tensors, String> {
        let path = temporary_path(name);
        std::fs::write(&path, file).unwrap();
        let tensors = Tensors::read(&path);
        std::fs::remove_file(&path).unwrap();
        tensors
    }

    #[test]
    fn reads_floats_of_the_right_shape() {
        let header = r#"{"__metadata__":{"format":"pt"},"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        let mut data = 1.5f32.to_le_bytes().to_vec();
        data.extend_from_slice(&(-2.0f32).to_le_bytes());
        let path = temporary_path("floats");
        std::fs::write(&path, file_of(header, &data)).unwrap();
        let tensors = Tensors::read(&path).unwrap();
        assert_eq!(tensors.floats("w", &[2]).unwrap(), vec![1.5, -2.0]);
        assert!(tensors.floats("w", &[1, 2]).is_err());
        assert!(tensors.floats("v", &[2]).is_err());
        assert!(tensors.int16s("w", &[2]).is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn reads_back_what_it_writes() {
        let path = temporary_path("round-trip");
        write_safetensors(&path, &[("a.weight", vec![2, 1], &[1.0, -0.5]), ("b", vec![1], &[3.25])]).unwrap();
        let tensors = Tensors::read(&path).unwrap();
        assert_eq!(tensors.floats("a.weight", &[2, 1]).unwrap(), vec![1.0, -0.5]);
        assert_eq!(tensors.floats("b", &[1]).unwrap(), vec![3.25]);
        assert_eq!(tensors.names_in_file_order(), vec!["a.weight", "b"]);
        std::fs::remove_file(&path).unwrap();
        assert!(write_safetensors(&path, &[("c", vec![3], &[1.0])]).is_err());
    }

    #[test]
    fn reads_back_integers_of_each_width() {
        let path = temporary_path("integers");
        let many: Vec<i16> = (0..BYTES_PER_READ as i32).map(|index| (index % 2001 - 1000) as i16).collect();
        let tensors = [("wide", vec![3], Values::I16(&[-1023, 0, 1023])), ("narrow", vec![2, 2], Values::I8(&[0x81, 0, 1, 0x7f])), ("many", vec![many.len()], Values::I16(&many))];
        write_tensors(&path, &tensors).unwrap();
        let tensors = Tensors::read(&path).unwrap();
        assert_eq!(tensors.int16s("wide", &[3]).unwrap(), vec![-1023, 0, 1023]);
        assert_eq!(tensors.int8_bytes("narrow", &[2, 2]).unwrap(), vec![0x81, 0, 1, 0x7f]);
        assert_eq!(tensors.int16s("many", &[many.len()]).unwrap(), many);
        assert_eq!(tensors.shape("narrow"), Some(&[2, 2][..]));
        assert!(tensors.floats("wide", &[3]).is_err());
        assert!(tensors.holds("wide") && !tensors.holds("absent"));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn refuses_truncated_or_malformed_files() {
        assert!(read_bytes("short", &[1, 2, 3]).is_err());
        assert!(read_bytes("array", &file_of("[]", &[])).is_err());
        let past_the_end = r#"{"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        assert!(read_bytes("past", &file_of(past_the_end, &[0; 4])).is_err());
        let mut header_too_long = file_of("{}", &[]);
        header_too_long[0] = 200;
        assert!(read_bytes("long", &header_too_long).is_err());
    }
}
