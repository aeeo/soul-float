# 第三方声明

SoulFloat 以 AGPL-3.0-only 发布（见 [LICENSE](LICENSE)）。下面列出随源码或构建产物再分发的主要第三方内容；它们各自的许可归原作者所有。

## Lucide 图标

`web/icons.js` 中的图标路径来自 [Lucide](https://lucide.dev) v0.468.0，文件头保留了原始声明。许可全文：

    ISC License

    Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT). All other copyright (c) for Lucide are held by Lucide Contributors 2022.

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

## npm 依赖

`mcp/server.mjs` 与自动化测试使用下列 npm 包，版本由 `package-lock.json` 锁定；传递依赖各自的许可随包附带：

| 包 | 版本 | 许可 |
| --- | --- | --- |
| `@modelcontextprotocol/client` | 2.4.0 | Apache-2.0 |
| `@modelcontextprotocol/server` | 2.4.0 | Apache-2.0 |
| `playwright-core` | 1.56.1 | Apache-2.0 |

## Rust crates

编译进应用二进制的 Rust 依赖版本见 `src-tauri/Cargo.lock`，许可证写在各 crate 的 `Cargo.toml` 中。直接依赖：

| crate | 许可 |
| --- | --- |
| `tauri`、`tauri-build` | Apache-2.0 OR MIT |
| `serde`、`serde_json`、`base64` | MIT OR Apache-2.0 |
| `rusqlite` | MIT |
| `png`、`windows` | MIT OR Apache-2.0 |

传递依赖里 `cssparser`、`cssparser-macros`、`dtoa-short`、`option-ext`、`selectors` 使用 MPL-2.0；其余主要是 MIT、Apache-2.0、Unicode-3.0、BSD、ISC、Zlib 等。完整清单与每个 crate 的许可表达式可用 `cargo metadata --manifest-path src-tauri/Cargo.toml --format-version 1` 查看。
