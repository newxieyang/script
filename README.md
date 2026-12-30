# OXi Scan SDK 构建与打包脚本

统一维护 OXiScan SDK 各机型（**GSER / Thales / A910 / MIAXIS / huantian**）的编译、库复制、版本打包、API 文档生成，以及龙芯 LoongArch64 库构建。

- 桌面前端：**OXiTools**（Rust + egui）
- 真源：本仓库 `D:/git/oxi/script`；各机型的 SDK 源码与三方库在同级目录 `D:/git/oxi/` 与 `D:/git/3rd/`

## 目录结构

| 目录 | 用途 |
| --- | --- |
| `OXiTools/` | Rust 桌面工具源码（`cargo build --release` 产出 `OXiTools.exe`） |
| `ps/` | Windows 主构建/打包链：`buildOXiAll.ps1`、`OXi.ps1`、`BuildWin.ps1`、`BuildAndroid.ps1`、`copyUtils.ps1`、`syncOxiToF.ps1` 等 |
| `py/` | API 文档生成 `genSDKAPI.py` 及辅助脚本 |
| `shell/` | WSL/Linux 侧构建脚本：`buildOXiAll.sh`、`opencv-wsl.sh`、`uos_opencv_noversion.sh` 等 |
| `shell/loongarch/` | 龙芯 Docker 构建 `build_loongarch_d.sh`、CMake 引导 `build_cmake.sh`、真机三方库 `build_loong_native_3rd.sh`、产物导入 `import_loong_3rd.sh` |
| `bat/` | WiFi、批次调用等 Windows 辅助脚本 |
| `config/` | `sdk_config.json`（项目与开关）、`paths.json`（工具链/Python 路径）、`api_config.json`、`opencv_config.json` |
| `cmake-presets/` | `sdk-presets.json`，CMake 配置唯一真源 |
| `SKILL/` | 技能文档，`SKILL/oxiscansdk/` 固化了完整构建工作流 |
| `docs/` | 环境配置与开发文档 |

## 环境要求

- Windows + PowerShell 5.1、Python（路径见 `config/paths.json` 的 `windows.python`）
- WSL（Linux 构建）：`gcc-8.3.0` / `aarch64-gcc8.3.0`，路径见 `config/paths.json`
- 龙芯构建：Docker（镜像 `kylin-dev:v2` / 容器 `kylin-build`），或 LoongArch 真机（Kylin / UOS）
- 编译 OXiTools：Rust 工具链

## 快速开始

```bash
# 1. 编译并自检桌面工具
cd OXiTools
cargo test
cargo build --release
./target/release/OXiTools.exe --selftest      # 仓库定位/配置/脚本释放/Python/项目检查
./target/release/OXiTools.exe --loong-check   # 仅检查龙芯构建环境，不构建不回传
./target/release/OXiTools.exe --sysinfo       # 打印本机信息（与界面「复制信息」同内容）
```

启动 `OXiTools/target/release/OXiTools.exe`，顶部有两个标签页：
- **构建工具**：选择项目 → 核对路径信息 → 设置 9 个构建开关 → 「保存配置」或「执行」。
- **本机信息**：Rust 实现 `ps/Get-SysConfig.ps1` 的 8 个章节（系统概况、CPU、内存与插槽、主板与 BIOS、磁盘与分区、显卡与显示、网络、开发环境版本），后台采集；所有章节合并为一张卡片、以浅灰色分隔条区分、内容居中展示；「复制信息」把完整 Markdown 复制到剪贴板，「刷新」重新采集。

命令行等价入口：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File ps/buildOXiAll.ps1 -SdkKey GSER
python py/genSDKAPI.py GSER
```

`buildOXiAll.ps1` 支持 `-ConfigFile <path>` 传入临时配置（GUI「执行」即通过 `%TEMP%/OXiTools/sdk_config.gui.json` 覆盖勾选，不污染仓库配置）。

## 配置说明

- `config/sdk_config.json`：顶层每个键是一个项目，含 `sdk_dir`、`target_root`、`prefix`、`lib`、9 个布尔开关与 `doc`。**勾选 `should_package=false` 时只构建不打包。**
- `config/paths.json`：WSL 与交叉编译器、Python 路径；OXiTools 运行时优先读取仓库版，改完无需重编。
- 版本号从 SDK 源码 `version.cmake` 的 `FAP_VERSION_*` 解析，包名形如 `<prefix><version>[App]`。

## 构建链

`ps/buildOXiAll.ps1` 顺序执行：

1. `[1/5]` Linux（WSL）
2. `[2/5]` Windows
3. `[3/5]` Android
4. `[4/5]` 同步 demo 产物与源码
5. `[5/5]` 打包（`ps/OXi.ps1`）

任一平台构建失败应中止后续同步与打包，避免产出缺库的安装包。算法库、OpenCV/ONNX、libusb/libuvc 等运行时依赖需整组同步。

## 龙芯 LoongArch64

- GUI「龙芯检查」→「龙芯构建」由 Rust 原生编排：预检 → 容器自愈 → 只读挂载校验 → 源码同步 → 容器内编译 → 产物回传。
- 检测到 `3rd/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so` 后才同步算法源码编 `libFAPAlgo.so`，`aiVer` 固定 `1.25.1`；未检测到则保持无算法库行为。
- 龙芯产物由 `ps/OXi.ps1` 的 `Copy-LoongArchArtifacts` 显式进包（龙芯不在通用 Linux 架构枚举中）。
- 真机编译 OpenCV 4.6.0 + ONNX Runtime 1.25.1（源码默认 `/data/usershare/`）：
  ```bash
  ONLY_OPENCV=1 bash shell/loongarch/build_loong_native_3rd.sh  # 只重编 OpenCV，复用 ONNX 产物
  ```
  产出单个无版本号 `libopencv_world.so`（SONAME 同名）；用 `shell/loongarch/import_loong_3rd.sh` 导入 `D:/git/3rd` 并校验 ELF `e_machine=258`。
- UOS x64 容器内重编含 `ml` 模块的单个 `libopencv_world.so`：`bash shell/uos_opencv_noversion.sh`（在 `uos-dev` 容器运行）。

## 日志与临时文件

- 界面日志同步落盘到 **exe 所在目录**的 `OXiTools.log`，超过 5MB 自动轮转为 `OXiTools_月-日-时-分.log`。
- `ps/`、`py/`、`shell/`、`config/` 在编译期嵌入 exe，运行期释放到 `%TEMP%/OXiTools/embedded/`；**修改磁盘脚本后必须重新 `cargo build --release`** 才会生效。

## 其他常用脚本

- `ps/syncOxiToF.ps1`：`D:\git\oxi` → `F:\git\oxi` 纯代码增量同步（排除 `.git`、IDE 缓存与构建产物，支持 `-DryRun` / `-PurgeExcluded` / `-Mirror`）。
- 完整构建与龙芯排障细节见 [`SKILL/oxiscansdk/SKILL.md`](SKILL/oxiscansdk/SKILL.md) 及其 `references/`。
