//! Integration tests for the `filecompact` command-line tool.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(feature = "png")]
use filecompact::{Mode, Options, compress};

const BIN: &str = env!("CARGO_BIN_EXE_filecompact");

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A fresh temporary directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "filecompact-cli-{}-{}-{n}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    #[cfg(feature = "png")]
    fn copy_fixture(&self, name: &str) -> PathBuf {
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let dst = self.0.join(name);
        std::fs::copy(src, &dst).unwrap();
        dst
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run filecompact")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn code(out: &Output) -> i32 {
    out.status.code().expect("exit code")
}

#[test]
fn help_and_version_succeed() {
    let dir = TempDir::new();
    let help = run(dir.path(), &["--help"]);
    assert_eq!(code(&help), 0);
    let text = stdout(&help);
    for flag in [
        "--lossy",
        "--quality",
        "--max-input-bytes",
        "--max-decompressed-bytes",
        "--max-width",
        "--max-height",
        "--max-pixels",
        "--in-place",
        "--force",
        "--output",
    ] {
        assert!(text.contains(flag), "help is missing {flag}");
    }

    let version = run(dir.path(), &["--version"]);
    assert_eq!(code(&version), 0);
    assert_eq!(
        stdout(&version).trim(),
        format!("filecompact {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn usage_errors_exit_with_code_2() {
    let dir = TempDir::new();
    for args in [
        vec![],
        vec!["a.png", "b.png", "c.png"],
        vec!["--unknown", "a.png"],
        vec!["--quality"],
        vec!["--quality", "0", "a.png"],
        vec!["--quality", "101", "a.png"],
        vec!["--quality", "abc", "a.png"],
        vec!["--quality", "300", "a.png"],
        vec!["--max-input-bytes", "big", "a.png"],
        vec!["--max-width", "-5", "a.png"],
        vec!["--in-place", "-o", "b.png", "a.png"],
        vec!["--in-place", "a.png", "b.png"],
        vec!["-o", "b.png", "a.png", "c.png"],
    ] {
        let out = run(dir.path(), &args);
        assert_eq!(code(&out), 2, "args {args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains("filecompact:"), "args {args:?}");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn missing_input_file_exits_with_code_1() {
    let dir = TempDir::new();
    let out = run(dir.path(), &["does-not-exist.png"]);
    assert_eq!(code(&out), 1);
    assert!(stderr(&out).contains("cannot read"));
}

#[test]
fn unsupported_input_exits_with_code_1_and_writes_nothing() {
    let dir = TempDir::new();
    std::fs::write(dir.path().join("notes.txt"), b"just some text").unwrap();
    let out = run(dir.path(), &["notes.txt"]);
    assert_eq!(code(&out), 1);
    assert!(!dir.path().join("notes.min.txt").exists());
}

#[cfg(feature = "png")]
mod png {
    use super::*;

    #[test]
    fn default_output_inserts_min_before_the_extension() {
        let dir = TempDir::new();
        let input = dir.copy_fixture("photo.png");
        let original = std::fs::read(&input).unwrap();

        let out = run(dir.path(), &["photo.png"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));

        let output_path = dir.path().join("photo.min.png");
        let written = std::fs::read(&output_path).unwrap();
        let expected = compress(&original, &Options::default()).unwrap();
        assert_eq!(written, expected.data);
        assert_eq!(std::fs::read(&input).unwrap(), original, "input untouched");

        let text = stdout(&out);
        assert!(
            text.contains(&format!(
                "{} -> {} bytes",
                expected.original_size, expected.compressed_size
            )),
            "{text}"
        );
        assert!(
            text.contains(&format!("changed: {}", expected.changed)),
            "{text}"
        );
        assert!(text.contains("photo.min.png"), "{text}");
    }

    #[test]
    fn file_without_extension_gets_min_suffix() {
        let dir = TempDir::new();
        let input = dir.copy_fixture("photo.png");
        std::fs::rename(&input, dir.path().join("photo")).unwrap();
        let out = run(dir.path(), &["photo"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        assert!(dir.path().join("photo.min").exists());
    }

    #[test]
    fn explicit_output_path_is_used() {
        let dir = TempDir::new();
        dir.copy_fixture("photo.png");
        for (args, name) in [
            (vec!["photo.png", "copy.png"], "copy.png"),
            (vec!["photo.png", "-o", "flag.png"], "flag.png"),
            (vec!["--output=equals.png", "photo.png"], "equals.png"),
        ] {
            let out = run(dir.path(), &args);
            assert_eq!(code(&out), 0, "{args:?}: {}", stderr(&out));
            assert!(dir.path().join(name).exists(), "{name}");
        }
        assert!(!dir.path().join("photo.min.png").exists());
    }

    #[test]
    fn refuses_to_overwrite_the_input_unless_in_place() {
        let dir = TempDir::new();
        let input = dir.copy_fixture("photo.png");
        let original = std::fs::read(&input).unwrap();

        for args in [
            vec!["photo.png", "photo.png"],
            vec!["photo.png", "-o", "./photo.png"],
            vec!["photo.png", "photo.png", "--force"],
            vec!["-o", "photo.png", "--force", "photo.png"],
        ] {
            let out = run(dir.path(), &args);
            assert_eq!(code(&out), 1, "{args:?}");
            assert!(stderr(&out).contains("--in-place"), "{}", stderr(&out));
            assert_eq!(std::fs::read(&input).unwrap(), original);
        }

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&input, dir.path().join("link.png")).unwrap();
            let out = run(dir.path(), &["photo.png", "link.png", "--force"]);
            assert_eq!(code(&out), 1, "symlink to the input must be refused");
            std::fs::hard_link(&input, dir.path().join("hard.png")).unwrap();
            let out = run(dir.path(), &["photo.png", "hard.png", "--force"]);
            assert_eq!(code(&out), 1, "hard link to the input must be refused");
            assert_eq!(std::fs::read(&input).unwrap(), original);
        }

        let out = run(dir.path(), &["photo.png", "--in-place"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        let expected = compress(&original, &Options::default()).unwrap();
        assert_eq!(std::fs::read(&input).unwrap(), expected.data);
        assert!(stdout(&out).contains("changed: true"));
        assert!(!dir.path().join("photo.min.png").exists());
    }

    #[test]
    fn existing_output_is_kept_unless_forced() {
        let dir = TempDir::new();
        dir.copy_fixture("photo.png");
        let existing = dir.path().join("photo.min.png");
        std::fs::write(&existing, b"keep me").unwrap();

        let out = run(dir.path(), &["photo.png"]);
        assert_eq!(code(&out), 1);
        assert!(stderr(&out).contains("--force"));
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");

        let out = run(dir.path(), &["photo.png", "--force"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        assert_ne!(std::fs::read(&existing).unwrap(), b"keep me");
    }

    #[test]
    fn lossy_and_quality_match_the_library() {
        let dir = TempDir::new();
        let input = dir.copy_fixture("photo.png");
        let original = std::fs::read(&input).unwrap();

        for (args, quality, name) in [
            (vec!["photo.png", "--lossy", "-o", "a.png"], 75, "a.png"),
            (
                vec!["photo.png", "--quality", "30", "-o", "b.png"],
                30,
                "b.png",
            ),
            (
                vec!["photo.png", "--lossy", "--quality=50", "-o", "c.png"],
                50,
                "c.png",
            ),
        ] {
            let out = run(dir.path(), &args);
            assert_eq!(code(&out), 0, "{args:?}: {}", stderr(&out));
            let expected = compress(
                &original,
                &Options {
                    mode: Mode::Lossy { quality },
                    ..Options::default()
                },
            )
            .unwrap();
            assert_eq!(std::fs::read(dir.path().join(name)).unwrap(), expected.data);
        }

        // Without --lossy the default stays lossless.
        let out = run(dir.path(), &["photo.png", "-o", "lossless.png"]);
        assert_eq!(code(&out), 0);
        let lossless = compress(&original, &Options::default()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("lossless.png")).unwrap(),
            lossless.data
        );
    }

    #[test]
    fn limits_are_enforced() {
        let dir = TempDir::new();
        dir.copy_fixture("photo.png");

        for args in [
            vec!["photo.png", "--max-input-bytes", "10"],
            vec!["photo.png", "--max-decompressed-bytes", "10"],
            vec!["photo.png", "--max-width", "1"],
            vec!["photo.png", "--max-height", "1"],
            vec!["photo.png", "--max-pixels", "1"],
            vec!["photo.png", "--max-input-bytes=10"],
        ] {
            let out = run(dir.path(), &args);
            assert_eq!(code(&out), 1, "{args:?}: {}", stdout(&out));
            assert!(!dir.path().join("photo.min.png").exists(), "{args:?}");
        }

        let out = run(dir.path(), &["photo.png", "--max-input-bytes", "0"]);
        assert_eq!(code(&out), 1, "zero limit is invalid");

        let out = run(
            dir.path(),
            &[
                "photo.png",
                "--max-input-bytes",
                "100000000",
                "--max-width",
                "100000",
                "--max-height",
                "100000",
                "--max-pixels",
                "1000000000",
            ],
        );
        assert_eq!(code(&out), 0, "{}", stderr(&out));
    }

    #[test]
    fn unchanged_file_is_reported_and_still_written() {
        let dir = TempDir::new();
        let input = dir.copy_fixture("photo.png");
        let first = run(dir.path(), &["photo.png"]);
        assert_eq!(code(&first), 0, "{}", stderr(&first));
        let minimized = std::fs::read(dir.path().join("photo.min.png")).unwrap();
        if minimized.len() == std::fs::metadata(&input).unwrap().len() as usize {
            return;
        }
        // Compressing an already minimized file again should not grow it.
        let out = run(dir.path(), &["photo.min.png"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        let text = stdout(&out);
        let again = std::fs::read(dir.path().join("photo.min.min.png")).unwrap();
        assert!(again.len() <= minimized.len());
        assert!(text.contains("changed: "), "{text}");
        if again == minimized {
            assert!(text.contains("changed: false"), "{text}");
        }
    }
}
