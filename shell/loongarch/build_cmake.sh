#!/bin/bash
# ============================================================
#  CMake 3.28.3 一键构建脚本 (LoongArch / Kylin V10 SP1 优化版)
#  针对 GCC 8.3 + glibc 2.28 + LASX strlen 崩溃问题做了处理
# ============================================================

set -e

# -------------------- 配置区（可按需修改） --------------------
CMAKE_VERSION="3.28.3"
SOURCE_DIR="$(pwd)/cmake-${CMAKE_VERSION}"          # 源码目录
BUILD_DIR="$(pwd)/cmake-build"                      # 构建目录
INSTALL_PREFIX="/usr/local/cmake"                   # 安装路径
JOBS=$(nproc)                                       # 并行数，可改成 2 或 4
# -------------------------------------------------------------

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

echo -e "${GREEN}===== CMake ${CMAKE_VERSION} 一键构建开始 =====${NC}"
echo "源码目录   : $SOURCE_DIR"
echo "构建目录   : $BUILD_DIR"
echo "安装路径   : $INSTALL_PREFIX"
echo "并行任务数 : $JOBS"
echo

# 1. 检查源码是否存在
if [ ! -d "$SOURCE_DIR" ]; then
    echo -e "${RED}错误：找不到源码目录 $SOURCE_DIR${NC}"
    echo "请先把 cmake-${CMAKE_VERSION} 解压到当前目录，或修改脚本中的 SOURCE_DIR"
    exit 1
fi

# 2. 关键旧的构建目录（可选，安全起见先备份）
if [ -d "$BUILD_DIR" ]; then
    echo -e "${YELLOW}检测到旧构建目录，正在清理...${NC}"
    rm -rf "$BUILD_DIR"
fi
mkdir -p "$BUILD_DIR"
cd "$BUILD_DIR"

# 3. 关键 LASX（解决 strlen-lasx.S 段错误的关键）
export GLIBC_TUNABLES=glibc.cpu.hwcaps=-LASX,-LSX
echo -e "${GREEN}已设置 GLIBC_TUNABLES 禁用 LASX/LSX${NC}"

# 4. 优先使用系统 CMake（推荐，避开 bootstrap）
if command -v cmake >/dev/null 2>&1; then
    SYS_CMAKE=$(cmake --version | head -n1)
    echo -e "${GREEN}检测到系统 CMake: $SYS_CMAKE${NC}"
    echo "使用系统 CMake 进行配置（推荐方式）..."

    cmake "$SOURCE_DIR" \
        -DCMAKE_INSTALL_PREFIX="$INSTALL_PREFIX" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_USE_OPENSSL=ON \
        -DBUILD_TESTING=OFF \
        -DCMAKE_CXX_FLAGS="-O2" \
        -DCMAKE_C_FLAGS="-O2"

    echo -e "${GREEN}配置完成，开始编译...${NC}"
    make -j"$JOBS"

    echo -e "${GREEN}编译完成，开始安装...${NC}"
    # 需要 root 权限安装到 /usr/local
    if [ "$(id -u)" -eq 0 ]; then
        make install
    else
        echo -e "${YELLOW}需要管理员权限安装到 $INSTALL_PREFIX${NC}"
        sudo make install
    fi
else
    # 没有系统 CMake 时才走 bootstrap（不推荐，容易崩）
    echo -e "${YELLOW}未检测到系统 CMake，尝试使用 bootstrap（风险较高）...${NC}"
    cd "$SOURCE_DIR"
    ./bootstrap --parallel="$JOBS" --prefix="$INSTALL_PREFIX" 2>&1 | tee bootstrap.log
    make -j"$JOBS"
    if [ "$(id -u)" -eq 0 ]; then
        make install
    else
        sudo make install
    fi
fi

# 5. 验证安装
echo
echo -e "${GREEN}===== 安装完成，验证结果 =====${NC}"
if [ -x "$INSTALL_PREFIX/bin/cmake" ]; then
    echo "新 CMake 路径: $INSTALL_PREFIX/bin/cmake"
    "$INSTALL_PREFIX/bin/cmake" --version
    echo
    echo -e "${GREEN}建议把以下内容加入 ~/.bashrc 或 /etc/profile：${NC}"
    echo "export PATH=$INSTALL_PREFIX/bin:\$PATH"
else
    echo -e "${RED}安装似乎失败，请检查上面的日志${NC}"
    exit 1
fi

echo -e "${GREEN}全部完成！${NC}"