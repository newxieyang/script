#!/usr/bin/env bash
# =============================================================================
# build_loong_native_3rd.sh —— 在龙芯真机上编译 SDK 算法库所需的第三方库
#
# 背景：QEMU 模拟容器里编不了 ONNX Runtime 1.25.1（要求 CMake >= 3.28，而
# 麒麟容器只有 3.16.5 且无法升级），所以换到原生 LoongArch 真机编译。
#
# 产物（打包成 tar.gz，拷回 Windows 后用 import_loong_3rd.sh 导入 D:\git\3rd）：
#   libOpenCV460/lib/Linux/loongarch64/libopencv_world.so
#   onnxruntime-1.25.1/lib/Linux/loongarch64/libonnxruntime.so（含 providers_shared）
#   onnxruntime-1.25.1/include/            —— ONNX 1.25.1 头文件（SDK 算法代码配套）
#
# 用法（在龙芯真机上）：
#   1) 把源码目录拷到真机（默认路径可用环境变量覆盖）：
#        opencv-4.6.0        默认 /data/usershare/opencv-4.6.0
#        onnxruntime1.25.1   默认 /data/usershare/onnxruntime1.25.1
#   2) bash build_loong_native_3rd.sh
#
# 可覆盖的环境变量：
#   SRC_OCV  OpenCV 源码目录       SRC_ORT  ONNX Runtime 源码目录
#   WORK     构建工作目录          JOBS     并行度（默认 nproc）
#   CMAKE_TARBALL  预下载好的 cmake 源码包路径（无外网时用）
#
# 环境要求：Kylin V10 / UOS loongarch64（glibc 2.28 一致，产物可直接回传集成）；
#           需要 gcc / g++ / make / git / curl / python3 / binutils(readelf)
# =============================================================================
set -euo pipefail

# 规避 3A6000 + Kylin glibc 2.28 的 LASX 向量化 strlen 越界 bug：
# 该 bug 会让 gcc 进程随机段错误（ICE: strlen-lasx.S 崩溃），导致编译 flaky。
# 若 glibc 太老不认识该 tunable 会打印一行 warning，可忽略。
export GLIBC_TUNABLES="${GLIBC_TUNABLES:-glibc.cpu.hwcaps=-LASX,-LSX}"

OPENCV_VER="4.6.0"
ORT_VER="1.25.1"
CMAKE_VER="3.28.3"
CMAKE_REQUIRED="3.28"     # onnxruntime 1.25.1 的最低要求

SRC_OCV="${SRC_OCV:-/data/usershare/opencv-4.6.0}"
SRC_ORT="${SRC_ORT:-/data/usershare/onnxruntime1.25.1}"
WORK="${WORK:-$HOME/loong3rd_build}"
JOBS="${JOBS:-$(nproc)}"
OUT_DIR="$WORK/out"
LOG="$WORK/build_3rd.log"

CMAKE_BIN=""

log()  { echo "[INFO ] $*"; }
warn() { echo "[WARN ] $*"; }
die()  { echo "[ERROR] $*" >&2; exit 1; }

version_ge() { [ "$(printf '%s\n' "$1" "$2" | sort -V | head -1)" = "$2" ]; }

# ----------------------------- 0/3 环境预检 ---------------------------------
check_env() {
    [ "$(uname -m)" = "loongarch64" ] || die "本脚本必须在 loongarch64 真机上运行（当前：$(uname -m)）"
    local c
    for c in gcc g++ make tar curl git readelf; do
        command -v "$c" >/dev/null 2>&1 || die "缺少工具：$c"
    done
    mkdir -p "$WORK" "$OUT_DIR"
    log "环境预检通过：JOBS=$JOBS  WORK=$WORK  日志=$LOG"
}

# ----------------------- 1/3 确保 CMake >= 3.28 -----------------------------
ensure_cmake() {
    if command -v cmake >/dev/null 2>&1; then
        local v
        v="$(cmake --version | head -1 | grep -oE '[0-9]+\.[0-9]+(\.[0-9]+)?' | head -1)"
        if version_ge "$v" "$CMAKE_REQUIRED"; then
            log "系统 cmake $v 满足 >= $CMAKE_REQUIRED"
            CMAKE_BIN="$(command -v cmake)"
            return
        fi
        warn "系统 cmake $v 低于 $CMAKE_REQUIRED（onnxruntime 要求）→ 尝试升级"
    else
        warn "未找到 cmake → 获取 $CMAKE_REQUIRED+"
    fi

    # 途径一：pip（PyPI 没有 loongarch64 的 cmake wheel，多半失败，试一下无妨）
    if command -v pip3 >/dev/null 2>&1; then
        log "尝试 pip3 安装 cmake $CMAKE_VER ..."
        if pip3 install --user "cmake==$CMAKE_VER" >/dev/null 2>&1 \
           && "$HOME/.local/bin/cmake" --version >/dev/null 2>&1; then
            CMAKE_BIN="$HOME/.local/bin/cmake"
            log "pip 安装成功：$CMAKE_BIN"
            return
        fi
        warn "pip 不可用，改从源码编译 cmake"
    fi

    # 途径二：源码编译（bootstrap 不依赖 OpenSSL，内置 curl 即可）
    mkdir -p "$WORK/cmake-build"
    cd "$WORK/cmake-build"
    if [ -n "${CMAKE_TARBALL:-}" ] && [ -f "$CMAKE_TARBALL" ]; then
        cp -f "$CMAKE_TARBALL" cmake-src.tar.gz
    else
        log "下载 cmake $CMAKE_VER 源码包 ..."
        curl -fL --retry 3 -o cmake-src.tar.gz \
            "https://github.com/Kitware/CMake/releases/download/v${CMAKE_VER}/cmake-${CMAKE_VER}.tar.gz" \
            || die "下载失败。无外网时请预先下载 cmake-${CMAKE_VER}.tar.gz，用 CMAKE_TARBALL=/路径 指定后重跑"
    fi
    [ -d "cmake-$CMAKE_VER" ] || tar xzf cmake-src.tar.gz
    cd "cmake-$CMAKE_VER"
    log "编译 cmake（约 5-15 分钟，-j$JOBS）..."
    ./bootstrap --prefix="$WORK/cmake-install" --parallel="$JOBS"
    make -j"$JOBS"
    make install
    CMAKE_BIN="$WORK/cmake-install/bin/cmake"
    log "cmake 就绪：$($CMAKE_BIN --version | head -1)"
}

# --------------------- 2/3 OpenCV 4.6.0 裁剪构建 ----------------------------
# 只编 SDK 算法用到的模块（core/imgproc/imgcodecs/calib3d/features2d/flann/ml），
# 聚合成 SDK 链接所需的 libopencv_world.so；图像编解码用源码内置 3rdparty，
# 关掉一切 GUI/视频/系统多媒体依赖，无需额外系统库。
build_opencv() {
    [ -d "$SRC_OCV" ] || die "OpenCV 源码目录不存在：$SRC_OCV（用 SRC_OCV=路径 指定）"
    log "========== 2/3 编译 OpenCV $OPENCV_VER（裁剪 + world）=========="
    "$CMAKE_BIN" -S "$SRC_OCV" -B "$WORK/ocv-build" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$OUT_DIR/opencv-install" \
        -DBUILD_LIST=core,imgproc,imgcodecs,calib3d,features2d,flann,ml,world \
        -DBUILD_opencv_world=ON \
        -DBUILD_SHARED_LIBS=ON \
        -DBUILD_TESTS=OFF -DBUILD_PERF_TESTS=OFF -DBUILD_EXAMPLES=OFF -DBUILD_DOCS=OFF \
        -DBUILD_JAVA=OFF -DBUILD_opencv_apps=OFF -DBUILD_opencv_python3=OFF \
        -DBUILD_ZLIB=ON -DBUILD_PNG=ON -DBUILD_JPEG=ON -DBUILD_TIFF=ON \
        -DBUILD_WEBP=OFF -DBUILD_OPENEXR=OFF -DBUILD_TBB=OFF \
        -DWITH_GTK=OFF -DWITH_QT=OFF -DWITH_OPENGL=OFF -DWITH_V4L=OFF -DWITH_VA=OFF \
        -DWITH_VA_INTEL=OFF -DWITH_1394=OFF -DWITH_FFMPEG=OFF -DWITH_GSTREAMER=OFF \
        -DWITH_IPP=OFF -DWITH_ITT=OFF -DWITH_TBB=OFF -DWITH_OPENCL=OFF -DWITH_EIGEN=OFF \
        -DWITH_PYTHON=OFF -DWITH_JAVA=OFF -DWITH_MATLAB=OFF -DWITH_LAPACK=OFF \
        -DWITH_PROTOBUF=OFF
    "$CMAKE_BIN" --build "$WORK/ocv-build" -j "$JOBS"
    "$CMAKE_BIN" --install "$WORK/ocv-build"
}

# ---------------------- 3/3 ONNX Runtime 1.25.1 构建 ------------------------
build_onnxruntime() {
    [ -d "$SRC_ORT/cmake" ] || die "ONNX Runtime 源码目录不存在：$SRC_ORT（用 SRC_ORT=路径 指定）"
    log "========== 3/3 编译 ONNX Runtime $ORT_VER =========="

    # 子模块：有 .git 就补齐；没有则靠 configure 阶段 FetchContent 在线下载
    if [ -d "$SRC_ORT/.git" ]; then
        log "补齐 git 子模块（protobuf/onnx/eigen 等，视网速可能较久）..."
        git -C "$SRC_ORT" submodule update --init --recursive \
            || warn "子模块拉取失败，将在 configure 阶段在线下载依赖（FetchContent）"
    fi
    if [ -z "$(ls -A "$SRC_ORT/cmake/external/protobuf" 2>/dev/null)" ]; then
        warn "cmake/external/protobuf 为空：configure 需要网络在线下载依赖"
    fi

    "$CMAKE_BIN" -S "$SRC_ORT/cmake" -B "$WORK/ort-build" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$OUT_DIR/ort-install" \
        -DCMAKE_COMPILE_WARNING_AS_ERROR=OFF \
        -Donnxruntime_BUILD_SHARED_LIB=ON \
        -Donnxruntime_BUILD_UNIT_TESTS=OFF \
        -Donnxruntime_ENABLE_PYTHON=OFF \
        -Donnxruntime_ENABLE_TRAINING=OFF \
        -Donnxruntime_BUILD_APPLE_FRAMEWORK=OFF \
        -Donnxruntime_USE_CUDA=OFF \
        -Donnxruntime_USE_TENSORRT=OFF \
        -Donnxruntime_USE_OPENVINO=OFF \
        -Donnxruntime_USE_XNNPACK=OFF \
        -Donnxruntime_USE_COREML=OFF
    "$CMAKE_BIN" --build "$WORK/ort-build" -j "$JOBS"
    "$CMAKE_BIN" --install "$WORK/ort-build" || warn "install 失败不影响：产物直接从 build 目录收集"
}

# --------------------------- 收集产物并打包 ---------------------------------
package() {
    log "========== 收集产物并打包 =========="
    local pack="$OUT_DIR/pack"
    rm -rf "$pack"
    mkdir -p "$pack/libOpenCV460/lib/Linux/loongarch64"
    mkdir -p "$pack/onnxruntime-$ORT_VER/lib/Linux/loongarch64"

    # OpenCV：cp -L 把符号链接落成真实文件，避免 Windows 解包时符号链接失效
    local ocv_so
    ocv_so="$(find "$OUT_DIR/opencv-install" -name 'libopencv_world.so*' -type f 2>/dev/null | head -1)"
    [ -n "$ocv_so" ] || die "未找到编译产物 libopencv_world.so"
    local ocv_libdir; ocv_libdir="$(dirname "$ocv_so")"
    local f
    for f in "$ocv_libdir"/libopencv_world.so*; do
        [ -e "$f" ] && cp -L "$f" "$pack/libOpenCV460/lib/Linux/loongarch64/"
    done

    # ONNX Runtime：先找 install 目录，找不到退回 build 目录
    local ort_real
    ort_real="$(find "$OUT_DIR/ort-install" -name 'libonnxruntime.so.*' -type f 2>/dev/null | head -1)"
    [ -n "$ort_real" ] || ort_real="$(find "$WORK/ort-build" -name 'libonnxruntime.so.*' -type f 2>/dev/null | head -1)"
    [ -n "$ort_real" ] || die "未找到编译产物 libonnxruntime.so"
    local ort_libdir; ort_libdir="$(dirname "$ort_real")"
    for f in "$ort_libdir"/libonnxruntime.so* "$ort_libdir"/libonnxruntime_providers_shared.so*; do
        [ -e "$f" ] && cp -L "$f" "$pack/onnxruntime-$ORT_VER/lib/Linux/loongarch64/"
    done

    # ONNX 1.25.1 头文件（SDK 算法代码用 1.25.1 头编译）
    cp -a "$SRC_ORT/include" "$pack/onnxruntime-$ORT_VER/include"

    # 架构校验：必须都是 LoongArch
    log "校验 ELF 架构："
    local m
    for f in "$pack/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so" \
             "$pack/onnxruntime-$ORT_VER/lib/Linux/loongarch64/libonnxruntime.so"; do
        m="$(readelf -h "$f" 2>/dev/null | awk '/Machine:/{print $NF}')"
        [ "$m" = "LoongArch" ] || die "$f 架构异常：Machine=$m（期望 LoongArch）"
        echo "  OK  $(basename "$f")  Machine=$m  $(du -h "$f" | cut -f1)"
    done

    local tgz="$OUT_DIR/loong3rd_${OPENCV_VER}_${ORT_VER}_$(date +%Y%m%d_%H%M).tar.gz"
    tar czf "$tgz" -C "$pack" .
    log "打包完成：$tgz  $(du -h "$tgz" | cut -f1)"
    md5sum "$tgz"

    echo
    echo "==================================================================="
    echo "后续步骤："
    echo "  1) 把 $tgz 拷回 Windows（U盘/scp 均可）"
    echo "  2) Windows Git Bash 执行："
    echo "       bash D:/git/oxi/script/shell/loongarch/import_loong_3rd.sh <tar.gz路径>"
    echo "  3) 重新执行 SDKBuildTools 的“龙芯构建”：会自动检测到龙芯版"
    echo "     OpenCV/ONNX，编译并回传 libFAPAlgo.so（算法库）"
    echo "==================================================================="
}

main() {
    check_env
    # 全程日志（含各步骤输出）
    exec > >(tee -a "$LOG") 2>&1
    log "真机第三方库构建开始：$(date '+%F %T')"
    ensure_cmake
    build_opencv
    build_onnxruntime
    package
    log "全部完成：$(date '+%F %T')"
}

main "$@"
