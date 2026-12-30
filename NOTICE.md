# 来源和许可

WonRun 的 Win32 启动器、命令库、Lua 和插件兼容层、示例插件、部分构建与测试代码基于 [woncc/ALMRun-rs v0.2.0](https://github.com/woncc/ALMRun-rs/tree/f8ea6d2e51bf00fde18f5ad8cfa71df5c6b8ae40)，Copyright ALMRun-rs contributors。经权利人授权在 WonRun 修改、公开源码并分发二进制。自有代码保留权利，详见 LICENSE。未复制 chenall/ALMRun 的 C++ 源码、皮肤、拼音表和图标。

文件检索使用 [goz 0.9.0](https://github.com/mustafaahci/goz/tree/5704a34c38c522f703a46b98ede83ef8addeb138) 的 goz-core 和 goz-winfs。vendor/goz-core 是按该提交引入并修改的 MIT 源码，WonRun 对内存列存储、名称编码和读取接口做了修改，保留原有 MIT 许可。goz-winfs 仍直接使用上游版本，索引建立及链接处理参考 goz-daemon。Copyright (c) 2026 Mustafa Ahci，见 LICENSE-goz（MIT）。服务、通道、访问检查、快照和界面集成由 WonRun 实现。不携带上游服务、GUI 或自动调整日志的启动逻辑。

- rust-pinyin 0.10.0 和 pinyin-data 0.13.0 使用 MIT 许可，Copyright (c) 2016 mozillazg。
- mlua 与 mlua-sys 使用 MIT，LuaJIT 由 luajit-src 静态构建。SQLite 属于公有领域。
- 精确依赖见 Cargo.lock。发布包 licenses 目录包含各依赖的许可、来源与声明。
- macOS 构建使用 plist、notify 及平台依赖，十进制计算使用 rust_decimal。resources/licenses 收录 plist 和 objc2 的上游许可，打包按目标平台筛选。
