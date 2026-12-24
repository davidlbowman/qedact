use std::str::FromStr;

pub const DEFAULT_POLICY: &str = "apps/qedact/qedact.toml";
pub const DEFAULT_MODELS: &str = "models";

pub fn fail(message: &str) -> ! {
    eprintln!("{}: {message}", program_name());
    std::process::exit(2)
}

fn program_name() -> String {
    let invoked_as = std::env::args().next().unwrap_or_default();
    invoked_as.rsplit('/').next().unwrap_or_default().to_string()
}

pub fn workspace_path(path: &str) -> String {
    if path.starts_with('/') {
        return path.to_string();
    }
    match std::env::var("BUILD_WORKSPACE_DIRECTORY") {
        Ok(workspace) => format!("{workspace}/{path}"),
        Err(_) => path.to_string(),
    }
}

pub fn environment(name: &str) -> Option<String> {
    settings::text(name)
}

pub fn environment_or(name: &str, default: &str) -> String {
    settings::text_or(name, default)
}

pub fn environment_switch(name: &str) -> bool {
    settings::switch(name)
}

pub fn environment_number<Number: FromStr>(name: &str, default: Number) -> Number {
    settings::number(name, default).unwrap_or_else(|error| fail(&error))
}

pub fn read_file(path: &str) -> String {
    std::fs::read_to_string(workspace_path(path)).unwrap_or_else(|error| fail(&format!("{path}: {error}")))
}

pub fn write_file(path: &str, contents: &str) {
    std::fs::write(workspace_path(path), contents).unwrap_or_else(|error| fail(&format!("{path}: {error}")))
}

pub fn parse_file<Parsed>(path: &str, parse: impl Fn(&str) -> Result<Parsed, String>) -> Parsed {
    parse(&read_file(path)).unwrap_or_else(|error| fail(&format!("{path}: {error}")))
}

pub struct Flags {
    arguments: std::iter::Skip<std::env::Args>,
    usage: &'static str,
}

impl Flags {
    pub fn new(usage: &'static str) -> Flags {
        Flags { arguments: std::env::args().skip(1), usage }
    }

    pub fn positional(&mut self) -> String {
        self.arguments.next().unwrap_or_else(|| fail(self.usage))
    }

    pub fn next_flag(&mut self) -> Option<String> {
        let flag = self.arguments.next()?;
        if flag == "-h" || flag == "--help" {
            println!("{}", self.usage);
            std::process::exit(0);
        }
        Some(flag)
    }

    pub fn value(&mut self, flag: &str) -> String {
        self.arguments.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")))
    }

    pub fn number<Number: FromStr>(&mut self, flag: &str) -> Number {
        let value = self.value(flag);
        value.parse().unwrap_or_else(|_| fail(&format!("{flag} takes a number, not {value}")))
    }

    pub fn unknown(&self, flag: &str) -> ! {
        fail(&format!("unknown flag {flag}\n\n{}", self.usage))
    }
}

#[cfg(test)]
mod tests {
    use super::workspace_path;

    #[test]
    fn absolute_paths_stay_as_given() {
        assert_eq!(workspace_path("/etc/hosts"), "/etc/hosts");
    }
}
