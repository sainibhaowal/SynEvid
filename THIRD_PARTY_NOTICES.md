# Third-Party Software Notices & Acknowledgements

This document provides third-party license notices, copyright acknowledgements, and permissions for open-source software incorporated into, linked with, or distributed alongside **SynEvid (Code Autopsy)**.

SynEvid is licensed under the [Apache License, Version 2.0](LICENSE). We express our gratitude to the authors and maintainers of the following open-source projects for their invaluable contributions to the systems software and compiler ecosystem.

> **Scope note:** This inventory covers all *direct* runtime dependencies of the shipped artifacts: the Rust workspace crates (`crates/*`, `apps/synevid-lsp`, `apps/synevid-ui`), the MCP server (`apps/mcp-server`), the web inspector (`apps/web`, `apps/web-inspector`), the desktop shell (`apps/desktop-electron`), and the VS Code extension (`apps/vscode-extension`). Transitive dependencies are covered by the licenses of the direct dependencies listed below. Development-only tools are listed in §3 for completeness.

---

## 1. Direct Dependency Inventory & Licenses

### Rust Core & Verification Crates (`crates/*`, `apps/synevid-lsp`, `apps/synevid-ui`)

| Component | License | Author / Copyright Holder | Repository / Source |
| :--- | :--- | :--- | :--- |
| **`blake3`** | CC0-1.0 / Apache-2.0 | Jack O'Connor, Samuel Neves, Zooko Wilcox-O'Hearn | [github.com/BLAKE3-team/BLAKE3](https://github.com/BLAKE3-team/BLAKE3) |
| **`clap`** | MIT / Apache-2.0 | Kevin K. and Clap Contributors | [github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| **`flate2`** | MIT / Apache-2.0 | Alex Crichton and Flate2 Contributors | [github.com/rust-lang/flate2-rs](https://github.com/rust-lang/flate2-rs) |
| **`glob`** | MIT / Apache-2.0 | The Rust Project Developers | [github.com/rust-lang/glob](https://github.com/rust-lang/glob) |
| **`ignore`** | MIT / Unlicense | Andrew Gallant (BurntSushi) | [github.com/BurntSushi/ripgrep/tree/master/crates/ignore](https://github.com/BurntSushi/ripgrep) |
| **`petgraph`** | MIT / Apache-2.0 | Ulrik Sverdrup, bluss, and Petgraph Contributors | [github.com/petgraph/petgraph](https://github.com/petgraph/petgraph) |
| **`rusqlite`** | MIT | John Gallagher and Rusqlite Contributors | [github.com/rusqlite/rusqlite](https://github.com/rusqlite/rusqlite) |
| **`serde`** | MIT / Apache-2.0 | Erick Tryzelaar, David Tolnay, and Serde Contributors | [github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| **`serde_json`** | MIT / Apache-2.0 | Erick Tryzelaar, David Tolnay, and Serde Contributors | [github.com/serde-rs/json](https://github.com/serde-rs/json) |
| **`serde_yaml`** | MIT / Apache-2.0 | David Tolnay | [github.com/dtolnay/serde-yaml](https://github.com/dtolnay/serde-yaml) |
| **`sha1`** | MIT / Apache-2.0 | RustCrypto Developers | [github.com/RustCrypto/hashes](https://github.com/RustCrypto/hashes) |
| **`thiserror`** | MIT / Apache-2.0 | David Tolnay | [github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| **`toml`** | MIT / Apache-2.0 | Alex Crichton, Ed Page, and TOML Contributors | [github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| **`anyhow`** | MIT / Apache-2.0 | David Tolnay | [github.com/dtolnay/anyhow](https://github.com/dtolnay/anyhow) |
| **`axum`** | MIT | Tokio Team | [github.com/tokio-rs/axum](https://github.com/tokio-rs/axum) |
| **`bincode`** | MIT | Ty Overby | [github.com/bincode-org/bincode](https://github.com/bincode-org/bincode) |
| **`chrono`** | MIT / Apache-2.0 | Chrono Contributors | [github.com/chronotope/chrono](https://github.com/chronotope/chrono) |
| **`crossterm`** | MIT | Timon Post and Crossterm Contributors | [github.com/crossterm-rs/crossterm](https://github.com/crossterm-rs/crossterm) |
| **`dirs`** | MIT / Apache-2.0 | dirs-rs Contributors | [github.com/dirs-dev/dirs-rs](https://github.com/dirs-dev/dirs-rs) |
| **`figment`** | MIT | Sergio Benitez | [github.com/SergioBenitez/Figment](https://github.com/SergioBenitez/Figment) |
| **`h2`** | MIT | Hyperium Contributors | [github.com/hyperium/h2](https://github.com/hyperium/h2) |
| **`jsonschema`** | MIT | Stranger6667 | [github.com/Stranger6667/jsonschema](https://github.com/Stranger6667/jsonschema) |
| **`notify`** | CC0-1.0 | notify-rs Contributors | [github.com/notify-rs/notify](https://github.com/notify-rs/notify) |
| **`parking_lot`** | MIT / Apache-2.0 | Amanieu d'Antras and Parking Lot Contributors | [github.com/parking_lot/parking_lot](https://github.com/parking_lot/parking_lot) |
| **`portpicker`** | MIT | brycx | [github.com/brycx/portpicker](https://github.com/brycx/portpicker) |
| **`proptest`** | MIT / Apache-2.0 | AltSysrq and Proptest Contributors | [github.com/proptest-rs/proptest](https://github.com/proptest-rs/proptest) |
| **`ratatui`** | MIT | Ratatui Contributors | [github.com/ratatui/ratatui](https://github.com/ratatui/ratatui) |
| **`reqwest`** | MIT / Apache-2.0 | Sean McArthur and Reqwest Contributors | [github.com/seanmonstar/reqwest](https://github.com/seanmonstar/reqwest) |
| **`tempfile`** | MIT / Apache-2.0 | Steven Allen and Tempfile Contributors | [github.com/Stebalien/tempfile](https://github.com/Stebalien/tempfile) |
| **`tiny_http`** | MIT | tiny-http Contributors | [github.com/tiny-http/tiny-http](https://github.com/tiny-http/tiny-http) |
| **`tokio`** | MIT | Tokio Team | [github.com/tokio-rs/tokio](https://github.com/tokio-rs/tokio) |
| **`tower`** | MIT | Tower Contributors | [github.com/tower-rs/tower](https://github.com/tower-rs/tower) |
| **`tracing`** | MIT | Tokio Team | [github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| **`tracing-subscriber`** | MIT | Tokio Team | [github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| **`uuid`** | MIT / Apache-2.0 | uuid-rs Contributors | [github.com/uuid-rs/uuid](https://github.com/uuid-rs/uuid) |
| **`wasmi`** | MIT / Apache-2.0 | Wasmi Labs | [github.com/wasmi-labs/wasmi](https://github.com/wasmi-labs/wasmi) |
| **`wat`** | MIT / Apache-2.0 | Bytecode Alliance | [github.com/bytecodealliance/wasm-tools](https://github.com/bytecodealliance/wasm-tools) |
| **`tree-sitter`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter](https://github.com/tree-sitter/tree-sitter) |
| **`tree-sitter-typescript`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-typescript](https://github.com/tree-sitter/tree-sitter-typescript) |
| **`tree-sitter-python`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-python](https://github.com/tree-sitter/tree-sitter-python) |
| **`tree-sitter-go`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-go](https://github.com/tree-sitter/tree-sitter-go) |
| **`tree-sitter-rust`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-rust](https://github.com/tree-sitter/tree-sitter-rust) |
| **`tree-sitter-java`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-java](https://github.com/tree-sitter/tree-sitter-java) |
| **`tree-sitter-c-sharp`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-c-sharp](https://github.com/tree-sitter/tree-sitter-c-sharp) |
| **`tree-sitter-c`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-c](https://github.com/tree-sitter/tree-sitter-c) |
| **`tree-sitter-cpp`** | MIT | Max Brunsfeld and Tree-sitter Contributors | [github.com/tree-sitter/tree-sitter-cpp](https://github.com/tree-sitter/tree-sitter-cpp) |
| **`SQLite`** (via `rusqlite`) | Public Domain | D. Richard Hipp and SQLite Contributors | [sqlite.org](https://www.sqlite.org/) |

### Model Context Protocol Server (`apps/mcp-server`)

| Component | License | Author / Copyright Holder | Repository / Source |
| :--- | :--- | :--- | :--- |
| **`@modelcontextprotocol/server`** (v2) | Apache-2.0 | Anthropic, PBC and Contributors | [github.com/modelcontextprotocol/typescript-sdk](https://github.com/modelcontextprotocol/typescript-sdk) |
| **`zod`** | MIT | Colin McDonnell and Zod Contributors | [github.com/colinhacks/zod](https://github.com/colinhacks/zod) |

### Web Inspector (`apps/web`)

| Component | License | Author / Copyright Holder | Repository / Source |
| :--- | :--- | :--- | :--- |
| **`next`** | MIT | Vercel, Inc. and Contributors | [github.com/vercel/next.js](https://github.com/vercel/next.js) |
| **`react`** / **`react-dom`** | MIT | Meta Platforms, Inc. and Contributors | [github.com/facebook/react](https://github.com/facebook/react) |
| **`three`** | MIT | three.js Contributors | [github.com/mrdoob/three.js](https://github.com/mrdoob/three.js) |
| **`@types/three`** | MIT | three.js Contributors | [github.com/three-types/three-ts-types](https://github.com/three-types/three-ts-types) |
| **`framer-motion`** | MIT | Framer B.V. and Contributors | [github.com/motiondivision/motion](https://github.com/motiondivision/motion) |
| **`lucide-react`** | ISC | Lucide Contributors | [github.com/lucide-icons/lucide](https://github.com/lucide-icons/lucide) |
| **`clsx`** | MIT | Luke Edwards | [github.com/lukeed/clsx](https://github.com/lukeed/clsx) |
| **`tailwind-merge`** | MIT | Dany Castillo | [github.com/dcastil/tailwind-merge](https://github.com/dcastil/tailwind-merge) |

### Desktop Shell (`apps/desktop-electron`)

| Component | License | Author / Copyright Holder | Repository / Source |
| :--- | :--- | :--- | :--- |
| **`electron`** | MIT | OpenJS Foundation and Electron Contributors | [github.com/electron/electron](https://github.com/electron/electron) |
| **`electron-builder`** | MIT | electron-userland and Contributors | [github.com/electron-userland/electron-builder](https://github.com/electron-userland/electron-builder) |

### VS Code Extension (`apps/vscode-extension`)

The extension has no bundled runtime npm dependencies; it executes inside the host editor. For completeness:

| Component | License | Author / Copyright Holder | Repository / Source |
| :--- | :--- | :--- | :--- |
| **`@types/vscode`** | MIT | Microsoft Corporation | [github.com/DefinitelyTyped/DefinitelyTyped](https://github.com/DefinitelyTyped/DefinitelyTyped) |
| **`vscode-test`** | MIT | Microsoft Corporation | [github.com/microsoft/vscode-test](https://github.com/microsoft/vscode-test) |

> **Note:** The extension runs inside **Microsoft Visual Studio Code**, which is proprietary software licensed by Microsoft Corporation. Visual Studio Code is not redistributed by SynEvid.

### Web Inspector Static Shell (`apps/web-inspector`)

`apps/web-inspector` is a dependency-free static shell (plain HTML/JS) and bundles no third-party runtime libraries.

---

## 2. Full License Texts

### The MIT License (MIT)

```
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

### ISC License

```
Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

---

### The Unlicense

```
This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or distribute
this software, either in source code form or as a compiled binary, for any
purpose, commercial or non-commercial, and by any means.

In jurisdictions that recognize copyright laws, the author or authors of
this software dedicate any and all copyright interest in the software to
the public domain. We make this dedication for the benefit of the public
at large and to the detriment of our heirs and successors. We intend this
dedication to be an overt act of relinquishment in perpetuity of all
present and future rights to this software under copyright law.
```

---

### Apache License, Version 2.0

```
Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

---

### Creative Commons Zero v1.0 Universal (CC0-1.0)

```
The person who associated a work with this deed has dedicated the work to the
public domain by waiving all of his or her rights to the work worldwide under
copyright law, including all related and neighboring rights, to the extent
allowed by law.

You can copy, modify, distribute and perform the work, even for commercial
purposes, all without asking permission.
```

---

### SQLite Public Domain Dedication

```
SQLite is in the Public Domain. All of the code and documentation in SQLite has
been dedicated to the public domain by the authors. All code authors, and
representatives of the companies they work for, have signed affidavits dedicating
their contributions to the public domain and originals of those signed affidavits
are stored in a firesafe at the main offices of Hwaci. Anyone is free to copy,
modify, publish, use, compile, sell, or distribute the original SQLite code,
either in source code form or as a compiled binary, for any purpose, commercial
or non-commercial, and by any means.
```

---

## 3. Development-Only Dependencies (not shipped in release artifacts)

The following dependencies are used exclusively for building, testing, and linting and are **not** linked into or distributed with release binaries:

| Component | License | Used By |
| :--- | :--- | :--- |
| **`pretty_assertions`** | MIT | Rust test suites |
| **`schemars`** | MIT | Schema generation (build-time) |
| **`serial_test`** | MIT | Rust test suites |
| **`proptest`** | MIT / Apache-2.0 | Rust property tests (also available as a normal dependency) |
| **`typescript`** | Apache-2.0 | All TypeScript app builds |
| **`eslint`** / **`typescript-eslint`** | MIT | Linting |
| **`@playwright/test`**, **`@axe-core/playwright`** | Apache-2.0 / MPL-2.0 | Web E2E and accessibility testing |
| **`tailwindcss`**, **`@tailwindcss/*`** | MIT | CSS build tooling |
| **`esbuild`** | MIT | MCP server bundling |
| **`electron-builder`** | MIT | Desktop installer packaging |
| **`vscode-test`**, **`@types/*`** | MIT | Extension test/type support |

*Generated for SynEvid v0.7.0 — inventory verified against `Cargo.toml`, `Cargo.lock`, and all `apps/*/package.json` + `package-lock.json` files.*
