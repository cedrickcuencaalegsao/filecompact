# filecompact Roadmap

Version 0.1 covers both images and documents. Work through the milestones in order, since the document code depends on the image code.

## Milestone 1: Foundation

- [ ] Confirm that `filecompact` is free on crates.io
- [ ] Add the Apache-2.0 `LICENSE` file
- [ ] Define `compress()`, `Options`, `Mode`, `Output` and `Error`
- [ ] Detect file types from their contents
- [ ] Enforce input size, decompressed size and image dimension limits
- [ ] Return the original data when the result is not smaller
- [ ] Set up CI: tests, `clippy`, `rustfmt`

## Milestone 2: Images

- [ ] PNG: lossless optimization
- [ ] PNG: lossy color reduction (choose a library with a compatible license)
- [ ] JPEG: lossless optimization (may need low-level `mozjpeg-sys` bindings)
- [ ] JPEG: lossy quality setting, preserving orientation and color profile
- [ ] WebP: lossless and lossy

## Milestone 3: Office documents

- [ ] Read and rewrite the ZIP container safely
- [ ] Optimize embedded PNG and JPEG files without renaming them
- [ ] Confirm that output opens in Microsoft Office and LibreOffice

## Milestone 4: PDF

- [ ] Recompress streams and remove unused objects
- [ ] Reject signed and encrypted files
- [ ] Downsample supported embedded images in lossy mode
- [ ] Skip unsupported color spaces, masks and encodings

## Milestone 5: Release 0.1.0

- [ ] Test each format with real-world and malformed files
- [ ] Fuzz the file parsers
- [ ] Write API docs and examples
- [ ] Check dependency licenses
- [ ] Complete `Cargo.toml` metadata
- [ ] Run `cargo publish --dry-run`, then publish

## Later ideas

- Command-line tool
- Streaming API for large files
- Batch processing in parallel
- ODT, ODS and ODP
- AVIF and GIF
