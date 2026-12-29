# OXiTools 构建/打包链细节

## 配置：`config/sdk_config.json`

每个项目顶层键（GSER / A910 / Thales / MIAXIS / huantian）包含：

| 字段 | 用途 |
|---|---|
| `name` / `lib` | SDK 名称与主库名（如 `FAP`、`AraDevice`、`FAP60`） |
| `sdk_dir` | 源码目录（Windows 路径） |
| `target_root` | 发布包根目录 |
| `prefix` | 包名前缀，与版本号拼成输出目录 |
| `headers` 或 `header_keyword` | 头文件白名单/关键字（GSER 用 `headers`，OEM 分支用关键字搜索） |
| `doc` | 文档目录（GSER 为 `D:/GSerSDKLib/scanSDK/doc`） |
| 9 个布尔开关 | 见下表 |

OXiTools 界面上的 9 个开关与 `FLAG_KEYS` 顺序一致（`OXiTools/src/config.rs`）：

| 配置键 | 界面提示 | 实际作用 |
|---|---|---|
| `copy_win_lib` | Win + Demo 进包 | 拷 Win 库、simpleWin 源码、win_X86Demo / win_X64Demo（`win_demo_from_qt=true` 时不拷 simpleWin） |
| `copy_android_lib` | so + apk 进包 | 拷 Android 库、simpleAndroid 源码、apk |
| `copy_linux_lib` | Qt 源码 + 预编译库 | 拷 Qt 源码与各架构预编译库（`win_demo_from_qt=true` 进 simpleQT/，否则 simpleLinux/） |
| `keep_latest_doc` | 打包时清理旧文档 | `OXi.ps1` 打包前删除旧文档文件 |
| `build_static` | 同时输出 .a / .lib | 静态库一并构建 |
| `build_android` | arm64-v8a / armeabi-v7a | 执行 Android 构建 |
| `build_windows` | x86 / x64 | 执行 Windows 构建 |
| `build_linux` | x64 / aarch64 · WSL | 执行 Linux 构建 |
| `should_package` | 调用 OXi.ps1 出包 | 执行最后一步打包 |

界面「保存配置」写回 `config/sdk_config.json`（4 空格缩进、CRLF、无 BOM）；「执行」只把当前勾选覆盖写进 `%TEMP%/OXiTools/sdk_config.gui.json` 并传给脚本。

## 「执行」= `ps/buildOXiAll.ps1`

 GUI 构造的命令行：

```
powershell -NoProfile -ExecutionPolicy Bypass -File <embedded>/ps/buildOXiAll.ps1 \
  -SdkKey <项目键> -ConfigFile %TEMP%/OXiTools/sdk_config.gui.json
```

主流程（脚本里的 `[N/5]` 日志）：

1. **解析配置与版本**：从 SDK 源码 `version.cmake` 读 `FAP_VERSION_MAJOR/MINOR/PATCH/BUILD`，生成 `outRoot = <BuildRoot>/<prefix><version>`，路径全部转 WSL 路径。
2. **Linux（WSL）**：`wsl bash shell/buildOXiAll.sh --src-dir ... --build-root ... --third-party ... --lib-name ... --build-static ... --linux-only`。`$LASTEXITCODE != 0` 必须抛错中止。
3. **Windows**：调用 `ps/BuildWin.ps1`（VS 构建 x86/x64；`build_static=true` 时同时出 `.lib`）。
4. **Android**：调用 `ps/BuildAndroid.ps1`（arm64-v8a / armeabi-v7a，静态 `.a` 可选）。
5. **同步与打包**：
   - `[4/5]` 把各平台产物同步进 demo 目录：Android `jniLibs` 要主库 + 算法库 + opencv/onnxruntime + libusb/libuvc 整组；Windows 对应 `Release` 目录与 Qt demo；Linux 对应 `shared`/`static` 与 Qt 目录。
   - `[4.5/5]` 同步 demo 源码与产物。
   - `[5/5]` 若 `should_package=true`，调用 `ps/OXi.ps1 -SdkKey ... -ConfigFile ...` 出包；否则跳过。

### `shell/buildOXiAll.sh` 关键约定

- `--src-dir` / `--build-root` 必填；`--third-party` 缺省时从源码目录逐级向上找名为 `3rd` 的目录，找不到必须显式指定。
- 工具链来自 `shell/env_paths.sh`（真源 `config/paths.json`）：本地 gcc-8.3.0、aarch64-gcc8.3.0 与对应 toolchain 文件。
- CMake 配置优先用源码里的 `CMakePresets.json` include 的 `cmake-presets/sdk-presets.json`；用 `cmake --list-presets` 探测可用性，不可用时回退手工参数。
- `BUILD_TYPES=(static shared)`（默认）或仅 `shared`；产物按架构与静态/动态落盘。
- 构建前后做 `readelf`/`ar` 架构检查，防止 x64/aarch64 串库；NFIQ2 场景会先为对应架构构建 `libopencv_ml.a`。

## 「生成文档」= `py/genSDKAPI.py <key>`

- OXiTools 用 `config/paths.json` 的 `windows.python` 执行，cwd 为释放后的 `py/`（依赖 `utils.fileUtils`），环境变量 `PYTHONUTF8=1`、`PYTHONIOENCODING=utf-8`。
- 输出目录来自项目 `doc` 字段；`keep_latest_doc=true` 时打包会清理旧文档，因此通常先生成文档再打包。

## 打包：`ps/OXi.ps1`

- 输出目录：`<target_root>/<prefix><version>`（另有 `App` 变体）。
- 头文件：`headers` 显式列表或 `header_keyword` 搜索。
- Win：`Copy-WinSourceCode` 会先重建目标 `simpleWin` 目录，顺序必须在 `Copy-WinLib` 之前；静态库从 `win_<arch>_ON` 的 static 构建目录刷新。仅 `win_demo_from_qt=false` 机型走这套；Qt 布局机型（GSER）整块跳过 simpleWin，demo 由 `Copy-QtWinExe` 从 `oxiscansdk_qt` 的 `cmake-build-release-vs2019_<arch>` 取（含 windeployqt 插件子目录）。
- Android：`Copy-AndroidSourceCode` / `Copy-AndroidLib` / `Copy-AndroidApk`，ABI 为 arm64-v8a / armeabi-v7a。
- Linux：`Copy-QtSimpleLinux`（Qt 源码 + 预编译库）、`Copy-LinuxBuildLibs`（从构建目录整组刷新主库、算法库、OpenCV/ONNX、libusb/libuvc 及其运行时依赖）。目标目录名由 `win_demo_from_qt` 决定：true→`simpleQT`，false→`simpleLinux`。
- 龙芯：`Copy-LoongArchArtifacts` 把源码树的 `loongarch64_build/`、`shared/Linux/loongarch64/`、`static/Linux/loongarch64/` 刷新进包；源码树没有时只警告不中断，包内就没有龙芯版。龙芯构建脚本（`shell/loongarch/build_loongarch_d.sh`、`OXiTools/src/loongarch.rs`）的回传路径同步写 `simpleQT/`。
- 文档：`Copy-Doc` 受 `keep_latest_doc` 控制。

## 验证与日志

- `OXiTools.exe --selftest`：仓库定位、配置解析、脚本释放、Python、5 个项目、临时配置覆盖。
- 每次执行在界面输出面板与 exe 旁 `OXiTools.log` 同步留痕；排查构建失败先看该日志的 `[ERROR]` 行。
- 打包完成后核对 Qt 源码目录（GSER 为 `simpleQT`，其它机型为 `simpleLinux`）下 x64/aarch64/loongarch64 的 `shared`/`static` 目录、算法库、三方 `.so` 与 demo 自带库是否一致（可用 MD5 或 `readelf -h`）；Qt 布局机型包内不应出现 `simpleWin` 目录。
