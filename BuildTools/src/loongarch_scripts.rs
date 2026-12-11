//! 龙芯构建：编译期嵌入的脚本内容。
//!
//! 外层 Docker 编排已用 Rust 原生实现（见 loongarch.rs）；这里保留两段
//! 必须在容器内执行的文本：
//!   · INNER_SCRIPT —— 容器内 bash 构建脚本，经 stdin 送进 `docker exec -i bash -s`
//!   · QT_CMAKELISTS_TEMPLATE —— 龙芯 Qt 工程的 CMakeLists 模板，落入容器工作副本
//!
//! 内容从 shell/loongarch/build_loongarch_d.sh 与 CMakeLists.qt.loong.template
//! 逐字提取（INNER_SCRIPT 跳过 heredoc 行尾的 `2>&1 | tee`，只取脚本本体）。
//! 源文件变更后应重新生成此文件。

/// 容器内构建脚本，由 stdin 传入容器，不在宿主留临时文件。
pub const INNER_SCRIPT: &str = r#"#!/usr/bin/env bash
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
EOF"#;

/// 龙芯 Qt CMakeLists 模板，放入容器工作副本后由 INNER_SCRIPT 安装。
pub const QT_CMAKELISTS_TEMPLATE: &str = r#"cmake_minimum_required(VERSION 3.16)

# ============================================================
# GSerDemo —— 原 MFC 工程的 Qt 版本
#
# 与原工程 CMakeLists.txt 的对应关系：
#   project(... LANGUAGES CXX RC)  -> CXX + （仅在 Windows 上）enable_language(RC)
#   MFC/WIN32 可执行               -> Qt Widgets 可执行，控制台子系统
#   PCH (include/pch.h)            -> 去掉（Qt 工程不需要，用 Common.h 显式包含）
#   editbin /SUBSYSTEM:CONSOLE     -> 不写 WIN32 即得控制台子系统
#   /MT 静态 CRT                    -> /MD 动态 CRT（必须与 Qt 预编译库一致）
#   GLOB 源文件                     -> 显式源文件列表（Qt/AUTOMOC 下更稳）
#
# 目标平台：Windows (MSVC x64/x86) 与 Linux (x86_64 / aarch64)
# ============================================================

project(GSerQT VERSION 1.0.0.1 LANGUAGES CXX)

# ------------------------------------------------------------
# 选项 / 全局设置
# ------------------------------------------------------------
# 与原工程同名同义：
#   OFF = 用随工程提供的动态库（shared/<Platform>/<Arch>/）
#   ON  = 用静态库（static/<Platform>/<Arch>/，目录里没有库会直接报错）
option(BUILD_STATIC_LIBS "Build with static third-party libraries" OFF)

# 覆盖工程自带的 SDK 库：填库名（走系统库搜索路径）或绝对路径。
# 留空 = 用 shared/ 里随工程提供的那一份。交叉编译或换厂商版本时可以用它指向外部库。
set(OXI_SDK_LIB "" CACHE STRING "Override the OXiScan SDK library (name or absolute path)")

# 构建后把运行期动态库拷到可执行文件旁边
# （Windows: FAP.dll；Linux: libFAP.so / libusb1.0.so / libuvc0.7.so）
# 关掉它就要自己保证运行时能找到库（LD_LIBRARY_PATH / ldconfig / 手动拷贝）。
option(OXI_DEPLOY_RUNTIME_LIBS "Copy runtime shared libraries next to the executable" ON)

# 仅 Windows + BUILD_STATIC_LIBS=ON 时需要：补一个 Windows 版 libusb。
# static/Win/<arch>/FAP.lib 里的 USBCtrl.obj / USBUtils.obj 引用了 19 个
# libusb_* 符号，厂商静态包里没带。填库名（走搜索路径）或绝对路径。
# 留空则自动在 static/Win/<arch>/ 下找 libusb-1.0.lib / libusb.lib。
set(OXI_LIBUSB_LIB "" CACHE STRING "Windows static build only: path to a Windows libusb-1.0 library")

# QEMU 模拟下 cmake 无法探测编译器特性表，直接加编译选项指定 C++17
add_compile_options(-std=c++17)

if (NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
    set(CMAKE_BUILD_TYPE Release CACHE STRING "" FORCE)
endif ()

# res/app.rc 里的图标/版本信息，只有 Windows 需要
if (WIN32)
    enable_language(RC)
endif ()

# ------------------------------------------------------------
# Qt（Qt5 / Qt6 都能用）
# ------------------------------------------------------------
find_package(QT NAMES Qt6 Qt5 REQUIRED COMPONENTS Widgets)
find_package(Qt${QT_VERSION_MAJOR} REQUIRED COMPONENTS Widgets)

find_package(Threads REQUIRED)

# AUTOMOC 必须在 add_executable 之前打开
set(CMAKE_AUTOMOC OFF) # GSER_MANUAL_MOC
set(CMAKE_AUTORCC OFF) # GSER_MANUAL_MOC   # res/app.qrc
set(CMAKE_AUTOUIC OFF)  # 工程里没有 .ui 文件

message(STATUS "Qt version: ${QT_VERSION} (Qt${QT_VERSION_MAJOR})")

# 麒麟 V10 容器缺 Qt 的传递依赖（libpng16/harfbuzz/icu/GL），链接 Qt5Gui 时报
# undefined reference。这些库由目标机系统提供，链接期允许 shlib 未定义符号即可；
# 产物的 NEEDED 列表与旧版龙芯可执行文件保持一致。
set(CMAKE_EXE_LINKER_FLAGS "${CMAKE_EXE_LINKER_FLAGS} -Wl,--allow-shlib-undefined")

# ------------------------------------------------------------
# 源文件
# ------------------------------------------------------------
set(SOURCES
        src/main.cpp
        src/MainWindow.cpp
        src/DevicePanel.cpp
        src/DeviceImageWidget.cpp
        src/DeviceWatcher.cpp
        src/TitleBar.cpp
        src/Theme.cpp
        src/FUtils.cpp
        generated/moc_MainWindow.cpp
        generated/moc_DevicePanel.cpp
        generated/moc_DeviceImageWidget.cpp
        generated/moc_DeviceWatcher.cpp
        generated/moc_TitleBar.cpp
        generated/qrc_app.cpp)

set(HEADERS
        include/Common.h
        include/MainWindow.h
        include/DevicePanel.h
        include/DeviceImageWidget.h
        include/DeviceWatcher.h
        include/TitleBar.h
        include/Theme.h
        include/FUtils.h
        include/CSafeQueue.h
        include/CSafeImgQueue.h
        include/WorkerThread.h
        include/OXiScan_Api.h
        include/OXiScan_def.h
        include/OXiScan_err.h)

set(RESOURCES
        )

if (WIN32)
    list(APPEND RESOURCES res/app.rc)
endif ()

# ------------------------------------------------------------
# 可执行文件
#
# 这里【故意不写 WIN32】：原工程是 add_executable(... WIN32 ...) + editbin
# /SUBSYSTEM:CONSOLE，目的只是让 printf 日志可见。直接编成控制台子系统效果一样，
# 还省掉 editbin 这一步（启动时会带一个控制台窗口，与迁移前一致）。
# ------------------------------------------------------------
add_executable(${PROJECT_NAME} ${SOURCES} ${HEADERS} ${RESOURCES})

target_include_directories(${PROJECT_NAME} PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}
        ${CMAKE_CURRENT_SOURCE_DIR}/include
        ${CMAKE_CURRENT_SOURCE_DIR}/res)   # res 用于让 RC 编译器找到 gser.ico

# NOMINMAX：windows.h 会把 min/max 定义成宏，把 std::min / std::max 展开成语法错误。
# Common.h 里已经定义过，这里再加一道，防止某些 TU 先碰到 windows.h。
target_compile_definitions(${PROJECT_NAME} PRIVATE
        _CRT_SECURE_NO_WARNINGS
        NOMINMAX)

target_link_libraries(${PROJECT_NAME} PRIVATE
        Qt${QT_VERSION_MAJOR}::Widgets
        Threads::Threads
        pthread)

# ------------------------------------------------------------
# MSVC / Windows
# ------------------------------------------------------------
if (MSVC)
    target_compile_options(${PROJECT_NAME} PRIVATE /utf-8 /W3 /EHsc)
    target_compile_options(${PROJECT_NAME} PRIVATE /Oi /Gy)

    target_link_options(${PROJECT_NAME} PRIVATE /OPT:REF /OPT:ICF)

    # 原工程用的是 /STACK:90000000（x64）—— 采集链路上栈占用较大，保留
    if (CMAKE_SIZEOF_VOID_P EQUAL 8)
        target_link_options(${PROJECT_NAME} PRIVATE /STACK:90000000)
    else ()
        target_link_options(${PROJECT_NAME} PRIVATE /STACK:8388608)
    endif ()

    # --------------------------------------------------------
    # 与 MFC 版唯一必须改的编译选项：CRT。
    # 原工程用 /MT（MultiThreaded）；Qt 官方预编译库是 /MD，
    # 应用必须和 Qt 用同一套 CRT，否则 LNK4098 并且可能堆错乱。
    # MSVC_RUNTIME_LIBRARY 需要 CMP0091（cmake_minimum_required >= 3.15 即是 NEW）。
    # --------------------------------------------------------
    set_property(TARGET ${PROJECT_NAME} PROPERTY MSVC_RUNTIME_LIBRARY
            "$<$<CONFIG:Debug>:MultiThreadedDebugDLL>$<$<NOT:$<CONFIG:Debug>>:MultiThreadedDLL>")

    # --------------------------------------------------------
    # 静态 SDK 库是 /MT 编的（obj 里带着 /DEFAULTLIB:LIBCMT 指令），
    # 而本工程必须跟 Qt 一样用 /MD —— 两种 CRT 混在一个模块里会报
    #   LINK : warning LNK4098: defaultlib 'LIBCMT' conflicts with use of other libs
    # 只警告还算运气好：静态 CRT 与 DLL CRT 各自维护一份堆、errno、FILE 表，
    # 一旦跨 DLL 边界 free() 或传 FILE* 就是未定义行为。
    #
    # 显式把静态 CRT 从默认库里摘掉，所有 CRT 符号都从 msvcr*.dll 解析，
    # 整个进程只有一套 CRT，警告也随之消失。
    # （Release 静态 CRT 叫 LIBCMT，Debug 叫 LIBCMTD）
    # --------------------------------------------------------
    if (BUILD_STATIC_LIBS)
        target_link_options(${PROJECT_NAME} PRIVATE
                "$<$<CONFIG:Debug>:/NODEFAULTLIB:LIBCMTD>"
                "$<$<NOT:$<CONFIG:Debug>>:/NODEFAULTLIB:LIBCMT>"
                # 厂商静态库的 obj 里残留了 __declspec(dllexport)（大概是打包时
                # 忘了取消 OXI_SCAN_IMPLEMENTATION），链接器据此生成一个导入库
                # GSerDemo_x64.lib —— 而 exe 实际导出表是 0 项（被 /OPT:REF 抽空了）。
                # 用 /NOIMPLIB 不生成那个 .lib；.exp 没有对应开关，会留下一个
                # 几百字节的空壳文件，在 build 目录里无害，可以不理会。
                /NOIMPLIB)
    endif ()
endif ()

if (WIN32)
    # 原工程靠 MFC/afx 自动带进来的系统库，Qt 工程要显式链接
    # （RegisterDeviceNotification/GetSystemMenu -> user32，GDI -> gdi32，
    #   Setupapi 与原工程 #pragma comment(lib, "Setupapi.lib") 一致）
    target_link_libraries(${PROJECT_NAME} PRIVATE user32 gdi32 advapi32 setupapi shell32)
endif ()

# ============================================================
# 第三方 SDK（FAP / libFAP）
# ============================================================
# 厂商库按「链接方式 + 平台 + 架构」分层，脚本自动挑：
#
#   ── 动态（BUILD_STATIC_LIBS=OFF，默认）──────────────────────
#   shared/Win/X64         FAP.lib + FAP.dll                        <- Windows 64 位
#   shared/Win/X86         FAP.lib                                  <- Windows 32 位
#   shared/Linux/X64       libFAP.so + libusb1.0.so + libuvc0.7.so  <- x86_64
#   shared/Linux/aarch64   libFAP.so + libusb1.0.so + libuvc0.7.so  <- ARM64
#
#   ── 静态（BUILD_STATIC_LIBS=ON）─────────────────────────────
#   static/Win/X64         FAP.lib                                  <- 无 FAP.dll
#   static/Win/X86         FAP.lib
#   static/Linux/X64       libFAP.a + libusb1.0.so + libuvc0.7.so   <- libFAP 静态
#   static/Linux/aarch64   libFAP.a + libusb1.0.so + libuvc0.7.so
#
# 三件必须知道的事（都是实测出来的，不是猜的）：
#
#   1) Linux 的 libFAP.so / libFAP.a 就是 OXiScan SDK 本体（导出全部
#      OXiScan_* 接口）。它依赖 libusb1.0.so 与 libuvc0.7.so，
#      **静态包里 usb / uvc 依然是 .so**（不是 .a），所以 Linux 静态构建
#      省掉的只是 libFAP 这一个动态库，usb/uvc 仍要随包发布。
#
#   2) Windows 静态库（15 MB，97 个 .obj）里是 DirectShow 相机实现，
#      链接期需要额外补两个系统库：
#        strmiids -> IID_IGraphBuilder / IID_ICaptureGraphBuilder2 等 7 个 IID
#        uuid     -> GUID_NULL
#      动态版的导入库 FAP.lib 自己写清了依赖，不需要这两个。
#
#   3) Windows 静态库还引用 libusb_* 共 19 个符号（固件升级走 WinUSB 那条路）。
#      这些定义在 static/Win/*/ 里没有提供 —— 见 README §6.3 的处理办法。
# ------------------------------------------------------------

# ---- 平台 ----
if (WIN32)
    set(GSER_PLATFORM Win)
elseif (UNIX AND NOT APPLE)
    set(GSER_PLATFORM Linux)
else ()
    message(FATAL_ERROR "只支持 Windows 和 Linux，当前系统：${CMAKE_SYSTEM_NAME}")
endif ()

# ---- 架构 ----
set(GSER_ARCH loongarch64) # GSER_ARCH_FORCED_LOONG
if (WIN32)
    # MSVC 下 CMAKE_SYSTEM_PROCESSOR 恒为 AMD64，用指针宽度判断才准
    if (CMAKE_SIZEOF_VOID_P EQUAL 8)
        set(GSER_ARCH X64)
    else ()
        set(GSER_ARCH X86)
    endif ()
else ()
    set(GSER_MACHINE loongarch64) # GSER_ARCH_FORCED_LOONG
    if (GSER_MACHINE MATCHES "^(x86_64|amd64)$")
        set(GSER_ARCH X64)
    elseif (GSER_MACHINE MATCHES "^(aarch64|arm64)$")
        set(GSER_ARCH aarch64)
    elseif (GSER_MACHINE MATCHES "^(loongarch64|loongarch)$")
        set(GSER_ARCH loongarch64)
    else ()
        message(FATAL_ERROR
                "shared/ 里没有 ${CMAKE_SYSTEM_PROCESSOR} 架构的 SDK 库。"
                "现有：X64(x86_64/amd64)、aarch64(arm64) 与 loongarch64。"
                "新架构请自行把库放到 shared/${GSER_PLATFORM}/<arch>/ 并在此处补一条映射。")
    endif ()
endif ()

# 输出名后缀用小写，保持与原工程一致：GSerDemo_x64 / GSerDemo_x86 / GSerDemo_aarch64
string(TOLOWER "${GSER_ARCH}" GSER_ARCH_TAG)

# ---- 静态 / 动态 ----
if (BUILD_STATIC_LIBS)
    set(GSER_LIB_KIND static)
    # 关键：让 include/OXiScan_Api.h 把 __declspec(dllimport) 退化成普通声明。
    # 不加这个宏，MSVC 会去找 __imp_OXiScan_* ，而静态库里定义的是 OXiScan_*
    # （MSVC 会报 LNK2019 unresolved external symbol __imp_OXiScan_GetDevices），
    # GCC 侧则是 visibility("default") 属性，同理要关掉。
    target_compile_definitions(${PROJECT_NAME} PUBLIC OXi_STATIC_BUILD)
else ()
    set(GSER_LIB_KIND shared)
endif ()

set(GSER_LIB_DIR "${CMAKE_CURRENT_SOURCE_DIR}/${GSER_LIB_KIND}/${GSER_PLATFORM}/${GSER_ARCH}")

if (NOT EXISTS "${GSER_LIB_DIR}")
    message(FATAL_ERROR
            "找不到第三方库目录：${GSER_LIB_DIR}\n"
            "  · 用动态库请保持 -DBUILD_STATIC_LIBS=OFF（默认）；\n"
            "  · 要用静态库请把库放到 static/${GSER_PLATFORM}/${GSER_ARCH}/ 下。")
endif ()

# ---- 三个库列表 ----
#   GSER_SDK_LIBS     : 交给 target_link_libraries（含 SDK 本体与 usb/uvc）
#   GSER_RUNTIME_LIBS : 构建后要拷到 exe 旁边的动态库（静态库不在此列）
#   GSER_EXTRA_LIBS   : 静态库额外需要的系统库（DirectShow GUID / libm 等）
set(GSER_SDK_LIBS "")
set(GSER_RUNTIME_LIBS "")
set(GSER_EXTRA_LIBS "")

if (OXI_SDK_LIB)
    # 外部指定：完全替代工程自带的那一份
    message(STATUS "OXI_SDK_LIB override is set, bundled SDK library will NOT be used")
    set(GSER_SDK_LIBS ${OXI_SDK_LIB})
elseif (WIN32)
    if (NOT EXISTS "${GSER_LIB_DIR}/FAP.lib")
        message(FATAL_ERROR "缺少库：${GSER_LIB_DIR}/FAP.lib")
    endif ()
    list(APPEND GSER_SDK_LIBS "${GSER_LIB_DIR}/FAP.lib")

    if (BUILD_STATIC_LIBS)
        # ----------------------------------------------------
        # 静态 FAP.lib（15 MB / 97 个 .obj）实测缺两类外部符号：
        #
        #  1) DirectShow 的 GUID / IID 共 8 个 —— 补系统库即可：
        #       GUID_NULL                                -> uuid.lib
        #       IID_IBaseFilter / IID_IGraphBuilder /
        #       IID_ICaptureGraphBuilder2 / IID_ICreateDevEnum /
        #       IID_IMediaControl ...                    -> strmiids.lib
        #
        #  2) libusb_* 共 19 个 —— 由 USBCtrl.obj / USBUtils.obj 引用
        #     （设备枚举走 libusb，固件升级另有一条 WinUSB 通路）。
        #     厂商静态包里没有 Windows 版 libusb，必须使用者自己补，见下面。
        # ----------------------------------------------------
        list(APPEND GSER_EXTRA_LIBS strmiids uuid)

        # ---- 补 Windows 版 libusb ----
        # 探测顺序：-DOXI_LIBUSB_LIB= 指定 -> static/Win/<arch>/ 下常见的几个名字
        set(GSER_LIBUSB_LIB "${OXI_LIBUSB_LIB}")
        if (NOT GSER_LIBUSB_LIB)
            foreach (_cand libusb-1.0.lib libusb.lib usb-1.0.lib)
                if (EXISTS "${GSER_LIB_DIR}/${_cand}")
                    set(GSER_LIBUSB_LIB "${GSER_LIB_DIR}/${_cand}")
                    break()
                endif ()
            endforeach ()
        endif ()

        if (GSER_LIBUSB_LIB)
            list(APPEND GSER_EXTRA_LIBS "${GSER_LIBUSB_LIB}")
            message(STATUS "Windows static: libusb -> ${GSER_LIBUSB_LIB}")
            # 如果配的是导入库，运行期还需要 DLL，顺手一起部署
            if (EXISTS "${GSER_LIB_DIR}/libusb-1.0.dll")
                list(APPEND GSER_RUNTIME_LIBS "${GSER_LIB_DIR}/libusb-1.0.dll")
            endif ()
        else ()
            # 宁可在这里停下来，也不要到链接期甩 19 条 LNK2019 让人猜
            message(FATAL_ERROR
                    "Windows 静态构建还缺一个 Windows 版 libusb 库。\n"
                    "  ${GSER_LIB_DIR}/FAP.lib 里的 USBCtrl.obj / USBUtils.obj 引用了 19 个\n"
                    "  libusb_* 符号（libusb_init / libusb_open / libusb_control_transfer ...），\n"
                    "  厂商静态包里没有提供。\n"
                    "\n"
                    "  三种解决办法任选其一：\n"
                    "    1) 把 libusb-1.0.lib 放到 ${GSER_LIB_DIR}/（自动识别）；\n"
                    "    2) configure 时加 -DOXI_LIBUSB_LIB=<绝对路径>；\n"
                    "    3) 改回动态库：-DBUILD_STATIC_LIBS=OFF。\n"
                    "\n"
                    "  libusb 官方 VS 构建（含静态版 libusb-1.0.lib）见\n"
                    "  https://github.com/libusb/libusb/releases —— 注意选与目标架构一致的。")
        endif ()

        # 静态构建没有 FAP.dll 要部署，故意不往 GSER_RUNTIME_LIBS 里放
    else ()
        list(APPEND GSER_RUNTIME_LIBS "${GSER_LIB_DIR}/FAP.dll")
    endif ()
else ()
    # --------------------------------------------------------
    # Linux：SDK 本体 + usb + uvc 三个都要【显式】链接。
    #
    # 动态版：libFAP.so 的 RUNPATH 是 $ORIGIN，靠它能找到同目录的 libusb/uvc；
    # 但 DT_RUNPATH【不会传递】给「依赖的依赖」——libuvc0.7.so 自己 NEEDED
    # libusb1.0.so，而 libuvc 的 RUNPATH 指向编译机上的失效路径，加载器不会
    # 回过头用可执行文件的 $ORIGIN 去找。
    #
    # 把三个库都作为可执行文件的直接依赖后：加载器先按 $ORIGIN 把三个都加载好，
    # libuvc 再用 libusb1.0.so 时直接复用已加载的同名 so，问题消失。
    #
    # 静态版：libFAP.a 里的 7-zip 等是自带的，但 libusb_* / uvc_* 仍要由外部
    # 两个 .so 提供（厂商静态包里就是 .so），所以链接列表其实只换了本体那一个。
    # --------------------------------------------------------
    if (BUILD_STATIC_LIBS)
        set(GSER_SDK_BODY "libFAP.a")
    else ()
        set(GSER_SDK_BODY "libFAP.so")
    endif ()

    # ① SDK 本体放【最前】，单独判定，缺失就直接报错。
    #    不能只看「列表非空」——否则漏了本体、只找到 usb/uvc 时会带着一堆
    #    OXiScan_* 未定义符号拖到链接期才爆。
    #    放最前也是必须的：静态 libFAP.a 里未解析的 libusb_*/uvc_* 要靠后面
    #    的库兜底，而 GNU ld 只向后看，顺序反了就是 undefined reference。
    if (EXISTS "${GSER_LIB_DIR}/${GSER_SDK_BODY}")
        list(APPEND GSER_SDK_LIBS "${GSER_LIB_DIR}/${GSER_SDK_BODY}")
        if (NOT BUILD_STATIC_LIBS)
            list(APPEND GSER_RUNTIME_LIBS "${GSER_LIB_DIR}/${GSER_SDK_BODY}")
        endif ()
    else ()
        message(FATAL_ERROR
                "在 ${GSER_LIB_DIR} 下没找到 ${GSER_SDK_BODY}\n"
                "  · BUILD_STATIC_LIBS=${BUILD_STATIC_LIBS}，"
                "所以找的是 ${GSER_LIB_KIND} 目录；\n"
                "  · 用 ls ${GSER_LIB_DIR} 看一下实际有哪些文件，"
                "也可能是架构目录选错了。")
    endif ()

    # ② usb / uvc：两种模式都是动态库，既要链接也要随包发布。
    #    静态模式下厂商给的也是 .so（不是 .a），别指望这两个被静态进去。
    foreach (_so libusb1.0.so libuvc0.7.so)
        if (EXISTS "${GSER_LIB_DIR}/${_so}")
            list(APPEND GSER_SDK_LIBS "${GSER_LIB_DIR}/${_so}")
            list(APPEND GSER_RUNTIME_LIBS "${GSER_LIB_DIR}/${_so}")
        else ()
            message(STATUS "  ... missing SDK library: ${GSER_LIB_DIR}/${_so}")
        endif ()
    endforeach ()

    if (BUILD_STATIC_LIBS)
        # 静态 libFAP.a 自带了 7-zip/LZMA 等，但数学函数与线程仍要靠系统库：
        #   libm  -> pow / exp / sqrt / sincos / atan2（实测缺）
        #   libdl / librt -> 老 glibc 上 clock_gettime / 动态加载要用
        # （pthread 由上面的 Threads::Threads 提供，不用重复写）
        list(APPEND GSER_EXTRA_LIBS m dl rt)
    endif ()

    # $ORIGIN：运行时优先在可执行文件同目录找 SDK 的 .so，不必设 LD_LIBRARY_PATH。
    # 这里只【追加】BUILD_RPATH，没有用 BUILD_WITH_INSTALL_RPATH —— 保留 CMake
    # 自动加的那一截（指向 Qt 的 lib 目录），否则 Qt 装在非标准前缀时跑不起来。
    set_target_properties(${PROJECT_NAME} PROPERTIES
            BUILD_RPATH "$ORIGIN"
            INSTALL_RPATH "$ORIGIN")
endif ()

# 顺序：SDK 库在前，补充的系统库在后（GNU ld 按顺序解析，系统库放最后才有效）
target_link_libraries(${PROJECT_NAME} PRIVATE ${GSER_SDK_LIBS})
if (GSER_EXTRA_LIBS)
    target_link_libraries(${PROJECT_NAME} PRIVATE ${GSER_EXTRA_LIBS})
endif ()

# ------------------------------------------------------------
# Linux: libudev（可选）
#   找到 libudev 开发包 -> 编入 udev 热插拔后端；找不到 -> 打印提示并退化为轮询
#
# 注意：这里只影响「热插拔后端」。libusb1.0.so 本身 NEEDED libudev.so.1，
# 所以【运行库 libudev.so.1 是硬依赖】，缺了程序根本起不来（见 README §6.1）。
# ------------------------------------------------------------
if (UNIX AND NOT APPLE)
    find_package(PkgConfig QUIET)
    if (PkgConfig_FOUND)
        pkg_check_modules(UDEV QUIET IMPORTED_TARGET libudev)
    endif ()

    if (TARGET PkgConfig::UDEV)
        target_compile_definitions(${PROJECT_NAME} PRIVATE HAVE_LIBUDEV)
        target_link_libraries(${PROJECT_NAME} PRIVATE PkgConfig::UDEV)
        message(STATUS "libudev dev found -> udev device watcher backend enabled")
    else ()
        message(STATUS "libudev dev not found -> device watcher will fall back to polling")
    endif ()
endif ()

# ------------------------------------------------------------
# 输出名：Release 为 GSerDemo_x64 / GSerDemo_aarch64，Debug 为 GSerDemo
# ------------------------------------------------------------
set_target_properties(${PROJECT_NAME} PROPERTIES
        OUTPUT_NAME "${PROJECT_NAME}$<$<NOT:$<CONFIG:Debug>>:_${GSER_ARCH_TAG}>")

# ------------------------------------------------------------
# 运行期依赖：把动态库拷到可执行文件旁边
# ------------------------------------------------------------
if (OXI_DEPLOY_RUNTIME_LIBS)
    foreach (_lib ${GSER_RUNTIME_LIBS})
        if (EXISTS "${_lib}")
            get_filename_component(_libName "${_lib}" NAME)
            add_custom_command(TARGET ${PROJECT_NAME} POST_BUILD
                    COMMAND ${CMAKE_COMMAND} -E copy_if_different
                            "${_lib}" "$<TARGET_FILE_DIR:${PROJECT_NAME}>/${_libName}"
                    COMMENT "Copying ${_libName} next to the executable")
        else ()
            message(STATUS
                    "runtime library missing, not copied: ${_lib}（需要的话自行放到 exe 旁边）")
        endif ()
    endforeach ()
endif ()

if (WIN32 AND TARGET Qt${QT_VERSION_MAJOR}::qmake)
    get_target_property(_qmake_executable Qt${QT_VERSION_MAJOR}::qmake IMPORTED_LOCATION)
    get_filename_component(_qt_bin_dir "${_qmake_executable}" DIRECTORY)
    find_program(WINDEPLOYQT_EXECUTABLE windeployqt HINTS "${_qt_bin_dir}" "${CMAKE_PREFIX_PATH}/bin")

    if (WINDEPLOYQT_EXECUTABLE)
        add_custom_command(TARGET ${PROJECT_NAME} POST_BUILD
                COMMAND "${WINDEPLOYQT_EXECUTABLE}"
                        --no-translations
                        --no-opengl-sw
                        --no-system-d3d-compiler
                        "$<TARGET_FILE:${PROJECT_NAME}>"
                COMMENT "Deploying Qt runtime with windeployqt")
    else ()
        message(STATUS "windeployqt not found; copy the Qt runtime DLLs manually")
    endif ()
endif ()

# ------------------------------------------------------------
# 配置摘要（每次 configure 都打印一遍，方便确认选对了架构和库）
# ------------------------------------------------------------
message(STATUS "")
message(STATUS "==================== GSerDemo configuration ====================")
message(STATUS "  System          : ${CMAKE_SYSTEM_NAME} (${CMAKE_SYSTEM_PROCESSOR}, ${CMAKE_SIZEOF_VOID_P} bytes ptr)")
message(STATUS "  Platform/Arch   : ${GSER_PLATFORM} / ${GSER_ARCH}")

if (BUILD_STATIC_LIBS)
    message(STATUS "  Link mode       : STATIC  (BUILD_STATIC_LIBS=ON, -DOXi_STATIC_BUILD)")
else ()
    message(STATUS "  Link mode       : SHARED  (BUILD_STATIC_LIBS=OFF)")
endif ()

message(STATUS "  SDK library dir : ${GSER_LIB_DIR}")
message(STATUS "  Link libraries  : ${GSER_SDK_LIBS}")

if (GSER_EXTRA_LIBS)
    message(STATUS "  Extra libs      : ${GSER_EXTRA_LIBS}")
else ()
    message(STATUS "  Extra libs      : (none)")
endif ()

if (GSER_RUNTIME_LIBS)
    message(STATUS "  Runtime libs    : ${GSER_RUNTIME_LIBS}")
else ()
    message(STATUS "  Runtime libs    : (none - 全静态链接，无需随包发布 SDK 动态库)")
endif ()

message(STATUS "  Deploy runtime  : ${OXI_DEPLOY_RUNTIME_LIBS}")
message(STATUS "  Qt              : ${QT_VERSION}")
message(STATUS "================================================================")
"#;
