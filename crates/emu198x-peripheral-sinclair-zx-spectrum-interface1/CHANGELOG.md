# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/emu198x/peripheral-sinclair-zx-spectrum-interface1/compare/emu198x-peripheral-sinclair-zx-spectrum-interface1-v0.1.3...emu198x-peripheral-sinclair-zx-spectrum-interface1-v0.2.0) - 2026-12-25

### Added

- [**breaking**] save each Microdrive's own fields

## [0.1.3](https://github.com/emu198x/peripheral-sinclair-zx-spectrum-interface1/compare/emu198x-peripheral-sinclair-zx-spectrum-interface1-v0.1.2...emu198x-peripheral-sinclair-zx-spectrum-interface1-v0.1.3) - 2026-12-24

### Added

- offer the crate under MIT or Apache-2.0

## [0.1.2](https://github.com/emu198x/peripheral-sinclair-zx-spectrum-interface1/compare/emu198x-peripheral-sinclair-zx-spectrum-interface1-v0.1.1...emu198x-peripheral-sinclair-zx-spectrum-interface1-v0.1.2) - 2026-12-24

### Fixed

- *(interface1)* write the interface and drives from Sinclair's manual and ROM

## [0.1.1] - 2026-12-02

### Changed

- Released from its own repository, [emu198x/peripheral-sinclair-zx-spectrum-interface1](https://github.com/emu198x/peripheral-sinclair-zx-spectrum-interface1), with its history. No change to the code since 0.1.0.

## 0.1.0

### Added

- Implements the `Peripheral` trait from `emu198x-bus-sinclair-zx-spectrum`,
  where it moved from the family's glue crate; the crate no longer depends on
  `common-sinclair-zx-spectrum`.
- `MicrodriveTape`, the cartridge as the drive sees it, with the sector
  layout constants. `insert`, `eject` and `cartridge` take and return it in
  place of `format-sinclair-zx-spectrum-mdr`'s `MdrImage`, so the crate no
  longer depends on a format crate.
- First release under the `emu198x-peripheral-sinclair-zx-spectrum-interface1` name. Until now the crate was
  `peripheral-sinclair-interface1`, versioned with the Emu198x suite and unpublished.
