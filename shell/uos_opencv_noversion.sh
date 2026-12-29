#!/usr/bin/env bash
# =============================================================================
# uos_opencv_noversion.sh —— 在 docker uos-dev（UOS x64）容器里重新编译
#                            OpenCV 4.6.0，只产出单个无版本号的 libopencv_world.so
#
# 背景：原 /opt/opencv-build 产出 libopencv_world.so.4.6.0（软链 .so/.so.406，
#       SONAME=libopencv_world.so.406）。SDK/客户机只需要一个真实 ELF 文件
#       libopencv_world.so（SONAME=libopencv_world.so），不要任何带版本号的文件。
#
# 复用 /opt/opencv-build 已有 CMakeCache 与 3rdparty 缓存，只增量重链，速度快。
# 收尾：删版本文件与软链 → 单真实文件 → patchelf 改 SONAME → 校验。
#
# 落点（容器内同步 + 回传宿主 Windows）：
#   /opt/opencv-build/lib/libopencv_world.so
#   /work/3rd/libOpenCV460/lib/Linux/x64/libopencv_world.so
#   /work/uso/libopencv_world.so
#   D:/git/3rd/libOpenCV460/lib/Linux/x64/libopencv_world.so
#
# 用法（Windows Git Bash）：
#   ./uos_opencv_noversion.sh                 # 编译 + 同步落点 + 回传宿主
#   ./uos_opencv_noversion.sh --no-deploy      # 只在容器内编译同步
#   ./uos_opencv_noversion.sh --clean          # 清空 /opt/opencv-build 全量重编
#
# 环境变量：CONTAINER, JOBS, HOST_OUT
# =============================================================================
set -Eeuo pipefail

log()  { printf '\n\033[1;32m[%s]\033[0m %s\n' "$(date +%H:%M:%S)" "$*"; }
warn() { printf '\033[1;33m[WARN]\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31m[ERROR]\033[0m %s\n' "$*" >&2; exit 1; }

CONTAINER="${CONTAINER:-uos-dev}"
JOBS="${JOBS:-$(nproc 2>/dev/null || echo 8)}"
HOST_OUT="${HOST_OUT:-D:/git/3rd/libOpenCV460/lib/Linux/x64}"

CLEAN=0
DO_DEPLOY=1
while [ $# -gt 0 ]; do
    case "$1" in
        --clean)     CLEAN=1; shift ;;
        --no-deploy) DO_DEPLOY=0; shift ;;
        -j|--jobs)   JOBS="${2:?--jobs 需要数值}"; shift 2 ;;
        -h|--help)   sed -n '2,30p' "$0"; exit 0 ;;
        *)           die "未知参数：$1" ;;
    esac
done

docker inspect "$CONTAINER" >/dev/null 2>&1 || die "容器不存在或未运行：$CONTAINER"

log "在容器 $CONTAINER (UOS x64) 内编译 OpenCV 4.6.0（JOBS=$JOBS，CLEAN=$CLEAN）"
MSYS_NO_PATHCONV=1 docker exec -i -e "JOBS=$JOBS" -e "CLEAN=$CLEAN" \
    "$CONTAINER" bash -s <<'INNER_EOF'
set -Eeuo pipefail
log()  { printf '\n\033[1;32m[%s]\033[0m %s\n' "$(date +%H:%M:%S)" "$*"; }
warn() { printf '\033[1;33m[WARN]\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31m[ERROR]\033[0m %s\n' "$*" >&2; exit 1; }

[ "$(uname -m)" = "x86_64" ] || die "本容器不是 x86_64：$(uname -m)"
SRC="/opt/opencv-4.6.0"
BUILD="/opt/opencv-build"
[ -d "$SRC/cmake" ] || die "找不到 OpenCV 源码：$SRC"
command -v patchelf >/dev/null 2>&1 || die "缺少 patchelf"

if [ "$CLEAN" = "1" ]; then
    log "--clean：清空 $BUILD"
    rm -rf "$BUILD"
fi

if [ ! -f "$BUILD/CMakeCache.txt" ]; then
    log "1/4 CMake 初次配置（复用原裁剪参数）"
    cmake -S "$SRC" -B "$BUILD" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX=/work/3rd/libOpenCV460 \
        -DCMAKE_SHARED_LINKER_FLAGS="-Wl,-soname,libopencv_world.so" \
        -DBUILD_LIST=core,imgproc,imgcodecs,calib3d,features2d,flann,ml,world \
        -DBUILD_opencv_ml=ON -DBUILD_opencv_world=ON -DBUILD_SHARED_LIBS=ON \
        -DBUILD_TESTS=OFF -DBUILD_PERF_TESTS=OFF -DBUILD_EXAMPLES=OFF -DBUILD_DOCS=OFF \
        -DBUILD_JAVA=OFF -DBUILD_opencv_apps=OFF -DBUILD_opencv_python3=OFF \
        -DBUILD_ZLIB=ON -DBUILD_PNG=ON -DBUILD_JPEG=ON -DBUILD_TIFF=ON \
        -DBUILD_WEBP=OFF -DBUILD_OPENEXR=OFF -DBUILD_TBB=OFF \
        -DWITH_GTK=OFF -DWITH_QT=OFF -DWITH_OPENGL=OFF -DWITH_V4L=OFF \
        -DWITH_FFMPEG=OFF -DWITH_GSTREAMER=OFF -DWITH_IPP=OFF -DWITH_ITT=OFF \
        -DWITH_OPENCL=OFF -DWITH_EIGEN=OFF -DWITH_PYTHON=OFF -DWITH_JAVA=OFF \
        -DWITH_LAPACK=OFF -DWITH_PROTOBUF=OFF
else
    log "1/4 复用现有 CMakeCache，启用 ml 模块并更新链接器 soname 参数"
    cmake -S "$SRC" -B "$BUILD" \
        -DBUILD_opencv_ml=ON -DBUILD_opencv_world=ON \
        -DCMAKE_SHARED_LINKER_FLAGS="-Wl,-soname,libopencv_world.so"
fi

log "2/4 编译（make -j$JOBS，增量重链）"
make -C "$BUILD" -j"$JOBS"

log "3/4 收尾：只留单个无版本号真实 ELF libopencv_world.so"
LIB="$BUILD/lib"
ls -lah "$LIB"/libopencv_world.so* 2>/dev/null || true

REAL_SO=""
for f in "$LIB"/libopencv_world.so.4.6.0 "$LIB"/libopencv_world.so.4.6 \
         "$LIB"/libopencv_world.so.406 "$LIB"/libopencv_world.so; do
    if [ -f "$f" ] && [ ! -L "$f" ] && readelf -h "$f" >/dev/null 2>&1; then
        REAL_SO="$f"
        break
    fi
done
[ -n "$REAL_SO" ] || die "未找到真实的 libopencv_world ELF：$LIB"

TMP_SO="/tmp/libopencv_world.so.$$"
cp -f "$REAL_SO" "$TMP_SO"
rm -f "$LIB"/libopencv_world.so "$LIB"/libopencv_world.so.*
mv -f "$TMP_SO" "$LIB/libopencv_world.so"

# CMake 的 SOVERSION 会在链接命令尾部追加 -Wl,-soname,libopencv_world.so.406，
# 覆盖 CMAKE_SHARED_LINKER_FLAGS；统一用 patchelf 强制改成无版本号 SONAME。
SONAME="$(readelf -d "$LIB/libopencv_world.so" 2>/dev/null | awk '/SONAME/{print $NF}' | tr -d '[]')"
if [ "$SONAME" != "libopencv_world.so" ]; then
    warn "SONAME=$SONAME → patchelf 修正为 libopencv_world.so"
    patchelf --set-soname libopencv_world.so "$LIB/libopencv_world.so"
fi

# 同步到容器内其它落点，并清理版本文件/软链
for dest in /work/3rd/libOpenCV460/lib/Linux/x64 /work/uso; do
    mkdir -p "$dest"
    rm -f "$dest"/libopencv_world.so "$dest"/libopencv_world.so.*
    cp -f "$LIB/libopencv_world.so" "$dest/libopencv_world.so"
    log "  同步 → $dest/libopencv_world.so"
done

log "4/4 校验"
for f in "$LIB/libopencv_world.so" \
         /work/3rd/libOpenCV460/lib/Linux/x64/libopencv_world.so \
         /work/uso/libopencv_world.so; do
    [ -f "$f" ] && [ ! -L "$f" ] || die "$f 不是真实文件"
    readelf -h "$f" | grep -E "Machine" | head -1
    soname="$(readelf -d "$f" 2>/dev/null | awk '/SONAME/{print $NF}' | tr -d '[]')"
    [ "$soname" = "libopencv_world.so" ] || die "$f SONAME 错误：$soname"
    cnt="$(find "$(dirname "$f")" -maxdepth 1 -name 'libopencv_world.so*' | wc -l)"
    [ "$cnt" -eq 1 ] || die "$(dirname "$f") 下 libopencv_world.so* 应为 1 个，实际 $cnt"
    # 确认 ml 模块已静态合并进 world（Thales/NFIQ2 等算法需要 cv::ml::RTrees）
    # 用 awk 读完全部输入，避免 grep -q 在 pipefail 下提前关管道触发 SIGPIPE 误判
    nm -DC "$f" 2>/dev/null | awk '/cv::ml::RTrees::create/{ok=1} END{exit !ok}' \
        || die "$f 缺少 cv::ml::RTrees::create（ml 模块未编进 world）"
    echo "  OK $f  SONAME=$soname  ML=yes  $(du -h "$f" | cut -f1)"
done
INNER_EOF

if [ "$DO_DEPLOY" = "1" ]; then
    log "回传产物到宿主 $HOST_OUT/libopencv_world.so"
    mkdir -p "$HOST_OUT"
    # 只删确切的带版本号文件，不用 libopencv_world.so.* 通配（避免误删 .bak-* 备份）
    rm -f "$HOST_OUT/libopencv_world.so" \
          "$HOST_OUT/libopencv_world.so.4.6.0" \
          "$HOST_OUT/libopencv_world.so.4.6" \
          "$HOST_OUT/libopencv_world.so.406"
    MSYS_NO_PATHCONV=1 docker cp "$CONTAINER:/opt/opencv-build/lib/libopencv_world.so" \
        "$HOST_OUT/libopencv_world.so"
    ls -lah "$HOST_OUT"/libopencv_world.so*
    log "完成：$HOST_OUT/libopencv_world.so"
fi
