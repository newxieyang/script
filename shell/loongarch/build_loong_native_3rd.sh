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
# OpenCV 产物只有一个不带版本号的真实 ELF：libopencv_world.so
#   （无 .so.4.6 / .so.4.6.0，SONAME=libopencv_world.so，与 opencv-wsl.sh 口径一致）
#
# 可覆盖的环境变量：
#   SRC_OCV  OpenCV 源码目录       SRC_ORT  ONNX Runtime 源码目录
#   WORK     构建工作目录          JOBS     并行度（默认 nproc）
#   CMAKE_TARBALL  预下载好的 cmake 源码包路径（无外网时用）
#   ONLY_OPENCV=1  只重编 OpenCV，跳过 ONNX 编译（打包复用上次已编好的 ONNX 产物）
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
#
# 产物要求：只要单个不带版本号的 libopencv_world.so（不要 .so.4.6 / .so.4.6.0），
# 且 ELF SONAME = libopencv_world.so。这样 libFAPAlgo.so 链接时的 DT_NEEDED
# 就是 libopencv_world.so，客户机目录里放一个文件即可运行。
# 实现：链接阶段直接 -Wl,-soname,libopencv_world.so（BUILD_LIST 下只会产出 world
# 一个 .so，其余模块静态合并进 world），install 后再 finalize 成单文件。
build_opencv() {
    [ -d "$SRC_OCV" ] || die "OpenCV 源码目录不存在：$SRC_OCV（用 SRC_OCV=路径 指定）"
    log "========== 2/3 编译 OpenCV $OPENCV_VER（裁剪 + world，无版本号）=========="
    # 干净重编：清掉上一次的构建/安装目录，避免残留带版本号的旧产物或缓存
    rm -rf "$WORK/ocv-build" "$OUT_DIR/opencv-install"
    local link_flags="-Wl,-soname,libopencv_world.so"
    [ -n "${CMAKE_SHARED_LINKER_FLAGS:-}" ] && link_flags="$CMAKE_SHARED_LINKER_FLAGS $link_flags"
    "$CMAKE_BIN" -S "$SRC_OCV" -B "$WORK/ocv-build" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$OUT_DIR/opencv-install" \
        -DCMAKE_SHARED_LINKER_FLAGS="$link_flags" \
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
    finalize_opencv_world "$OUT_DIR/opencv-install"
}

# 把 install 目录里的 libopencv_world.so* 收尾成唯一的真实 ELF 文件 libopencv_world.so，
# 删除 .so.4.6 / .so.4.6.0 等版本文件与符号链接，并核验 SONAME。
finalize_opencv_world() {
    local target_dir="$1"
    local lib_dir
    if [ -d "$target_dir/lib" ]; then
        lib_dir="$target_dir/lib"
    elif [ -d "$target_dir/lib64" ]; then
        lib_dir="$target_dir/lib64"
    else
        die "找不到 OpenCV 安装 lib 目录：$target_dir"
    fi

    log "收尾 OpenCV：$lib_dir"
    ls -lah "$lib_dir"/libopencv_world.so* 2>/dev/null || true

    # 找真实 ELF（优先带版本号的实体文件，其次已有的 libopencv_world.so）
    local real_so="" f
    for f in "$lib_dir"/libopencv_world.so.4.6.0 \
             "$lib_dir"/libopencv_world.so.4.6 \
             "$lib_dir"/libopencv_world.so; do
        if [ -f "$f" ] && [ ! -L "$f" ] && readelf -h "$f" >/dev/null 2>&1; then
            real_so="$f"
            break
        fi
    done
    [ -n "$real_so" ] || die "未找到真实的 libopencv_world ELF 文件：$lib_dir"

    # 先复制到临时文件，再删除全部 .so*（避免 libopencv_world.so 本身是软链时被覆盖）
    local tmp_so="${TMPDIR:-/tmp}/libopencv_world.so.$$"
    cp -f "$real_so" "$tmp_so"
    rm -f "$lib_dir"/libopencv_world.so "$lib_dir"/libopencv_world.so.*
    mv -f "$tmp_so" "$lib_dir/libopencv_world.so"

    # SONAME 兜底修正：链接器已设好时不需 patchelf；若仍带版本号则尝试 patchelf
    local soname
    soname="$(readelf -d "$lib_dir/libopencv_world.so" 2>/dev/null | awk '/SONAME/{print $NF}' | tr -d '[]')"
    if [ -n "$soname" ] && [ "$soname" != "libopencv_world.so" ]; then
        if command -v patchelf >/dev/null 2>&1; then
            warn "SONAME=$soname → 用 patchelf 修正为 libopencv_world.so"
            patchelf --set-soname libopencv_world.so "$lib_dir/libopencv_world.so" \
                || die "patchelf 修正 SONAME 失败"
        else
            die "SONAME 仍为 $soname 且系统无 patchelf；请安装 patchelf 后重跑，或检查链接器参数是否生效"
        fi
    fi

    # 校验：唯一、真实文件、非软链、ELF、SONAME 正确
    local count
    count="$(find "$lib_dir" -maxdepth 1 -name 'libopencv_world.so*' | wc -l)"
    [ "$count" -eq 1 ] || die "libopencv_world.so* 应只有 1 个，实际 $count 个"
    [ -f "$lib_dir/libopencv_world.so" ] && [ ! -L "$lib_dir/libopencv_world.so" ] \
        || die "libopencv_world.so 不是真实文件（仍是软链接或缺失）"
    readelf -h "$lib_dir/libopencv_world.so" >/dev/null 2>&1 || die "libopencv_world.so 不是 ELF"
    soname="$(readelf -d "$lib_dir/libopencv_world.so" 2>/dev/null | awk '/SONAME/{print $NF}' | tr -d '[]')"
    log "OpenCV 收尾完成：$(basename "$lib_dir/libopencv_world.so")  SONAME=${soname:-<无>}  $(du -h "$lib_dir/libopencv_world.so" | cut -f1)"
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

    # OpenCV：只收单个不带版本号的真实 ELF 文件 libopencv_world.so
    # （finalize_opencv_world 已把 .so.4.6 / .so.4.6.0 与符号链接清理干净）
    local ocv_so=""
    [ -f "$OUT_DIR/opencv-install/lib/libopencv_world.so" ] && ocv_so="$OUT_DIR/opencv-install/lib/libopencv_world.so"
    [ -z "$ocv_so" ] && [ -f "$OUT_DIR/opencv-install/lib64/libopencv_world.so" ] && ocv_so="$OUT_DIR/opencv-install/lib64/libopencv_world.so"
    [ -n "$ocv_so" ] && [ ! -L "$ocv_so" ] || die "未找到收尾后的真实 libopencv_world.so"
    cp -f "$ocv_so" "$pack/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so"
    local ocv_count
    ocv_count="$(find "$pack/libOpenCV460/lib/Linux/loongarch64" -maxdepth 1 -name 'libopencv_world.so*' | wc -l)"
    [ "$ocv_count" -eq 1 ] || die "打包目录内 libopencv_world.so* 应只有 1 个，实际 $ocv_count 个"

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
    [ -d "$SRC_ORT/include" ] && cp -a "$SRC_ORT/include" "$pack/onnxruntime-$ORT_VER/include"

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
    echo "  3) 重新执行 OXiTools 的“龙芯构建”：会自动检测到龙芯版"
    echo "     OpenCV/ONNX，编译并回传 libFAPAlgo.so（算法库）"
    echo "==================================================================="
}

main() {
    check_env
    # 全程日志（含各步骤输出）
    exec > >(tee -a "$LOG") 2>&1
    log "真机第三方库构建开始：$(date '+%F %T')  仅重编 OpenCV=${ONLY_OPENCV:-0}"
    ensure_cmake
    build_opencv
    if [ "${ONLY_OPENCV:-0}" = "1" ]; then
        # 只重编 OpenCV：跳过 ONNX 编译，但打包仍需已有 ONNX 产物（上次全量编译留下的）
        log "ONLY_OPENCV=1 → 跳过 ONNX 编译，打包复用已有 ONNX 产物"
    else
        build_onnxruntime
    fi
    package
    log "全部完成：$(date '+%F %T')"
}

main "$@"
