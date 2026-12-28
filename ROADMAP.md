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
- [ ] Run `cargo publish --dry-run`, then publish (`cargo publish --dry-run` passed for 1.0.0; ready to run `cargo publish` when you want to release)

## Later ideas

- Command-line tool
- Streaming API for large files
- Batch processing in parallel
- ODT, ODS and ODP
- AVIF and GIF
