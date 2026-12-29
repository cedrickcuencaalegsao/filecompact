# filecompact Roadmap

Version 1.0 covers both images and documents. Work through the milestones in order, since the document code depends on the image code.

## Milestone 1: Foundation

- [ ] Confirm that `filecompact` is free on crates.io (checked Dec 28, 2026: not free. `filecompact` 0.1.0 was published to crates.io by cedrickcuencaalegsao from this repository, so the name is taken, by this project itself)
- [x] Add the Apache-2.0 `LICENSE` file
- [x] Define `compress()`, `Options`, `Mode`, `Output` and `Error`
- [x] Detect file types from their contents
- [x] Enforce input size, decompressed size and image dimension limits
- [x] Return the original data when the result is not smaller
- [x] Set up CI: tests, `clippy`, `rustfmt`

## Milestone 2: Images

- [x] PNG: lossless optimization
- [x] PNG: lossy color reduction (choose a library with a compatible license)
- [x] JPEG: lossless optimization (may need low-level `mozjpeg-sys` bindings)
- [x] JPEG: lossy quality setting, preserving orientation and color profile
- [x] WebP: lossless and lossy

## Milestone 3: Office documents

- [x] Read and rewrite the ZIP container safely
- [x] Optimize embedded PNG and JPEG files without renaming them
- [ ] Confirm that output opens in Microsoft Office and LibreOffice

## Milestone 4: PDF

- [x] Recompress streams and remove unused objects
- [x] Reject signed and encrypted files
- [x] Downsample supported embedded images in lossy mode
- [x] Skip unsupported color spaces, masks and encodings

## Milestone 5: Release 1.0.0

- [x] Test each format with real-world and malformed files
- [x] Fuzz the file parsers
- [x] Write API docs and examples
- [x] Check dependency licenses
- [x] Complete `Cargo.toml` metadata
- [x] Run `cargo publish --dry-run`, then publish (`cargo publish --dry-run` passed for 1.0.0; ready to run `cargo publish` when you want to release)

## Later ideas

These were listed as later ideas. Each one is now a milestone, to be done in this order.

## Milestone 6: Command-line tool

- [x] Add a `filecompact` binary that reads a file and writes the compressed result
- [x] Accept `--lossy` and `--quality`, plus the input size, decompressed size, and dimension limits
- [x] Write to a new output path by default, and never overwrite the input unless asked
- [x] Print the original size, the new size, and whether the file changed
- [x] Add CLI tests and usage docs

## Milestone 7: Streaming API for large files

- [ ] Add a streaming entry point that reads and writes without loading the whole file
- [ ] Keep the same rules: same format, never larger than the input, lossless by default
- [ ] Apply the size limits while streaming, including the decompressed-size limit
- [ ] Document which formats can stream and which still need the full file
- [ ] Add tests that compare streaming output with `compress()`

## Milestone 8: Batch processing in parallel

- [ ] Compress many files in parallel, with a configurable worker count
- [ ] Keep one file's failure from stopping the rest, and report each result
- [ ] Preserve each file's format and the never-larger rule
- [ ] Add tests for mixed formats, failures, and unchanged files

## Milestone 9: ODT, ODS and ODP

- [ ] Detect ODT, ODS, and ODP from the ZIP contents
- [ ] Reuse the safe ZIP rewrite from the Office adapter
- [ ] Optimize embedded PNG and JPEG files without renaming them
- [ ] Reject signed or encrypted OpenDocument files
- [ ] Add a Cargo feature, tests, and docs

## Milestone 10: AVIF and GIF

- [ ] Detect AVIF and GIF from their contents
- [ ] AVIF: lossless optimization, and lossy quality as an opt-in
- [ ] GIF: lossless optimization, including animated GIF
- [ ] Keep the output in the input format, and return the original when it is not smaller
- [ ] Add Cargo features, tests, and docs
