# 第三方许可与归属

仓库根目录的 [MIT 许可证](LICENSE) 适用于 LanPeer 自有代码和原创素材。第三方作品保留各自的版权和许可。构建时解析的依赖版本见 [npm 锁文件](app/package-lock.json)、[核心锁文件](Cargo.lock) 和 [应用锁文件](app/src-tauri/Cargo.lock)。

## 安装器中文文本

[Windows 安装器中文文案](app/src-tauri/windows/SimpChinese.nsh) 基于 [Tauri 2.13.1 的 NSIS 语言文件](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.13.1/crates/tauri-bundler/src/bundle/windows/nsis/languages/SimpChinese.nsh) 定制。沿用 Tauri 的 MIT 授权和下列版权声明。

~~~text
MIT License

Copyright (c) 2017 - Present Tauri Apps Contributors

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
~~~

## 图标

界面通过 [lucide-react 0.468.0](https://www.npmjs.com/package/lucide-react/v/0.468.0) 使用 Lucide 图标，其中部分源自 [Feather](https://github.com/feathericons/feather/blob/main/LICENSE)。

~~~text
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
~~~

## 构建与再分发

* React、React DOM、Radix UI、TanStack Virtual、Motion、Zustand 使用 MIT。Tauri 及其相关插件按其各自的 MIT 或 Apache-2.0 条款提供。[ring 0.17.14](https://crates.io/crates/ring/0.17.14) 同时包含 Apache-2.0 和 ISC 授权的内容，应一并保留相应声明。
* 下列 Rust 组件适用 [MPL-2.0](https://www.mozilla.org/MPL/2.0/)。链接指向锁定版本的上游源码包。若修改受 MPL 保护的文件并分发可执行文件，应提供相应修改后的受保护源码及获取方式。
  * [cssparser 0.38.0](https://static.crates.io/crates/cssparser/cssparser-0.38.0.crate)
  * [cssparser-macros 0.7.1](https://static.crates.io/crates/cssparser-macros/cssparser-macros-0.7.1.crate)
  * [dtoa-short 0.3.5](https://static.crates.io/crates/dtoa-short/dtoa-short-0.3.5.crate)
  * [option-ext 0.2.0](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate)
  * [selectors 0.41.0](https://static.crates.io/crates/selectors/selectors-0.41.0.crate)
* 构建工具链中 Lightning CSS 适用 MPL-2.0，caniuse-lite 适用 CC-BY-4.0。Windows 的 WebView2 Loader 和 Android SDK 等平台组件按各自供应方的许可使用。
* 本文仅说明源码归属与部分依赖。分发安装包时须按实际打包内容检查并附上适用的许可、版权、NOTICE 和源码获取说明。
