//! Command-line tool for `filecompact`.
//!
//! Compresses one file with the library's [`compress`] function and writes the
//! result to a new file. Run `filecompact --help` for the full usage.

use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use filecompact::{Mode, Options, compress};

/// Lossy quality used when `--lossy` is given without `--quality`.
const DEFAULT_LOSSY_QUALITY: u8 = 75;

const USAGE: &str = "\
Usage: filecompact [OPTIONS] <INPUT> [OUTPUT]

Compress a PNG, JPEG, WebP, PDF, DOCX, XLSX, or PPTX file without changing its
format. The result is never larger than the input.

Output:
  By default the result goes to a new file with `.min` inserted before the
  extension (`report.pdf` becomes `report.min.pdf`, `photo` becomes
  `photo.min`). Give an output path as the second positional argument or with
  `-o/--output` to choose another location. An existing output file is never
  overwritten unless `--force` is given, and the input itself is never
  overwritten unless `--in-place` is given.

Options:
  -o, --output <PATH>               Write the result to PATH
      --in-place                    Overwrite the input file with the result
      --force                       Replace an existing output file (not the input)
      --lossy                       Use lossy compression (quality 75 by default)
      --quality <1-100>             Lossy quality; implies --lossy
      --max-input-bytes <BYTES>     Largest accepted input (default 20971520)
      --max-decompressed-bytes <BYTES>
                                    Largest accepted expanded size (default 536870912)
      --max-width <PIXELS>          Largest accepted image width (default 32768)
      --max-height <PIXELS>         Largest accepted image height (default 32768)
      --max-pixels <PIXELS>         Largest accepted image area (default 100000000)
  -h, --help                        Print this help
  -V, --version                     Print the version

Exit codes:
  0  success
  1  the file could not be read, compressed, or written, or writing was refused
  2  invalid command-line usage
";

/// Exit code for a runtime failure (I/O, compression, refused overwrite).
const EXIT_FAILURE: u8 = 1;
/// Exit code for invalid command-line usage.
const EXIT_USAGE: u8 = 2;

#[derive(Debug, Default)]
struct Cli {
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    output_flag: bool,
    in_place: bool,
    force: bool,
    lossy: bool,
    quality: Option<u8>,
    options: Options,
}

enum Action {
    Run(Cli),
    Help,
    Version,
}

/// A usage error, printed with the usage hint and exit code 2.
#[derive(Debug)]
struct UsageError(String);

fn usage_err<T>(message: impl Into<String>) -> Result<T, UsageError> {
    Err(UsageError(message.into()))
}

fn parse_number<T: std::str::FromStr>(flag: &str, value: &OsStr) -> Result<T, UsageError> {
    let Some(text) = value.to_str() else {
        return usage_err(format!("{flag} needs a number"));
    };
    text.parse::<T>()
        .map_err(|_| UsageError(format!("{flag} needs a whole number, got `{text}`")))
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Action, UsageError> {
    let mut cli = Cli {
        options: Options::default(),
        ..Cli::default()
    };
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut args = args.into_iter();
    let mut only_positional = false;

    while let Some(arg) = args.next() {
        if only_positional || !arg.to_str().is_some_and(|s| s.starts_with('-') && s != "-") {
            positional.push(PathBuf::from(arg));
            continue;
        }
        let text = arg.to_str().unwrap_or_default().to_owned();
        if text == "--" {
            only_positional = true;
            continue;
        }
        let (flag, inline) = match text.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_owned(), Some(OsString::from(value)))
            }
            _ => (text.clone(), None),
        };
        let mut value = |name: &str| -> Result<OsString, UsageError> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            match args.next() {
                Some(v) if !v.to_str().is_some_and(|s| s.starts_with("--")) => Ok(v),
                _ => usage_err(format!("{name} needs a value")),
            }
        };
        let no_value = |inline: &Option<OsString>| -> Result<(), UsageError> {
            if inline.is_some() {
                usage_err(format!("{flag} does not take a value"))
            } else {
                Ok(())
            }
        };

        match flag.as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "-o" | "--output" => {
                if cli.output_flag {
                    return usage_err("--output was given more than once");
                }
                cli.output = Some(PathBuf::from(value("--output")?));
                cli.output_flag = true;
            }
            "--in-place" => {
                no_value(&inline)?;
                cli.in_place = true;
            }
            "--force" => {
                no_value(&inline)?;
                cli.force = true;
            }
            "--lossy" => {
                no_value(&inline)?;
                cli.lossy = true;
            }
            "--quality" => {
                let raw = value("--quality")?;
                let quality: u8 = parse_number("--quality", &raw)?;
                if !(1..=100).contains(&quality) {
                    return usage_err(format!(
                        "--quality must be between 1 and 100, got {quality}"
                    ));
                }
                cli.quality = Some(quality);
            }
            "--max-input-bytes" => {
                cli.options.max_input_bytes = parse_number(&flag, &value(&flag)?)?;
            }
            "--max-decompressed-bytes" => {
                cli.options.max_decompressed_bytes = parse_number(&flag, &value(&flag)?)?;
            }
            "--max-width" => {
                cli.options.max_width = parse_number(&flag, &value(&flag)?)?;
            }
            "--max-height" => {
                cli.options.max_height = parse_number(&flag, &value(&flag)?)?;
            }
            "--max-pixels" => {
                cli.options.max_pixels = parse_number(&flag, &value(&flag)?)?;
            }
            _ => return usage_err(format!("unknown option `{text}`")),
        }
    }

    let mut positional = positional.into_iter();
    cli.input = positional.next();
    if let Some(second) = positional.next() {
        if cli.output_flag {
            return usage_err(
                "give the output path either as an argument or with --output, not both",
            );
        }
        cli.output = Some(second);
    }
    if positional.next().is_some() {
        return usage_err("too many file arguments");
    }
    if cli.input.is_none() {
        return usage_err("missing input file");
    }
    if cli.in_place && cli.output.is_some() {
        return usage_err("--in-place cannot be combined with an output path");
    }

    if cli.lossy || cli.quality.is_some() {
        cli.options.mode = Mode::Lossy {
            quality: cli.quality.unwrap_or(DEFAULT_LOSSY_QUALITY),
        };
    }
    Ok(Action::Run(cli))
}

/// Builds `report.min.pdf` from `report.pdf`, keeping the directory.
fn default_output_path(input: &Path) -> PathBuf {
    let name = input.file_name().unwrap_or(OsStr::new("output"));
    let as_path = Path::new(name);
    let mut new_name = OsString::new();
    match (as_path.file_stem(), as_path.extension()) {
        (Some(stem), Some(ext)) => {
            new_name.push(stem);
            new_name.push(".min.");
            new_name.push(ext);
        }
        _ => {
            new_name.push(name);
            new_name.push(".min");
        }
    }
    input.with_file_name(new_name)
}

/// Whether two paths point at the same file, including through symlinks or hard links.
fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    if std::path::absolute(a)? == std::path::absolute(b)? {
        return Ok(true);
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b))
        && ca == cb
    {
        return Ok(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b))
            && ma.dev() == mb.dev()
            && ma.ino() == mb.ino()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn fail(message: impl std::fmt::Display) -> u8 {
    eprintln!("filecompact: {message}");
    EXIT_FAILURE
}

fn run(cli: Cli) -> u8 {
    let input_path = cli.input.clone().expect("parser requires an input");
    let output_path = if cli.in_place {
        input_path.clone()
    } else {
        cli.output
            .clone()
            .unwrap_or_else(|| default_output_path(&input_path))
    };

    let targets_input = match same_file(&input_path, &output_path) {
        Ok(same) => same,
        Err(err) => return fail(format!("cannot resolve paths: {err}")),
    };
    if targets_input && !cli.in_place {
        return fail(format!(
            "refusing to overwrite the input `{}`; pass --in-place to replace it",
            input_path.display()
        ));
    }
    let input = match fs::read(&input_path) {
        Ok(bytes) => bytes,
        Err(err) => return fail(format!("cannot read `{}`: {err}", input_path.display())),
    };
    let output = match compress(&input, &cli.options) {
        Ok(output) => output,
        Err(err) => return fail(format!("`{}`: {err}", input_path.display())),
    };

    if !targets_input && output_path.exists() && !cli.force {
        return fail(format!(
            "output `{}` already exists; pass --force to replace it",
            output_path.display()
        ));
    }

    let written = if targets_input || cli.force {
        fs::write(&output_path, &output.data)
    } else {
        // create_new fails if the file appeared after the existence check.
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output_path)
            .and_then(|mut file| file.write_all(&output.data))
    };
    if let Err(err) = written {
        if err.kind() == io::ErrorKind::AlreadyExists {
            return fail(format!(
                "output `{}` already exists; pass --force to replace it",
                output_path.display()
            ));
        }
        return fail(format!("cannot write `{}`: {err}", output_path.display()));
    }

    println!(
        "{}: {} -> {} bytes (changed: {}) -> {}",
        input_path.display(),
        output.original_size,
        output.compressed_size,
        output.changed,
        output_path.display()
    );
    0
}

fn main() -> ExitCode {
    match parse(std::env::args_os().skip(1)) {
        Ok(Action::Help) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Action::Version) => {
            println!("filecompact {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Action::Run(cli)) => ExitCode::from(run(cli)),
        Err(UsageError(message)) => {
            eprintln!("filecompact: {message}");
            eprintln!("Try `filecompact --help` for usage.");
            ExitCode::from(EXIT_USAGE)
        }
    }
}
