#!/usr/bin/env bash
set -u

NA="无"
FILTER_KIND=""

section() { printf '\n===== %s =====\n' "$1"; }
kv()      { printf '%-10s %s\n' "$1" "$2"; }
have()    { command -v "$1" >/dev/null 2>&1; }

# ---------- 工具函数 ----------

resolve_path() {
    local p=""
    # Windows 下 realpath/readlink 会输出反斜杠路径，保持 PATH 中的原样即可
    case "$(uname -s 2>/dev/null || true)" in
        MINGW*|MSYS*|CYGWIN*) printf '%s' "$1"; return 0 ;;
    esac
    if have realpath; then
        p=$(realpath "$1" 2>/dev/null || true)
    fi
    if [[ -z "$p" ]] && have readlink; then
        p=$(readlink -f "$1" 2>/dev/null || true)
    fi
    [[ -n "$p" ]] || p="$1"
    printf '%s' "$p"
}

BINS=()
SEEN=()

add_bin() {
    local p="$1" base key k
    [[ -n "$p" && -f "$p" && -x "$p" ]] || return 0
    base=${p##*/}

    # 排除 gcc-ar / gcc-ranlib / gcc-nm 之类的辅助程序
    case "$FILTER_KIND" in
        gcc|g++)
            case "$base" in
                *-ar|*-ar-*|*ranlib*|*-nm|*-nm-*|*collect2*) return 0 ;;
            esac
            ;;
        cmake)
            case "$base" in
                cmake-gui*|cpack*|ctest*) return 0 ;;
            esac
            ;;
    esac

    key=$(resolve_path "$p")
    # Windows/Git Bash 下 foo 与 foo.exe 是同一个程序，合并为一项
    case "$(uname -s 2>/dev/null || true)" in
        MINGW*|MSYS*|CYGWIN*)
            if [[ "$key" != *.exe && -e "${key}.exe" ]]; then
                key="${key}.exe"
            fi
            ;;
    esac
    for k in "${SEEN[@]}"; do
        [[ "$k" == "$key" ]] && return 0
    done
    SEEN+=("$key")
    BINS+=("$p")
}

# 收集所有同名/带版本号的可执行文件（PATH 中的全部匹配 + 常见安装目录）
collect_bins() {
    local kind="$1"; shift
    BINS=(); SEEN=(); FILTER_KIND="$kind"

    local -a dirs=()
    IFS=':' read -r -a dirs <<< "${PATH-}"

    local old_nullglob
    old_nullglob=$(shopt -p nullglob)
    shopt -s nullglob

    local d n p
    for n in "$@"; do
        for d in "${dirs[@]}"; do
            [[ -n "$d" ]] || d="."
            add_bin "$d/$n"
            add_bin "$d/$n.exe"
        done
    done

    case "$kind" in
        gcc)
            for d in "${dirs[@]}"; do
                for p in "$d"/gcc-* "$d"/*-gcc "$d"/*-gcc-*; do add_bin "$p"; done
            done
            ;;
        g++)
            for d in "${dirs[@]}"; do
                for p in "$d"/g++-* "$d"/*-g++ "$d"/*-g++-*; do add_bin "$p"; done
            done
            ;;
        cmake)
            for d in "${dirs[@]}"; do
                for p in "$d"/cmake "$d"/cmake3 "$d"/cmake.exe "$d"/cmake3.exe; do add_bin "$p"; done
            done
            ;;
        qt)
            for d in "${dirs[@]}"; do
                for p in "$d"/qmake*; do add_bin "$p"; done
            done
            for p in \
                /usr/lib/qt*/bin/qmake \
                /usr/lib/x86_64-linux-gnu/qt*/bin/qmake \
                /opt/Qt/*/*/bin/qmake* \
                "$HOME/Qt"/*/*/bin/qmake* \
                /c/Qt/*/*/bin/qmake* \
                /c/Qt/*/*/bin/qmake.exe
            do
                add_bin "$p"
            done
            ;;
    esac

    eval "$old_nullglob"
}

version_of() {
    local kind="$1" bin="$2" out=""
    case "$kind" in
        gcc|g++|cmake)
            out=$("$bin" --version 2>/dev/null | head -n 1 | tr -d '\r')
            ;;
        qt)
            out=$("$bin" -query QT_VERSION 2>/dev/null | head -n 1 | tr -d '\r')
            if [[ -z "$out" ]]; then
                out=$("$bin" -v 2>&1 | tr '\n' ' ' | tr -d '\r' | sed 's/  */ /g')
            fi
            ;;
    esac
    [[ -n "$out" ]] || out="$NA"
    printf '%s' "$out"
}

report_versions() {
    local kind="$1" i=1 b v
    if (( ${#BINS[@]} == 0 )); then
        kv "版本" "$NA"
        return
    fi
    for b in "${BINS[@]}"; do
        printf '[%d] %s\n' "$i" "$b"
        v=$(version_of "$kind" "$b")
        printf '    版本: %s\n' "$v"
        i=$((i + 1))
    done
}

get_glibc_version() {
    # Windows/Git Bash 的 ldd 来自 cygwin，并不是 glibc，直接视为无
    [[ "$(uname -s 2>/dev/null || true)" == "Linux" ]] || { printf '%s' "$NA"; return 0; }

    if have ldd; then
        local line ver
        line=$(ldd --version 2>/dev/null | head -n 1)
        ver=$(printf '%s' "$line" | awk '{print $NF}')
        if [[ "$line" == *libc* && -n "$ver" && "$ver" != *[!0-9.]* ]]; then
            printf '%s' "$ver"
            return 0
        fi
    fi
    if have getconf; then
        local conf_ver
        conf_ver=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{print $2}')
        if [[ -n "$conf_ver" ]]; then
            printf '%s' "$conf_ver"
            return 0
        fi
    fi
    for libc in \
        /lib/x86_64-linux-gnu/libc.so.6 \
        /lib/aarch64-linux-gnu/libc.so.6 \
        /lib64/libc.so.6 \
        /lib/libc.so.6
    do
        if [[ -x "$libc" ]]; then
            local v
            v=$("$libc" 2>/dev/null | head -n 1 | sed -n 's/.*release version \([^,]*\).*/\1/p')
            if [[ -n "$v" ]]; then
                printf '%s' "$v"
                return 0
            fi
        fi
    done
    printf '%s' "$NA"
}

# ---------- 系统信息 ----------

print_system() {
    section "系统信息"
    local uname_s uname_r uname_m pretty=""
    uname_s=$(uname -s 2>/dev/null || printf '%s' "$NA")
    uname_r=$(uname -r 2>/dev/null || printf '%s' "$NA")
    uname_m=$(uname -m 2>/dev/null || printf '%s' "$NA")

    case "$uname_s" in
        MINGW*|MSYS*|CYGWIN*)
            if have powershell.exe; then
                pretty=$(powershell.exe -NoProfile -Command "(Get-CimInstance Win32_OperatingSystem).Caption" 2>/dev/null | tr -d '\r' | sed '/^[[:space:]]*$/d' | head -n 1)
            fi
            [[ -n "$pretty" ]] || pretty="Windows ($uname_s)"
            ;;
        Darwin)
            pretty=$(sw_vers -productName 2>/dev/null || true)
            local pv
            pv=$(sw_vers -productVersion 2>/dev/null || true)
            [[ -n "$pv" ]] && pretty="$pretty $pv"
            ;;
        Linux)
            if [[ -r /etc/os-release ]]; then
                pretty=$(sed -n 's/^PRETTY_NAME=//p' /etc/os-release | head -n 1 | tr -d '"')
            fi
            [[ -n "$pretty" ]] || pretty="$uname_s"
            ;;
        *)
            pretty="$uname_s"
            ;;
    esac

    kv "系统" "${pretty:-$NA}"
    kv "内核" "$uname_r"
    kv "架构" "$uname_m"
    kv "glibc" "$(get_glibc_version)"
}

print_memory() {
    section "内存大小"
    local mem="" uname_s b
    uname_s=$(uname -s 2>/dev/null || true)
    case "$uname_s" in
        Linux)
            if [[ -r /proc/meminfo ]]; then
                mem=$(awk '/^MemTotal:/ {printf "%.2f GB (%d kB)", $2/1024/1024, $2}' /proc/meminfo)
            elif have free; then
                mem=$(free -h 2>/dev/null | awk '/^Mem:/ {print $2}')
            fi
            ;;
        Darwin)
            b=$(sysctl -n hw.memsize 2>/dev/null || true)
            [[ -n "$b" ]] && mem=$(awk -v b="$b" 'BEGIN {printf "%.2f GB", b/1024/1024/1024}')
            ;;
        MINGW*|MSYS*|CYGWIN*)
            if have powershell.exe; then
                b=$(powershell.exe -NoProfile -Command "[math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory/1GB,2)" 2>/dev/null | tr -d '\r' | sed '/^[[:space:]]*$/d' | head -n 1)
                [[ -n "$b" ]] && mem="$b GB"
            fi
            if [[ -z "$mem" ]] && have wmic.exe; then
                b=$(wmic.exe computersystem get TotalPhysicalMemory /value 2>/dev/null | tr -d '\r' | sed -n 's/.*=//p' | head -n 1)
                [[ -n "$b" ]] && mem=$(awk -v b="$b" 'BEGIN {printf "%.2f GB", b/1024/1024/1024}')
            fi
            ;;
    esac
    kv "物理内存" "${mem:-$NA}"
}

print_cpu() {
    section "CPU 信息"
    local model="" logical="" physical="" uname_s ps
    uname_s=$(uname -s 2>/dev/null || true)
    case "$uname_s" in
        Linux)
            if [[ -r /proc/cpuinfo ]]; then
                model=$(sed -n 's/^model name[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -n 1)
                [[ -n "$model" ]] || model=$(sed -n 's/^Hardware[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -n 1)
                physical=$(sed -n 's/^cpu cores[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -n 1)
            fi
            if have nproc; then
                logical=$(nproc 2>/dev/null || true)
            elif have getconf; then
                logical=$(getconf _NPROCESSORS_ONLN 2>/dev/null || true)
            fi
            ;;
        Darwin)
            model=$(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)
            logical=$(sysctl -n hw.ncpu 2>/dev/null || true)
            physical=$(sysctl -n hw.physicalcpu 2>/dev/null || true)
            ;;
        MINGW*|MSYS*|CYGWIN*)
            if have powershell.exe; then
                ps='(Get-CimInstance Win32_Processor | Select-Object -First 1).Name'
                model=$(powershell.exe -NoProfile -Command "$ps" 2>/dev/null | tr -d '\r' | sed '/^[[:space:]]*$/d' | head -n 1)
                ps='(Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors'
                logical=$(powershell.exe -NoProfile -Command "$ps" 2>/dev/null | tr -d '\r' | sed '/^[[:space:]]*$/d' | head -n 1)
                ps='(Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfCores -Sum).Sum'
                physical=$(powershell.exe -NoProfile -Command "$ps" 2>/dev/null | tr -d '\r' | sed '/^[[:space:]]*$/d' | head -n 1)
            fi
            ;;
    esac
    kv "型号" "${model:-$NA}"
    kv "逻辑核心" "${logical:-$NA}"
    kv "物理核心" "${physical:-$NA}"
}

# ---------- 主流程 ----------

print_system
print_memory
print_cpu

section "gcc 版本"
collect_bins gcc gcc
report_versions gcc

section "g++ 版本"
collect_bins g++ g++
report_versions g++

section "cmake 版本"
collect_bins cmake cmake cmake3
report_versions cmake

section "Qt 版本"
collect_bins qt qmake qmake-qt5 qmake-qt6 qmake6
if (( ${#BINS[@]} == 0 )) && have pkg-config; then
    found=0
    for mod in Qt6Core Qt5Core; do
        v=$(pkg-config --modversion "$mod" 2>/dev/null | head -n 1 | tr -d '\r')
        if [[ -n "$v" ]]; then
            printf '[%d] pkg-config: %s\n' "$((found + 1))" "$mod"
            printf '    版本: %s\n' "$v"
            found=$((found + 1))
        fi
    done
    if (( found == 0 )); then
        kv "版本" "$NA"
    fi
else
    report_versions qt
fi
