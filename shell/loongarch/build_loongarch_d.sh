#!/usr/bin/env bash
# =============================================================================
# build_loongarch_d.sh —— 龙芯 LoongArch64 / 麒麟 Qt 构建 + 产物回传
#
# 源码真源（宿主 Windows 路径）：
#   SDK = D:/git/oxi/oxiscansdk/oxiscansdk
#   Qt  = D:/git/oxi/oxiscansdk/oxiscansdk_qt
#   3rd = D:/git/3rd
# 容器以只读 bind mount 访问宿主源码 /work/host/{oxiscansdk,oxiscansdk_qt,3rd}，
# 再在容器内本地拷贝成工作副本 /work/dsrc/...（约 3 秒）——避免跨虚拟机的
# docker cp（约 1.5 分钟），同时保证补丁/中间产物不会写回宿主源码。
#
# 优化点（相对旧版 .workbuddy/tools/loongarch/build_loongarch_d.sh）：
#   1. 不依赖当前工作目录：模板从脚本自身所在目录查找
#   2. 自动探测 docker CLI、启动容器、注册 loong64 binfmt、必要时创建容器
#   3. 默认增量构建；--clean 才全量清空。模板/moc/rcc 内容不变时不改时间戳
#   4. 构建完自动回传 4 个产物到仓库 + 发布包（--no-deploy 可关闭）
#   5. 内部构建脚本走 stdin 传入容器，不再在仓库里生成 _build_inner.sh
#   6. 源码改只读挂载 + 容器内本地拷贝工作副本，替代 docker cp 跨虚拟机同步
#
# 用法（Windows Git Bash）：
#   ./build_loongarch_d.sh                  # 同步源码 → 增量构建 → 回传产物
#   ./build_loongarch_d.sh --clean          # 全量重建（约 11 分钟）
#   ./build_loongarch_d.sh --deploy-only    # 只回传容器内已有产物，不重新构建
#   ./build_loongarch_d.sh --check          # 只做环境预检
#   ./build_loongarch_d.sh --help
#
# 可用环境变量（覆盖默认值）：
#   DOCKER, CONTAINER, IMAGE, SRC_ROOT, JOBS, BUILD_TYPE,
#   HOST_SDK, HOST_QT, HOST_3RD, PKG_DIR, LOG_FILE
# =============================================================================
set -Eeuo pipefail

log()  { printf '\n\033[1;32m[%s]\033[0m %s\n' "$(date +%H:%M:%S)" "$*"; }
warn() { printf '\033[1;33m[WARN]\033[0m %s\n' "$*" >&2; }
# Windows 弹窗提示：WScript.Shell.Popup 第二个参数是超时秒数（到时自动关闭，
# 不会让自动化流程永久卡住）；非 Windows 环境静默跳过。
popup() {
    local ps_exe ps_msg ps_cmd
    if command -v powershell.exe >/dev/null 2>&1; then
        ps_exe="powershell.exe"
    elif command -v pwsh.exe >/dev/null 2>&1; then
        ps_exe="pwsh.exe"
    else
        return 0
    fi
    # PowerShell 单引号字符串里用两个单引号表示一个单引号
    ps_msg="$(printf '%s' "$1" | sed "s/'/''/g")"
    ps_cmd="\$w = New-Object -ComObject WScript.Shell; \$w.Popup('$ps_msg', 20, '龙芯构建环境检查', 48) | Out-Null"
    "$ps_exe" -NoProfile -NonInteractive -Command "$ps_cmd" >/dev/null 2>&1 || true
}

die()  {
    printf '\033[1;31m[ERROR]\033[0m %s\n' "$*" >&2
    popup "环境检查失败：$*"
    exit 1
}

usage() {
    cat <<'USAGE'
Usage: build_loongarch_d.sh [options]

Options:
  --clean          全量重建（默认增量，保留构建缓存）
  --no-sync        跳过同步宿主源码到容器
  --sync-only      只同步源码到容器，不构建不回传
  --no-deploy      构建后不回传产物
  --deploy-only    只回传容器内现有产物（不构建）
  --check          只做环境预检（含容器/编译工具），不构建不回传
  -j, --jobs N     并行编译数（默认 1，QEMU 下建议 1）
  --build-type T   Release|Debug（默认 Release）
  --container N    容器名（默认 kylin-build）
  --src-root P     容器源码根（默认 /work/dsrc）
  --pkg-dir P      发布包根目录
  -h, --help       显示帮助

环境变量：DOCKER, CONTAINER, IMAGE, SRC_ROOT, JOBS, BUILD_TYPE,
          HOST_SDK, HOST_QT, HOST_3RD, PKG_DIR, LOG_FILE
USAGE
    exit 0
}

# ------------------------------- 默认配置 -----------------------------------
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TEMPLATE="$SCRIPT_DIR/CMakeLists.qt.loong.template"

CONTAINER="${CONTAINER:-kylin-build}"
# v2 在 v1 基础上固化了 Qt 5.11.1 工具链（moc.real/rcc.real 等），
# 重建容器也不会丢（旧容器是手工装的，删掉即失）
IMAGE="${IMAGE:-kylin-dev:v2}"
SRC_ROOT="${SRC_ROOT:-/work/dsrc}"
JOBS="${JOBS:-1}"
BUILD_TYPE="${BUILD_TYPE:-Release}"
ARCH_TAG="loongarch64"
QT_PREFIX="/usr/lib64/cmake/Qt5"
MOUNT_ROOT="${MOUNT_ROOT:-/work/host}"   # 宿主源码在容器内的只读挂载点

HOST_SDK="${HOST_SDK:-D:/git/oxi/oxiscansdk/oxiscansdk}"
HOST_QT="${HOST_QT:-D:/git/oxi/oxiscansdk/oxiscansdk_qt}"
HOST_3RD="${HOST_3RD:-D:/git/3rd}"
PKG_DIR="${PKG_DIR:-D:/GSerSDKLib/scanSDK/OXi_FP_SDK_v2.0.1.9}"
LOG_FILE="${LOG_FILE:-$SCRIPT_DIR/build_loongarch_d.log}"

CLEAN=0
DO_SYNC=1
DO_DEPLOY=1
DEPLOY_ONLY=0
SYNC_ONLY=0
CHECK_ONLY=0

# ------------------------------- 参数解析 -----------------------------------
while [ $# -gt 0 ]; do
    case "$1" in
        --clean)       CLEAN=1; shift ;;
        --no-sync)     DO_SYNC=0; shift ;;
        --sync-only)   SYNC_ONLY=1; shift ;;
        --no-deploy)   DO_DEPLOY=0; shift ;;
        --deploy-only) DEPLOY_ONLY=1; DO_SYNC=0; shift ;;
        --check)       CHECK_ONLY=1; shift ;;
        -j|--jobs)     JOBS="${2:?--jobs 需要一个数值}"; shift 2 ;;
        --build-type)  BUILD_TYPE="${2:?--build-type 需要一个值}"; shift 2 ;;
        --container)   CONTAINER="${2:?--container 需要一个值}"; shift 2 ;;
        --src-root)    SRC_ROOT="${2:?--src-root 需要一个值}"; shift 2 ;;
        --pkg-dir)     PKG_DIR="${2:?--pkg-dir 需要一个值}"; shift 2 ;;
        -h|--help)     usage ;;
        *) die "未知参数：$1（用 --help 查看用法）" ;;
    esac
done

# Git Bash 下把 MSYS 路径转成 docker.exe 能认的 Windows 路径
to_win() {
    if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s' "$1"; fi
}

# ------------------------------ Docker 探测 ---------------------------------
find_docker() {
    if [ -n "${DOCKER:-}" ] && [ -x "$DOCKER" ]; then return; fi
    if command -v docker >/dev/null 2>&1; then
        DOCKER="$(command -v docker)"
        return
    fi
    local up
    up="$(printf '%s' "${USERPROFILE:-}" | sed 's#\\#/#g; s#^\([A-Za-z]\):#/\1#')"
    local candidates=(
        "${up}/AppData/Local/Programs/DockerDesktop/resources/bin/docker.exe"
        "/c/Users/${USERNAME:-yang.xie}/AppData/Local/Programs/DockerDesktop/resources/bin/docker.exe"
    )
    for c in "${candidates[@]}"; do
        if [ -x "$c" ]; then DOCKER="$c"; return; fi
    done
    die "找不到 docker CLI，可用 DOCKER=/path/to/docker 指定"
}

dx() { MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' "$DOCKER" exec "$CONTAINER" bash -c "$1"; }

container_up()     { "$DOCKER" ps --format '{{.Names}}'     | grep -qx "$CONTAINER"; }
container_exists() { "$DOCKER" ps -a --format '{{.Names}}' | grep -qx "$CONTAINER"; }

register_binfmt() {
    log "注册 QEMU loong64 binfmt"
    if MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' \
       "$DOCKER" run --rm --privileged tonistiigi/binfmt:latest --install linux/loong64 \
       >/dev/null 2>&1; then
        log "binfmt 注册完成"
    else
        warn "binfmt 注册失败（权限受限？若容器此前可运行可忽略）"
    fi
}

ensure_container() {
    if container_up; then
        log "容器 $CONTAINER 已在运行"
        return
    fi
    if container_exists; then
        log "启动已存在的容器 $CONTAINER"
        "$DOCKER" start "$CONTAINER" >/dev/null 2>&1 || true
        if container_up; then return; fi
        # Docker Desktop 重启后 loong64 binfmt 注册会丢失：
        # 表现为 start 成功但容器立刻退出，日志是 exec /usr/bin/sleep: exec format error
        warn "容器启动后立即退出，通常是 loong64 binfmt 丢失 → 重新注册并重试"
        register_binfmt
        "$DOCKER" start "$CONTAINER" >/dev/null 2>&1 || die "容器 $CONTAINER 无法启动"
        container_up || die "容器 $CONTAINER 启动后仍不在运行列表"
        return
    fi
    log "容器不存在，创建 $CONTAINER（镜像 $IMAGE，只读挂载宿主源码）"
    # 镜像不存在时直接提示，不自动 pull（当前环境缺 docker-credential-desktop，
    # pull 会报凭证错误，掩盖真正原因）
    "$DOCKER" image inspect "$IMAGE" >/dev/null 2>&1 \
        || die "镜像 $IMAGE 不存在，请先手动执行：docker pull $IMAGE"
    register_binfmt
    MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' \
    "$DOCKER" run -d --name "$CONTAINER" --platform "linux/$ARCH_TAG" \
        -v "$(to_win "$HOST_SDK"):$MOUNT_ROOT/oxiscansdk:ro" \
        -v "$(to_win "$HOST_QT"):$MOUNT_ROOT/oxiscansdk_qt:ro" \
        -v "$(to_win "$HOST_3RD"):$MOUNT_ROOT/3rd:ro" \
        "$IMAGE" sleep infinity >/dev/null || die "创建容器失败"
    container_up || die "容器 $CONTAINER 未进入运行状态"
}

# ------------------------------- 环境预检 -----------------------------------
precheck() {
    find_docker
    log "docker: $DOCKER"
    # 注意：本机 docker info 偶发挂起，version/ps 正常，用 version 探测 daemon 即可
    "$DOCKER" version --format 'server={{.Server.Version}}' 2>&1 \
        || die "Docker daemon 不可用，请先启动 Docker Desktop（CLI：$DOCKER）"

    [ -f "$TEMPLATE" ] || die "缺少 Qt CMakeLists 龙芯模板：$TEMPLATE"
    for d in "$HOST_SDK" "$HOST_QT" "$HOST_3RD"; do
        [ -d "$d" ] || die "缺少宿主目录：$d"
    done
    [ -d "$HOST_SDK/base/src" ] || die "SDK 源码目录不存在：$HOST_SDK/base/src"
    [ -d "$HOST_QT/src" ] || die "Qt demo 源码目录不存在：$HOST_QT/src"
    for sub in libusb-1.0.27 libuvc0.7 lzma; do
        [ -d "$HOST_3RD/$sub" ] || die "缺少 3rd 子目录：$HOST_3RD/$sub"
    done
    for so in \
        "$HOST_3RD/libusb-1.0.27/lib/Linux/$ARCH_TAG/libusb1.0.so" \
        "$HOST_3RD/libuvc0.7/lib/Linux/$ARCH_TAG/libuvc0.7.so"; do
        [ -f "$so" ] || die "缺少预编译库：$so"
    done

    log "预检通过"
    if container_up; then
        log "容器 $CONTAINER 运行中"
    elif container_exists; then
        warn "容器 $CONTAINER 已停止（运行时会自动启动并按需注册 binfmt）"
    else
        warn "容器 $CONTAINER 不存在（运行时会自动创建）"
    fi
    log "脚本目录：$SCRIPT_DIR"
    log "模板文件：$TEMPLATE"
    log "发布包根目录：$PKG_DIR"
}

# 容器内编译工具验证（龙芯构建用的是容器里的工具链，不是宿主的 MSVC/Qt）
precheck_container_tools() {
    log "检查容器内编译工具链"
    local t
    for t in cmake make c++ /usr/lib64/qt5/bin/moc.real /usr/lib64/qt5/bin/rcc.real; do
        dx "command -v $t >/dev/null 2>&1" \
            || die "容器内缺少编译工具：$t（请检查镜像 $IMAGE 是否完整）"
    done
    dx "uname -m | grep -qi loong" \
        || die "容器架构不是 LoongArch64，当前：$(dx 'uname -m')"
    log "容器内编译工具链齐备"
}

# 校验只读挂载；旧容器没有挂载时重建（会丢容器内构建缓存，只发生一次）
check_mounts() {
    local probe="$MOUNT_ROOT/oxiscansdk/CMakeLists.txt $MOUNT_ROOT/oxiscansdk_qt/CMakeLists.txt $MOUNT_ROOT/3rd/lzma"
    if dx "ls -d $probe >/dev/null 2>&1"; then
        log "宿主源码只读挂载就绪：$MOUNT_ROOT"
        return
    fi
    warn "容器 $CONTAINER 缺少源码挂载（旧容器）→ 重建以启用挂载"
    warn "注意：会丢弃容器内构建缓存，下次构建需全量编译（约 11 分钟）"
    "$DOCKER" rm -f "$CONTAINER" >/dev/null 2>&1 || die "无法删除旧容器 $CONTAINER"
    ensure_container
    dx "ls -d $probe >/dev/null 2>&1" \
        || die "源码挂载未就绪，请检查 Docker Desktop 的 D 盘文件共享设置"
    log "宿主源码只读挂载就绪：$MOUNT_ROOT"
}

# ----------------------------- 同步源码到容器 --------------------------------
sync_sources() {
    log "从只读挂载点同步源码到容器工作副本 $SRC_ROOT（容器内本地拷贝）"
    dx "mkdir -p $SRC_ROOT"
    # 用 tar 排除 .git 和 Windows 构建目录（Qt 工程这两项约占 800MB），只传构建真正需要的文件
    # 龙芯版 OpenCV/ONNX 就位（真机编译回传到 3rd）时自动包含算法源码并同步
    # 对应 3rd 子目录，FAPAlgo 随 SDK 一起编译；否则保持旧行为：排除算法源码
    # （ALGO_SOURCES 为空，CMake 自动跳过 FAPAlgo 目标）。
    local algo_excludes=""
    local third_subs="libusb-1.0.27 libuvc0.7 lzma"
    if dx "test -f $MOUNT_ROOT/3rd/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so"; then
        log "检测到龙芯版 OpenCV/ONNX → 包含算法源码（将编译 FAPAlgo）"
        third_subs="$third_subs libOpenCV460/include libOpenCV460/lib/Linux/loongarch64 onnxruntime-1.25.1/include onnxruntime-1.25.1/lib/Linux/loongarch64"
    else
        warn "未检测到龙芯版 OpenCV/ONNX（3rd/.../loongarch64/libopencv_world.so 缺失）→ 排除算法源码，FAPAlgo 跳过"
        algo_excludes="--exclude=./libAI/src --exclude=./libAI/ocv46 --exclude=./libTraditional/src"
    fi
    for name in oxiscansdk oxiscansdk_qt; do
        EXCLUDES="--exclude=./.git --exclude=./cmake-build-* $algo_excludes"
        dx "rm -rf $SRC_ROOT/$name && mkdir -p $SRC_ROOT/$name && tar -C $MOUNT_ROOT/$name $EXCLUDES -cf - . | tar -C $SRC_ROOT/$name -xf -"
    done
    # 3rd 只拷贝构建需要的子目录（含龙芯预编译库；启用算法时补 OpenCV/ONNX 龙芯库）
    for sub in $third_subs; do
        dx "rm -rf $SRC_ROOT/3rd/$sub && mkdir -p $SRC_ROOT/3rd/$sub && cp -a $MOUNT_ROOT/3rd/$sub/. $SRC_ROOT/3rd/$sub/"
    done
    dx "ls $SRC_ROOT/oxiscansdk/CMakeLists.txt $SRC_ROOT/oxiscansdk_qt/CMakeLists.txt >/dev/null 2>&1" \
        || die "源码同步失败"
    "$DOCKER" cp "$(to_win "$TEMPLATE")" "$CONTAINER:$SRC_ROOT/CMakeLists.qt.loong.template" \
        || die "模板拷贝失败"
}

# ---------------------------- 回传产物到宿主 ---------------------------------
deploy_artifacts() {
    # 直接从容器分发到各目标目录，不落地临时目录（避免安全策略拦截 rm -rf）
    # GSER 打包目录已正名为 simpleQT；龙芯“构建产物”回传包根 loongarch64_build
    # （与 win_X64Demo 同级），“库”回传 simpleQT/shared|static/Linux/loongarch64。
    # 源码树 HOST_QT 那两处始终是构建落点，保持不变。
    local exe_dirs=(
        "$HOST_QT/loongarch64_build"
        "$PKG_DIR/loongarch64_build"
    )
    local so_dirs=(
        "$HOST_QT/loongarch64_build"
        "$HOST_QT/shared/Linux/loongarch64"
        "$PKG_DIR/loongarch64_build"
        "$PKG_DIR/simpleQT/shared/Linux/loongarch64"
    )
    local src_exe="$SRC_ROOT/build-loongarch64/qt/GSerQT_loongarch64"
    local src_demo="$SRC_ROOT/build-loongarch64/qt/GSerDemo_loongarch64"
    local src_so="$SRC_ROOT/oxiscansdk_qt/shared/Linux/loongarch64"

    log "从容器分发产物到宿主目录"
    local d f
    for d in "${exe_dirs[@]}"; do
        mkdir -p "$d"
        "$DOCKER" cp "$CONTAINER:$src_exe" "$(to_win "$d")/GSerQT_loongarch64" >/dev/null \
            || die "回传失败：$src_exe → $d"
    done
    # GSerDemo 别名同样回传到所有 exe 目录（含发布包，避免包内 demo 停留在旧版）
    for d in "${exe_dirs[@]}"; do
        mkdir -p "$d"
        "$DOCKER" cp "$CONTAINER:$src_demo" "$(to_win "$d")/GSerDemo_loongarch64" >/dev/null \
            || die "回传失败：$src_demo → $d"
    done

    for d in "${so_dirs[@]}"; do
        mkdir -p "$d"
        for f in libFAP.so libusb1.0.so libuvc0.7.so; do
            "$DOCKER" cp "$CONTAINER:$src_so/$f" "$(to_win "$d")/$f" >/dev/null \
                || die "回传失败：$src_so/$f → $d"
        done
    done

    # 可选：算法库 libFAPAlgo.so 及其 OpenCV/ONNX 运行期依赖（启用算法时存在；
    # 未启用时容器里没有这些文件，自动跳过，不中断整包）。
    local optional_so=(libFAPAlgo.so
        libopencv_world.so libopencv_world.so.4.6 libopencv_world.so.4.6.0
        libonnxruntime.so libonnxruntime.so.1 libonnxruntime.so.1.25.1
        libonnxruntime_providers_shared.so)
    local present=""
    local f2
    for f2 in "${optional_so[@]}"; do
        if dx "test -f $src_so/$f2"; then present="$present $f2"; fi
    done
    if [ -n "$present" ]; then
        log "算法启用：额外回传$present"
        for d in "${so_dirs[@]}"; do
            mkdir -p "$d"
            for f2 in $present; do
                "$DOCKER" cp "$CONTAINER:$src_so/$f2" "$(to_win "$d")/$f2" >/dev/null \
                    || die "回传失败：$src_so/$f2 → $d"
            done
        done
    else
        log "算法未启用（容器内无 libFAPAlgo.so），跳过 OpenCV/ONNX 依赖回传"
    fi

    log "回传完成，md5（仓库 loongarch64_build）："
    (cd "$HOST_QT/loongarch64_build" && md5sum GSerQT_loongarch64 libFAP.so libusb1.0.so libuvc0.7.so)
}

# ------------------------------- 主流程 -------------------------------------
precheck
ensure_container
check_mounts
precheck_container_tools

if [ "$CHECK_ONLY" -eq 1 ]; then
    log "预检完成（--check：环境齐备，不构建、不回传）"
    exit 0
fi

if [ "$DEPLOY_ONLY" -eq 1 ]; then
    deploy_artifacts
    log "完成（仅回传）"
    exit 0
fi

if [ "$DO_SYNC" -eq 1 ]; then
    sync_sources
else
    log "跳过源码同步（--no-sync）"
fi

if [ "$SYNC_ONLY" -eq 1 ]; then
    log "源码同步完成（--sync-only：不构建、不回传）"
    exit 0
fi

log "执行容器内构建（日志：$LOG_FILE）"
# 内部脚本通过 stdin 传入，不在宿主/仓库留下临时脚本
MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' \
    "$DOCKER" exec -i \
        -e "SRC_ROOT=$SRC_ROOT" \
        -e "JOBS=$JOBS" \
        -e "BUILD_TYPE=$BUILD_TYPE" \
        -e "QT_PREFIX=$QT_PREFIX" \
        -e "CLEAN=$CLEAN" \
        -e "ARCH_TAG=$ARCH_TAG" \
        "$CONTAINER" bash -s <<'INNER' 2>&1 | tee "$LOG_FILE"
#!/usr/bin/env bash
set -Eeuo pipefail
log()  { printf '\n\033[1;32m[%s]\033[0m %s\n' "$(date +%H:%M:%S)" "$*"; }
warn() { printf '\033[1;33m[WARN]\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31m[ERROR]\033[0m %s\n' "$*" >&2; exit 1; }

SRC_ROOT="${SRC_ROOT:-/work/dsrc}"
ARCH_TAG="${ARCH_TAG:-loongarch64}"
JOBS="${JOBS:-1}"
BUILD_TYPE="${BUILD_TYPE:-Release}"
QT_PREFIX="${QT_PREFIX:-/usr/lib64/cmake/Qt5}"
CLEAN="${CLEAN:-0}"
SDK_DIR="$SRC_ROOT/oxiscansdk"
QT_PROJ="$SRC_ROOT/oxiscansdk_qt"
THIRD="$SRC_ROOT/3rd"
BUILD_ROOT="$SRC_ROOT/build-loongarch64"
SDK_BUILD="$BUILD_ROOT/sdk"
QT_BUILD="$BUILD_ROOT/qt"
LIB_DEST="$QT_PROJ/shared/Linux/loongarch64"

log "预检（$(uname -m)）"
command -v cmake >/dev/null || die "缺少 cmake"
command -v make  >/dev/null || die "缺少 make"
for d in "$SDK_DIR" "$QT_PROJ" "$THIRD/lzma" "$THIRD/libusb-1.0.27" "$THIRD/libuvc0.7"; do
    [ -d "$d" ] || die "缺少目录：$d"
done
USB_SO="$THIRD/libusb-1.0.27/lib/Linux/$ARCH_TAG/libusb1.0.so"
UVC_SO="$THIRD/libuvc0.7/lib/Linux/$ARCH_TAG/libuvc0.7.so"
[ -f "$USB_SO" ] || die "缺少预编译库：$USB_SO"
[ -f "$UVC_SO" ] || die "缺少预编译库：$UVC_SO"
readelf -h "$USB_SO" | grep -qi 'loongarch' || die "$USB_SO 不是 LoongArch ELF"
readelf -h "$UVC_SO" | grep -qi 'loongarch' || die "$UVC_SO 不是 LoongArch ELF"
log "预编译库已确认是 LoongArch ELF"

# CMake 在 Linux 上会把 Arch 探测成 x64（即使注入 CMAKE_SYSTEM_PROCESSOR），
# 所以把 loongarch64 库同时放到容器内 3rd 的 x64 目录（只改容器副本，不动 D 盘）。
cp -f "$USB_SO" "$THIRD/libusb-1.0.27/lib/Linux/x64/libusb1.0.so"
cp -f "$UVC_SO" "$THIRD/libuvc0.7/lib/Linux/x64/libuvc0.7.so"
# OpenCV/ONNX 龙芯库同样补到 x64 目录（Arch 探测可能落回 x64，与 libusb/libuvc
# 同样的兜底）；真机库未回传（算法未启用）时自动跳过。
for _f in "$THIRD"/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so* \
          "$THIRD"/onnxruntime-1.25.1/lib/Linux/loongarch64/libonnxruntime*.so*; do
    [ -f "$_f" ] || continue
    _xd="$(dirname "$_f" | sed 's|/loongarch64/|/x64/|')"
    mkdir -p "$_xd"
    cp -f "$_f" "$_xd/"
done

# SDK system.cmake 的 loongarch64 映射（幂等）
if ! grep -q 'loongarch64' "$SDK_DIR/system.cmake"; then
    grep -q 'set(Arch "aarch64")' "$SDK_DIR/system.cmake" \
        || die "system.cmake 结构已变，找不到 aarch64 分支"
    log "补回 system.cmake 的 loongarch64 映射"
    sed -i '/set(Arch "aarch64")/a\
    elseif(CMAKE_SYSTEM_PROCESSOR MATCHES "^(loongarch64|loongarch)$")\
        set(Arch "loongarch64")' "$SDK_DIR/system.cmake"
fi
grep -q 'loongarch64' "$SDK_DIR/system.cmake" || die "system.cmake 补丁失败"

# 容器副本只服务龙芯构建：把 aiVer 固定为 1.25.1。这样无论 Arch 探测落在
# loongarch64 还是兜底 x64，ONNX 路径都指向 onnxruntime-1.25.1（真机库）。
if ! grep -q 'set(aiVer "1.25.1")' "$SDK_DIR/system.cmake"; then
    sed -i 's/^set(aiVer "1.12.1")/set(aiVer "1.25.1")/' "$SDK_DIR/system.cmake"
fi
grep -q 'set(aiVer "1.25.1")' "$SDK_DIR/system.cmake" || die "aiVer 补丁失败"

# 龙芯镜像里没有龙芯版 OpenCV/ONNX，同步时已排除算法源码；
# 把「没有算法源码就 FATAL」改成提示，让 FAP 本体正常编译（与旧龙芯产物一致）。
if grep -q 'no sources found under' "$SDK_DIR/CMakeLists.txt"; then
    sed -i 's/message(FATAL_ERROR "no sources found under ${PARENT_DIR}\/libAI\/src")/message(STATUS "loongarch64: FAPAlgo skipped (no OpenCV\/ONNX for loongarch)")/' "$SDK_DIR/CMakeLists.txt"
fi
grep -q 'no sources found under' "$SDK_DIR/CMakeLists.txt" && die "CMakeLists FATAL 补丁失败"


# 只在内容不同时覆盖：保持时间戳稳定，避免增量构建被无谓触发。
# 注意：麒麟精简镜像里没有 cmp / chmod --reference，改用 md5sum 比较内容。
same_content() {
    [ -f "$2" ] || return 1
    [ "$(md5sum "$1" | awk '{print $1}')" = "$(md5sum "$2" | awk '{print $1}')" ]
}
install_if_changed() {
    local src="$1" dst="$2" tmp
    if same_content "$src" "$dst"; then return; fi
    tmp="$(mktemp "${dst}.XXXXXX")"
    cp -f "$src" "$tmp"
    chmod 644 "$tmp" 2>/dev/null || true
    mv -f "$tmp" "$dst"
}
mkdir -p "$QT_PROJ/generated"
log "对齐 Qt CMakeLists 模板 / 生成 moc、rcc"
install_if_changed "$SRC_ROOT/CMakeLists.qt.loong.template" "$QT_PROJ/CMakeLists.txt"

for cls in MainWindow DevicePanel DeviceImageWidget DeviceWatcher TitleBar; do
    [ -f "$QT_PROJ/include/$cls.h" ] || die "缺少头文件 include/$cls.h"
    tmp_moc="$(mktemp "$QT_PROJ/generated/moc_${cls}.XXXXXX")"
    /usr/lib64/qt5/bin/moc.real -I"$QT_PROJ/include" "$QT_PROJ/include/$cls.h" -o "$tmp_moc"
    install_if_changed "$tmp_moc" "$QT_PROJ/generated/moc_$cls.cpp"
    rm -f "$tmp_moc"
done

# 内置字体约 20MB，rcc 生成的 qrc_app.cpp 会膨胀到 100MB/130 万行，
# QEMU 模拟编译必然 OOM/超时。字体总量 > 4MB 时剔除字体条目、保留小资源
# （gser.ico、check@2x/@3x.png）；字体在 Theme 里有系统字体兜底。
QRC_IN="$QT_PROJ/res/app.qrc"
QRC_FONT_BYTES="$(find "$QT_PROJ/res/fonts" -type f \( -name '*.ttf' -o -name '*.otf' \) -printf '%s\n' 2>/dev/null | awk '{s+=$1} END {print s+0}')"
if [ "$QRC_FONT_BYTES" -gt 4194304 ]; then
    log "内置字体 $((QRC_FONT_BYTES / 1048576)) MB 过大，生成剔除字体的精简 qrc（走系统字体兜底）"
    # 精简 qrc 必须仍放在 res/ 下（qrc 内路径相对自身所在目录）
    tmp_qrc="$(mktemp "$QT_PROJ/res/app_lite.XXXXXX.qrc")"
    grep -v 'fonts/' "$QRC_IN" > "$tmp_qrc"
    install_if_changed "$tmp_qrc" "$QT_PROJ/res/app_lite.qrc"
    rm -f "$tmp_qrc"
    QRC_IN="$QT_PROJ/res/app_lite.qrc"
else
    log "内置字体 $((QRC_FONT_BYTES / 1024)) KB，在阈值内，完整打包进 qrc"
fi
tmp_rcc="$(mktemp "$QT_PROJ/generated/qrc_app.XXXXXX.cpp")"
/usr/lib64/qt5/bin/rcc.real "$QRC_IN" -o "$tmp_rcc"
install_if_changed "$tmp_rcc" "$QT_PROJ/generated/qrc_app.cpp"
rm -f "$tmp_rcc"
ls -l "$QT_PROJ/generated/qrc_app.cpp"

if [ "$CLEAN" = "1" ]; then
    log "--clean：清空构建目录 $BUILD_ROOT"
    rm -rf "$BUILD_ROOT"
fi
mkdir -p "$BUILD_ROOT" "$LIB_DEST"

# QEMU loongarch64 用户态模拟下 sigaction() 恒返回 EINVAL，CMake 的编译器探测
# / ABI 探测 / FindThreads 的 try_compile 全部跑不通。预置这些缓存变量跳过探测；
# 编译与链接仍走容器里的 gcc/gmake（直接执行正常）。
CMAKE_QEMU_FORCE=(
    -DCMAKE_C_COMPILER_FORCED=1 -DCMAKE_CXX_COMPILER_FORCED=1
    -DCMAKE_C_COMPILER_ID=GNU -DCMAKE_CXX_COMPILER_ID=GNU
    -DCMAKE_C_COMPILER_VERSION=8.3.0 -DCMAKE_CXX_COMPILER_VERSION=8.3.0
    -DCMAKE_C_COMPILER_ABI=ELF -DCMAKE_CXX_COMPILER_ABI=ELF
    -DCMAKE_C_SIZEOF_DATA_PTR=8 -DCMAKE_CXX_SIZEOF_DATA_PTR=8
    -DTHREADS_FOUND=TRUE -DCMAKE_HAVE_LIBC_PTHREAD=TRUE -DCMAKE_HAVE_PTHREAD_H=TRUE
    -DCMAKE_USE_PTHREADS_INIT=TRUE -DCMAKE_THREAD_LIBS_INIT=-lpthread
)
# 特性表注入文件（CMAKE_PROJECT_INCLUDE 在 project() 后加载）
QEMU_FEATURES_FILE="$SRC_ROOT/qemu_cxx_features.cmake"
cat > "$QEMU_FEATURES_FILE" <<'QEMU_FEATURES_EOF'
# QEMU loongarch64 下 CMake 的 try_compile 探测全部失效（sigaction EINVAL），
# FORCED 模式不会加载 GNU 编译器模块，特性表为空会导致 Qt 工程 generate 失败。
# 由 CMAKE_PROJECT_INCLUDE 在 project() 之后注入 GNU 8.3 支持的特性集。
set(CMAKE_CXX_COMPILE_FEATURES cxx_std_98 cxx_std_11 cxx_std_14 cxx_std_17 cxx_aggregate_default_initializers cxx_alias_templates cxx_alignas cxx_alignof cxx_attribute_deprecated cxx_attributes cxx_auto_type cxx_binary_literals cxx_constexpr cxx_contextual_conversions cxx_decltype cxx_decltype_auto cxx_decltype_incomplete_return_types cxx_default_function_template_args cxx_defaulted_functions cxx_defaulted_move_initializers cxx_delegating_constructors cxx_deleted_functions cxx_digit_separators cxx_enum_forward_declarations cxx_explicit_conversions cxx_extended_friend_declarations cxx_extern_templates cxx_final cxx_func_identifier cxx_generalized_initializers cxx_generic_lambdas cxx_inheriting_constructors cxx_inline_namespaces cxx_lambda_init_captures cxx_lambdas cxx_local_type_template_args cxx_long_long_type cxx_noexcept cxx_nonstatic_member_init cxx_nullptr cxx_override cxx_range_for cxx_raw_string_literals cxx_reference_qualified_functions cxx_relaxed_constexpr cxx_return_type_deduction cxx_right_angle_brackets cxx_rvalue_references cxx_sizeof_member cxx_static_assert cxx_strong_enums cxx_template_template_parameters cxx_thread_local cxx_trailing_return_types cxx_unicode_literals cxx_uniform_initialization cxx_unrestricted_unions cxx_user_literals cxx_variadic_macros cxx_variadic_templates)
set(CMAKE_CXX98_COMPILE_FEATURES cxx_std_98)
set(CMAKE_CXX11_COMPILE_FEATURES cxx_std_11 cxx_alias_templates cxx_auto_type cxx_constexpr cxx_decltype cxx_deleted_functions cxx_extern_templates cxx_final cxx_lambdas cxx_noexcept cxx_nullptr cxx_override cxx_range_for cxx_raw_string_literals cxx_right_angle_brackets cxx_rvalue_references cxx_static_assert cxx_strong_enums cxx_trailing_return_types cxx_uniform_initialization cxx_variadic_templates cxx_variadic_macros)
set(CMAKE_CXX14_COMPILE_FEATURES cxx_std_14 cxx_binary_literals cxx_decltype_auto cxx_digit_separators cxx_generic_lambdas cxx_relaxed_constexpr cxx_return_type_deduction)
set(CMAKE_CXX17_COMPILE_FEATURES cxx_std_17)
QEMU_FEATURES_EOF


# QEMU loongarch64 下 cmake -E cmake_link_script 链接完成后不退出（内核信号限制）。
# 安装包装器：该子命令直接展开 link.txt 用 shell 执行，其余参数转发给真实 cmake。
# 幂等：已是 bash 包装器（首行 #!/bin/bash）则跳过。
if [ ! -f /usr/bin/cmake.real ]; then
    cp /usr/bin/cmake /usr/bin/cmake.real
    cat > /usr/bin/cmake <<'CMAKE_WRAP_EOF'
#!/bin/bash
if [ "$1" = "-E" ] && [ "$2" = "cmake_link_script" ]; then
    script=""
    shift 2
    for a in "$@"; do
        case "$a" in
            --verbose=*) ;;
            *) [ -z "$script" ] && script="$a" ;;
        esac
    done
    if [ -n "$script" ] && [ -f "$script" ]; then
        exec /bin/bash -c "$(cat "$script")"
    fi
fi
exec /usr/bin/cmake.real "$@"
CMAKE_WRAP_EOF
    chmod +x /usr/bin/cmake
    log "已安装 cmake 包装器（cmake_link_script 直连规避）"
fi

log "1/3 编译 SDK: libFAP.so"
cmake -S "$SDK_DIR" -B "$SDK_BUILD" -G "Unix Makefiles" \
    -DCMAKE_BUILD_TYPE="$BUILD_TYPE" \
    -DCMAKE_SYSTEM_PROCESSOR="$ARCH_TAG" \
    -DTHIRD_PARTY_DIR="$THIRD" \
    -DEXPORT=ON -DUSE_LZMA=ON -DBUILD_STATIC_LIBS=OFF \
    "${CMAKE_QEMU_FORCE[@]}" -DCMAKE_PROJECT_INCLUDE="$QEMU_FEATURES_FILE"
make -C "$SDK_BUILD" -j"$JOBS"
FAP_SO="$SDK_BUILD/libFAP.so"
[ -f "$FAP_SO" ] || die "未生成 $FAP_SO"

log "2/3 输出运行库到 $LIB_DEST"
install_if_changed "$FAP_SO" "$LIB_DEST/libFAP.so"
install_if_changed "$USB_SO" "$LIB_DEST/libusb1.0.so"
install_if_changed "$UVC_SO" "$LIB_DEST/libuvc0.7.so"
# 算法库及其 OpenCV/ONNX 运行期依赖一起部署（真机库就位时 FAPAlgo 产出到
# $SDK_BUILD；未启用时这些文件不存在，自动跳过）。
for _extra in \
    "$SDK_BUILD/libFAPAlgo.so" \
    "$THIRD"/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so* \
    "$THIRD"/onnxruntime-1.25.1/lib/Linux/loongarch64/libonnxruntime*.so*; do
    [ -f "$_extra" ] || continue
    install_if_changed "$_extra" "$LIB_DEST/$(basename "$_extra")"
done
for h in OXiScan_def.h OXiScan_err.h; do
    [ -f "$SDK_DIR/base/include/$h" ] && install_if_changed "$SDK_DIR/base/include/$h" "$QT_PROJ/include/$h"
done
[ -f "$SDK_DIR/base/export/OXiScan_Api.h" ] \
    && install_if_changed "$SDK_DIR/base/export/OXiScan_Api.h" "$QT_PROJ/include/OXiScan_Api.h"
ls -l "$LIB_DEST"

log "3/3 编译 Qt demo: oxiscansdk_qt"
cmake -S "$QT_PROJ" -B "$QT_BUILD" -G "Unix Makefiles" \
    -DCMAKE_BUILD_TYPE="$BUILD_TYPE" \
    -DCMAKE_SYSTEM_PROCESSOR="$ARCH_TAG" \
    -DCMAKE_PREFIX_PATH="$QT_PREFIX" \
    -DQT_DIR="$QT_PREFIX" -DQt5_DIR="$QT_PREFIX" \
    "${CMAKE_QEMU_FORCE[@]}" -DCMAKE_PROJECT_INCLUDE="$QEMU_FEATURES_FILE"
make -C "$QT_BUILD" -j"$JOBS"

EXE=""
for n in GSerQT_${ARCH_TAG} GSerDemo_${ARCH_TAG} GSerQT GSerDemo; do
    [ -f "$QT_BUILD/$n" ] && { EXE="$QT_BUILD/$n"; break; }
done
[ -n "$EXE" ] || EXE="$(find "$QT_BUILD" -maxdepth 1 -type f -perm -u+x -name 'GSer*' | head -n1)"
[ -n "$EXE" ] || die "未找到 Qt 可执行文件，检查 $QT_BUILD"
install_if_changed "$EXE" "$QT_BUILD/GSerDemo_$ARCH_TAG"

log "校验产物"
readelf -h "$QT_BUILD/GSerDemo_$ARCH_TAG" | grep -E 'Class|Machine'
readelf -h "$LIB_DEST/libFAP.so" | grep -E 'Class|Machine'
echo "--- ldd (FAP/usb/uvc) ---"
ldd "$QT_BUILD/GSerDemo_$ARCH_TAG" 2>/dev/null | grep -E 'libFAP|libusb|libuvc|not found' || true
echo "--- md5 ---"
md5sum "$QT_BUILD/GSerQT_$ARCH_TAG" "$LIB_DEST/libFAP.so" || true

cat <<EOF

==================== 容器内构建完成 ====================
Qt exe   : $QT_BUILD/GSerDemo_$ARCH_TAG
SDK 库   : $LIB_DEST/libFAP.so
预编译库 : $LIB_DEST/libusb1.0.so / libuvc0.7.so
=======================================================
EOF
INNER

if [ "$DO_DEPLOY" -eq 1 ]; then
    deploy_artifacts
else
    log "跳过产物回传（--no-deploy）"
fi

log "全部完成"
