# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.2] - 2026-12-21

### Changed

- Updated `base64` (`0.22` -> `0.23`) and `quick-xml` (`0.40` -> `0.43`).

### Fixed

- Unclosed `<b>` tag in TTML bold span formatting.
- Clippy warnings and minor doc/error message typos.

## [0.2.1] - 2025-05-22

### Fixed

- Clippy errors. 

## [0.2.0] - 2025-05-22

### Added

- Decryption support.

### Changed

- Several API changes.

### Fixed

- TTML text parsing capabilities. 

## [0.1.4] - 2025-08-16

### Added

- MP4 `TENC` box parsing capabilities. 

## [0.1.3] - 2025-08-06

### Added

- MP4 `SIDX` box parsing capabilities. 

## [0.1.2] - 2025-06-10

### Changed

- The `Error` struct is updated.
- Updated all dependencies to the newest version.
- Updated Rust edition 2021 -> 2024.

## [0.1.1] - 2024-06-22

## [0.1.0] - 2023-06-27

[Unreleased]: https://github.com/clitic/vsd/compare/vsd-mp4-0.2.2...HEAD
[0.2.2]: https://github.com/clitic/vsd/compare/vsd-mp4-0.2.1...vsd-mp4-0.2.2
[0.2.1]: https://github.com/clitic/vsd/compare/vsd-mp4-0.2.0...vsd-mp4-0.2.1
[0.2.0]: https://github.com/clitic/vsd/compare/vsd-mp4-0.1.4...vsd-mp4-0.2.0
[0.1.4]: https://github.com/clitic/vsd/compare/vsd-mp4-0.1.3...vsd-mp4-0.1.4
[0.1.3]: https://github.com/clitic/vsd/compare/vsd-mp4-0.1.2...vsd-mp4-0.1.3
[0.1.2]: https://github.com/clitic/vsd/compare/vsd-mp4-0.1.1...vsd-mp4-0.1.2
[0.1.1]: https://github.com/clitic/vsd/compare/vsd-mp4-0.1.0...vsd-mp4-0.1.1
[0.1.0]: https://github.com/clitic/vsd/compare/f043fdd...vsd-mp4-0.1.0
