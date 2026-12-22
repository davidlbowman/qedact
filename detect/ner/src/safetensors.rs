use std::collections::HashMap;

const HEADER_LENGTH_BYTES: usize = 8;
const METADATA_KEY: &str = "__metadata__";
const F32_BYTES: usize = 4;

pub struct Tensors {
    file: Vec<u8>,
    tensors: HashMap<String, TensorEntry>,
}

struct TensorEntry {
    dtype: String,
    shape: Vec<usize>,
    begin: usize,
    end: usize,
}

impl Tensors {
    pub fn read(path: &str) -> Result<Tensors, String> {
        let file = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
        Tensors::parse(file).map_err(|error| format!("{path}: {error}"))
    }

    pub fn parse(file: Vec<u8>) -> Result<Tensors, String> {
        let Some((length, rest)) = file.split_first_chunk::<HEADER_LENGTH_BYTES>() else {
            return Err("too short for a header".to_string());
        };
        let header_length = u64::from_le_bytes(*length);
        if header_length > rest.len() as u64 {
            return Err("the header runs past the end".to_string());
        }
        let data_start = HEADER_LENGTH_BYTES + header_length as usize;
        let header = std::str::from_utf8(&file[HEADER_LENGTH_BYTES..data_start]).map_err(|_| "the header isn't UTF-8".to_string())?;
        let header = json::parse(header).map_err(|error| format!("header, byte {}: {}", error.at, error.reason))?;
        let json::Value::Object(members) = header else {
            return Err("the header isn't an object".to_string());
        };
        let data_length = file.len() - data_start;
        let mut tensors = HashMap::new();
        for (name, value) in members {
            if name == METADATA_KEY {
                continue;
            }
            let entry = tensor_entry(&value, data_length).map_err(|error| format!("{name}: {error}"))?;
            tensors.insert(name, TensorEntry { begin: data_start + entry.begin, end: data_start + entry.end, ..entry });
        }
        Ok(Tensors { file, tensors })
    }

    pub fn floats(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, String> {
        let entry = self.tensors.get(name).ok_or_else(|| format!("no tensor {name}"))?;
        if entry.dtype != "F32" {
            return Err(format!("{name} is {}, not F32", entry.dtype));
        }
        if entry.shape != shape {
            return Err(format!("{name} has shape {:?}, not {shape:?}", entry.shape));
        }
        let bytes = &self.file[entry.begin..entry.end];
        if bytes.len() != F32_BYTES * shape.iter().product::<usize>() {
            return Err(format!("{name} has {} bytes for shape {shape:?}", bytes.len()));
        }
        Ok(bytes.chunks_exact(F32_BYTES).map(|float| f32::from_le_bytes([float[0], float[1], float[2], float[3]])).collect())
    }
}

pub fn write_safetensors(path: &str, tensors: &[(&str, Vec<usize>, &[f32])]) -> Result<(), String> {
    use std::io::Write;
    let mut header = String::from("{\"__metadata__\":{\"format\":\"pt\"}");
    let mut offset = 0;
    for (name, shape, values) in tensors {
        if shape.iter().product::<usize>() != values.len() {
            return Err(format!("{name} has {} values for shape {shape:?}", values.len()));
        }
        header.push(',');
        json::write_string(&mut header, name);
        let sizes: Vec<String> = shape.iter().map(usize::to_string).collect();
        let end = offset + values.len() * F32_BYTES;
        header.push_str(&format!(":{{\"dtype\":\"F32\",\"shape\":[{}],\"data_offsets\":[{offset},{end}]}}", sizes.join(",")));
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
        for value in values.iter() {
            file.write_all(&value.to_le_bytes()).map_err(failed)?;
        }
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

    fn safetensors_file(header: &str, data: &[u8]) -> Vec<u8> {
        let mut file = (header.len() as u64).to_le_bytes().to_vec();
        file.extend_from_slice(header.as_bytes());
        file.extend_from_slice(data);
        file
    }

    #[test]
    fn reads_floats_of_the_right_shape() {
        let header = r#"{"__metadata__":{"format":"pt"},"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        let mut data = 1.5f32.to_le_bytes().to_vec();
        data.extend_from_slice(&(-2.0f32).to_le_bytes());
        let tensors = Tensors::parse(safetensors_file(header, &data)).unwrap();
        assert_eq!(tensors.floats("w", &[2]).unwrap(), vec![1.5, -2.0]);
        assert!(tensors.floats("w", &[1, 2]).is_err());
        assert!(tensors.floats("v", &[2]).is_err());
    }

    #[test]
    fn reads_back_what_it_writes() {
        let path = std::env::temp_dir().join(format!("ner-safetensors-{}", std::process::id())).to_string_lossy().to_string();
        write_safetensors(&path, &[("a.weight", vec![2, 1], &[1.0, -0.5]), ("b", vec![1], &[3.25])]).unwrap();
        let tensors = Tensors::read(&path).unwrap();
        assert_eq!(tensors.floats("a.weight", &[2, 1]).unwrap(), vec![1.0, -0.5]);
        assert_eq!(tensors.floats("b", &[1]).unwrap(), vec![3.25]);
        std::fs::remove_file(&path).unwrap();
        assert!(write_safetensors(&path, &[("c", vec![3], &[1.0])]).is_err());
    }

    #[test]
    fn refuses_truncated_or_malformed_files() {
        assert!(Tensors::parse(vec![1, 2, 3]).is_err());
        assert!(Tensors::parse(safetensors_file("[]", &[])).is_err());
        let past_the_end = r#"{"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        assert!(Tensors::parse(safetensors_file(past_the_end, &[0; 4])).is_err());
        let mut header_too_long = safetensors_file("{}", &[]);
        header_too_long[0] = 200;
        assert!(Tensors::parse(header_too_long).is_err());
    }
}
