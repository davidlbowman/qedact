mod build;
mod capture;
mod inputs;
mod private_file;
mod review;
mod sample;

use cli::{fail, Flags};

const USAGE: &str = "label: turns your own OTLP telemetry into a labeled corpus for eval

  label capture --out DIR [--listen ADDR] [--requests N]
      receives OTLP/HTTP (protobuf or JSON, gzip or not) and saves each request in DIR
  label build --out FILE [--policy FILE] [--models DIR | --patterns-only]
              [--per-group N] [--max-texts N] [--seed N] [--force] INPUT...
      reads requests, samples the texts qedact would scan, and writes them pre-labeled
      by the detector and marked unreviewed
  label review FILE [--all]
      shows each unreviewed text with its labels marked, to accept, fix or drop

An INPUT is a file or a folder of files. A file is either the OTel Collector's file exporter
output (JSON lines, one export request per line, gzip or not) or one request body: JSON, or
protobuf with traces, logs or metrics in its name, as capture saves it.

Everything stays on this machine: nothing here sends telemetry anywhere. What capture and
build write holds your telemetry as it is, PHI included, so they write it readable by you
alone (folders 0700, files 0600). Keep it that way, and delete it when you are done.";

const PRIVACY_WARNING: &str = "label: this holds real telemetry, PHI included; it stays on this machine, readable by you alone";

fn main() {
    let mut flags = Flags::new(USAGE);
    match flags.positional().as_str() {
        "capture" => capture::run(flags),
        "build" => build::run(flags),
        "review" => review::run(flags),
        "-h" | "--help" => println!("{USAGE}"),
        other => fail(&format!("unknown command {other}\n\n{USAGE}")),
    }
}
