use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

const OWNER_ONLY_FILE: u32 = 0o600;
const OWNER_ONLY_FOLDER: u32 = 0o700;

pub fn create_folder(path: &str) -> Result<(), String> {
    DirBuilder::new().recursive(true).mode(OWNER_ONLY_FOLDER).create(path).map_err(|error| format!("{path}: {error}"))?;
    std::fs::set_permissions(path, Permissions::from_mode(OWNER_ONLY_FOLDER)).map_err(|error| format!("{path}: {error}"))
}

pub fn write_new(path: &str, contents: &[u8], overwrite: bool) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).mode(OWNER_ONLY_FILE);
    if overwrite {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = options.open(path).map_err(|error| format!("{path}: {error}"))?;
    file.set_permissions(Permissions::from_mode(OWNER_ONLY_FILE)).map_err(|error| format!("{path}: {error}"))?;
    file.write_all(contents).map_err(|error| format!("{path}: {error}"))
}

pub fn replace(path: &str, contents: &[u8]) -> Result<(), String> {
    let staged = format!("{path}.saving");
    write_new(&staged, contents, true)?;
    std::fs::rename(&staged, path).map_err(|error| format!("{path}: {error}"))
}
