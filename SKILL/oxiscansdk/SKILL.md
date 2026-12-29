---
name: oxiscansdk
description: OXiScan SDK（GSER 及各 OEM 分支）的构建、打包、API 文档生成与龙芯 LoongArch64 库构建工作流。当用户要求用 OXiTools 编译 SDK、打 SDK 包、更新某个平台的库、生成 SDK 文档，或处理 WSL/Docker 下的龙芯库时使用本技能。真源是 D:/git/oxi/script 仓库，OXiTools 是该仓库的 egui 桌面前端。
agent_created: true
---

# OXiScan SDK 构建工作流

## 适用范围

覆盖 `D:/git/oxi/script/OXiTools` 桌面工具的四个入口（执行、生成文档、龙芯构建/龙芯检查、辅助按钮）及其背后脚本链路。目标是为 GSER / Thales / A910 / MIAXIS / huantian 等项目产出可交付的 SDK 包。

## 关键路径与真源

- 仓库根：`D:/git/oxi/script`。OXiTools 通过 `SCRIPT_REPO_ROOT → cwd → exe 目录`逐级上溯寻找同时含 `config/paths.json` 与 `config/sdk_config.json` 的目录；找不到时先显式设置 `SCRIPT_REPO_ROOT`。
- 项目与开关：`config/sdk_config.json`，顶层每个键是一个项目（GSER / A910 / Thales / MIAXIS / huantian），字段含 `sdk_dir`、`target_root`、`prefix`、`lib`、`headers`/`header_keyword`、9 个布尔开关与 `doc`。
- 路径与工具链：`config/paths.json`（WSL gcc、交叉编译器、Python 等）；`cmake-presets/sdk-presets.json` 是 CMake 配置唯一真源。
- 用户改动只通过界面「保存配置」写回 `config/sdk_config.json`；「执行」写的是 `%TEMP%/OXiTools/sdk_config.gui.json` 临时副本，不会污染仓库配置。
- OXiTools 在执行时把 `ps/`、`py/`、`shell/` 脚本编入 exe 并释放到 `%TEMP%/OXiTools/embedded/`；即使磁盘脚本被删也能构建，但**改了磁盘脚本必须重编 OXiTools**。
- 界面日志同时落盘到 exe 目录的 `OXiTools.log`（超 5MB 自动轮转）。

## 标准流程

### 1. 环境自检（任何构建前）

1. 在 `OXiTools/` 下执行 `cargo test` 与 `cargo build --release`。
2. 执行 `OXiTools.exe --selftest`，确认仓库定位、配置、脚本释放、Python、5 个项目与临时覆盖全部通过。
3. 需要龙芯时再执行 `OXiTools.exe --loong-check`（等价于界面「龙芯检查」）：只检查 Docker CLI/daemon、镜像 `kylin-dev:v2`、容器 `kylin-build`、只读挂载、容器内工具链与源码/预编译库，不构建不回传。
4. 确认 WSL 可用、`config/paths.json` 指向的 gcc-8.3.0 / aarch64-gcc8.3.0 存在；确认源码目录下能逐级向上找到 `3rd/`（否则显式传 `--third-party`）。

### 2. 选择项目与勾选开关

1. 在界面下拉框选项目；核对路径信息卡片中的 SDK 版本与路径。
2. 按目标设置 9 个开关（见 `references/build-flow.md`）：拷贝 Win/Android/Linux 库、保留最新文档、静态库、Android/Windows/Linux 构建、`should_package`。
3. 勾选项只对当前选中的项目生效；切项目后重新检查。点「保存配置」持久化，或让「执行」自动写临时配置。

### 3. 执行构建（「执行」按钮）

1. 「执行」等价于 `powershell ps/buildOXiAll.ps1 -SdkKey <项目键> -ConfigFile <临时配置>`，工作目录为仓库根。
2. 脚本按 `[1/5] Linux(WSL) → [2/5] Windows → [3/5] Android → [4/5] 同步 demo 产物 → [5/5] 打包(OXi.ps1)` 顺序执行；未勾选的平台跳过，但 `[4.5/5]` 的源码/产物同步仍会跑。
3. Linux / Windows / Android 任一构建失败都应中止后续同步与打包：不要接受“构建成功但缺库”的包。
4. 算法库、OpenCV/ONNX、libusb/libuvc 等运行时依赖必须整组同步进 demo 与包；只拷主库会导致客户机加载失败。
5. 详细步骤与落盘目录见 `references/build-flow.md`。

### 4. 生成 API 文档（「生成文档」按钮）

1. 执行 `python py/genSDKAPI.py <项目键>`，工作目录为释放后的 `py/`，设置 `PYTHONUTF8=1`、`PYTHONIOENCODING=utf-8`。
2. 项目配置 `doc` 指向文档目录，`keep_latest_doc=true` 时打包前清理旧文档；生成后再打包才能在包内带上新文档。

### 5. 龙芯 LoongArch64 库（「龙芯检查」→「龙芯构建」）

1. 先跑「龙芯检查」；失败时按错误修 Docker/挂载/工具链，不要直接构建。
2. 「龙芯构建」是 Rust 原生编排：预检 → 创建/自愈容器 → 只读挂载校验 → 工具链检查 → 源码同步 → 容器内编译 → 产物回传。
3. 默认容器 `kylin-build`、镜像 `kylin-dev:v2`、宿主源码 `D:/git/oxi/oxiscansdk/oxiscansdk`、Demo `.../oxiscansdk_qt`、三方库 `D:/git/3rd`。
4. 检测到 `3rd/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so` 后才同步算法源码编 `libFAPAlgo.so`，并把 `aiVer` 固定为 1.25.1；未检测到时保持“无算法库”行为，不误编。
5. 回传路径必须覆盖 `loongarch64_build/`、`shared/Linux/loongarch64/`、`static/Linux/loongarch64/` 和发布包目录；打包时 `ps/OXi.ps1` 还会显式把源码树里的龙芯产物拷进包（龙芯走独立构建，不在通用 Linux 架构探测范围内）。
6. 龙芯第三方库（OpenCV 4.6.0 + ONNX Runtime 1.25.1）需要从源码在真机编译：在 LoongArch 真机上运行 `shell/loongarch/build_loong_native_3rd.sh`（源码默认 `/data/usershare/`），产物用 `shell/loongarch/import_loong_3rd.sh` 导入 `D:/git/3rd` 并校验 ELF `e_machine=258`。CMake 3.28 引导阶段若遇 `strlen-lasx.S` ICE，脚本已设置 `GLIBC_TUNABLES=glibc.cpu.hwcaps=-LASX,-LSX` 规避；根治需升级 glibc/内核。
7. 详见 `references/loongarch.md`。

### 6. 打包与交付验证

1. 版本号从源码 `version.cmake` 的 `FAP_VERSION_*` 解析；包名形如 `<prefix><version>[App]`。
2. 打包由 `ps/OXi.ps1` 完成：头文件、Win/Android/Linux 库与 demo、文档、龙芯产物按开关组装到 `target_root`。
3. 交付前核对：Qt 源码目录（GSER 为 `simpleQT`，其它机型为 `simpleLinux`）下 x64/aarch64/loongarch64 的 `shared`/`static` 库与算法/三方依赖齐全，包内文档是最新的，GSerDemo/GSerQT 已更新；GSER 包内不应出现 `simpleWin`。
4. 修改过脚本后重编 OXiTools 并再次 `--selftest`；每次龙芯构建前后用 MD5 或 `readelf` 校验产物。

## 常见坑

- 勾选 `should_package=false` 时「执行」只构建不打包；要出包必须勾选。
- 龙芯库不进通用 Linux 架构目录枚举，打包有专门的 `Copy-LoongArchArtifacts` 步骤；漏掉会出“无龙芯版”的包。
- WSL 是原生命令，PowerShell 不会因非零退出码自动抛错；脚本里必须检查 `$LASTEXITCODE`，否则 Linux 编失败也会继续打包。
- `3rd` 目录从源码目录逐级向上查找；项目位置变更后原“上两级”假设会失效。
- ONNX Runtime 1.12.1 没有龙芯支持；`aiVer` 必须为 1.25.1，且需 CMake ≥ 3.28。

## 参考文件

- `references/build-flow.md`：9 个开关、5 步构建/打包链、各平台产物落点与依赖同步规则。
- `references/loongarch.md`：Docker 容器编排细节、自动检测逻辑、真机编译脚本与环境陷阱。
