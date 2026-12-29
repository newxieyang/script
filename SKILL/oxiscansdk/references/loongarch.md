# 龙芯 LoongArch64 构建细节

## Docker 编排（`OXiTools/src/loongarch.rs`）

常量与默认值：

| 项 | 值 |
|---|---|
| 容器 | `kylin-build` |
| 镜像 | `kylin-dev:v2`（缺失时只提示 `docker pull`，不自动拉取） |
| 容器内源码工作副本 | `/work/dsrc` |
| 宿主只读挂载 | `/work/host`（SDK / Demo / 3rd 三个目录） |
| 架构标签 | `loongarch64` |
| Qt CMake 路径 | `/usr/lib64/cmake/Qt5` |
| 宿主 SDK | `D:/git/oxi/oxiscansdk/oxiscansdk` |
| 宿主 Demo | `D:/git/oxi/oxiscansdk/oxiscansdk_qt` |
| 宿主三方库 | `D:/git/3rd` |
| 回传包目录 | `D:/GSerSDKLib/scanSDK/OXi_FP_SDK_v2.0.1.9`（按实际版本调整） |
| 默认 jobs | 1（QEMU 下并行易触发信号兼容问题） |

`LoongBuilder::run()` 顺序：`precheck()` → `ensure_container()` → `check_mounts()` → `precheck_container_tools()` → `sync_sources()` → `build_in_container()` → `deploy_artifacts()`。`check()` 只跑前四步。每步之间检查取消标记（GUI「停止」按钮）。

- Docker CLI 查找顺序：`DOCKER` 环境变量 → PATH → Docker Desktop 默认安装路径。
- `binfmt` 注册失败只告警；容器启动后立即退出通常是 binfmt 丢失，重新注册并重试。
- 源码同步用宿主只读 bind mount + 容器内 `tar`/`cp -a` 生成本地工作副本（不再 `docker cp`），排除 `.git` 与 `cmake-build-*`。旧容器的挂载不对会自动重建一次。
- 内层 bash 脚本与 Qt `CMakeLists` 模板编译期嵌入 Rust（`loongarch_scripts.rs`），通过 `docker exec -i bash -s` 从 stdin 传入，运行时不依赖磁盘脚本。

## 算法库自动检测（关键行为）

- `sync_sources()` 检测 `3rd/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so`：
  - **存在**：包含 `libAI/src`，构建 `libFAPAlgo.so`，并把 OpenCV / ONNX 的龙芯库同步进容器；内嵌脚本把 `aiVer` 固定为 `1.25.1`。
  - **不存在**：排除算法源码，维持历史“无算法库”行为，避免误编。
- `deploy_artifacts()` 在检测到算法库时可选回传 `libFAPAlgo.so`、`libopencv_world.so*`、`libonnxruntime.so*`。
- ONNX Runtime 1.12.1 没有龙芯支持；1.17.0 起官方支持 LoongArch，而 1.25.1 要求 CMake ≥ 3.28。

## QEMU 容器下的已知规避（历史背景）

- CMake 编译器探测失败：`CMAKE_C_COMPILER_FORCED=1` + 通过 `CMAKE_PROJECT_INCLUDE` 注入 GNU 8.3 特性表。
- `cmake -E cmake_link_script` 在 QEMU 下卡死：用 cmake 包装器拦截，改为 `make -C` 执行 `link.txt`。
- Qt5Gui 传递依赖缺失：链接加 `-Wl,--allow-shlib-undefined`（产物 NEEDED 与旧版一致）。

## 真机编译第三方库

`shell/loongarch/build_loong_native_3rd.sh` 在 LoongArch 真机上运行：

- 源码默认 `/data/usershare/opencv-4.6.0` 与 `/data/usershare/onnxruntime1.25.1`，可用 `SRC_OCV` / `SRC_ORT` 覆盖；`WORK` 默认 `$HOME/loong3rd_build`。
- 自动引导 CMake 3.28.3（`CMAKE_TARBALL` 可指定离线源码包），编译 OpenCV 4.6.0 裁剪 world 版（core/imgproc/imgcodecs/calib3d/features2d/flann/ml/world，关 GUI/video/IPP）与 ONNX Runtime 1.25.1（关 tests/python/training/XNNPACK）。
- 产物 `cp -L` 收集，`readelf` 校验 `e_machine=258 (EM_LOONGARCH)`，打 `tar.gz` + MD5。
- 3A6000 + Kylin V10 SP1 的 gcc 8.3.0 在 bootstrap CMake 时可能 ICE 于 `strlen-lasx.S`：脚本顶部导出 `GLIBC_TUNABLES=glibc.cpu.hwcaps=-LASX,-LSX` 规避；根治需升级 libc6/内核。
- `shell/loongarch/import_loong_3rd.sh` 在 Windows Git Bash 下解包到 `D:/git/3rd`，并用 Python 校验 ELF 架构。

## 环境检查命令

```
OXiTools.exe --loong-check          # 只检查，不构建不回传（GUI「龙芯检查」同源）
bash shell/loongarch/build_loongarch_d.sh --check    # 脚本版环境检查（如存在）
bash shell/loongarch/build_loong_native_3rd.sh       # 真机三方库编译
bash shell/loongarch/import_loong_3rd.sh             # Windows 侧导入产物
```

## 交付核对

- 目标包 `simpleLinux/loongarch64_build/`、`simpleLinux/shared/Linux/loongarch64/`、`simpleLinux/static/Linux/loongarch64/` 均应有新产物。
- 有算法库时，包内还需 `libFAPAlgo.so` 与龙芯版 OpenCV / ONNX 运行时库，否则 demo 启动会缺库。
- 用 `readelf -h <so> | grep Machine` 确认 `Loongarch`（e_machine=258），用 MD5 比对源码树与包内产物。
