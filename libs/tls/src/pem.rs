use crate::error::Error;

const BEGIN_PREFIX: &str = "-----BEGIN ";
const END_PREFIX: &str = "-----END ";
const BOUNDARY_SUFFIX: &str = "-----";

pub(crate) fn blocks(text: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut blocks = Vec::new();
    let mut open_block: Option<(String, String)> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(BEGIN_PREFIX) {
            let Some(label) = rest.strip_suffix(BOUNDARY_SUFFIX) else {
                return Err(Error::config("bad PEM BEGIN line"));
            };
            open_block = Some((label.to_string(), String::new()));
        } else if let Some(rest) = line.strip_prefix(END_PREFIX) {
            let Some((label, encoded)) = open_block.take() else {
                return Err(Error::config("PEM END without BEGIN"));
            };
            if rest.strip_suffix(BOUNDARY_SUFFIX) != Some(label.as_str()) {
                return Err(Error::Config(format!("PEM END doesn't match BEGIN {label}")));
            }
            let Some(contents) = base64::decode(&encoded) else {
                return Err(Error::Config(format!("bad base64 in PEM {label}")));
            };
            blocks.push((label, contents));
        } else if let Some((_, encoded)) = open_block.as_mut() {
            let is_rfc1421_header = line.contains(':');
            if !is_rfc1421_header {
                encoded.push_str(line);
            }
        }
    }
    Ok(blocks)
}

pub fn certificates(text: &str) -> Result<Vec<Vec<u8>>, Error> {
    Ok(blocks(text)?.into_iter().filter(|(label, _)| label == "CERTIFICATE").map(|(_, contents)| contents).collect())
}

pub(crate) fn read_file(path: &str) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|error| Error::Config(format!("{path}: {error}")))
}
