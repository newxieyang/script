#!/usr/bin/env bash
# =============================================================================
# import_loong_3rd.sh —— 把龙芯真机编译的第三方库包导入 D:\git\3rd
# （在 Windows Git Bash 里运行）
#
# 用法：bash D:/git/oxi/script/shell/loongarch/import_loong_3rd.sh <loong3rd_*.tar.gz>
#
# 导入布局（与 oxiscansdk/system.cmake 的路径约定一致）：
#   D:/git/3rd/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so（单个无版本号 ELF）
#   D:/git/3rd/onnxruntime-1.25.1/include/...
#   D:/git/3rd/onnxruntime-1.25.1/lib/Linux/loongarch64/libonnxruntime.so（+版本文件）
#
# 导入完成后重新执行“龙芯构建”即可自动编译 FAPAlgo 算法库。
# =============================================================================
set -euo pipefail

THIRD="${THIRD:-D:/git/3rd}"
TGZ="${1:-}"
[ -n "$TGZ" ] && [ -f "$TGZ" ] || { echo "用法: $0 <loong3rd_*.tar.gz>"; exit 1; }

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "== 解包 $TGZ =="
tar xzf "$TGZ" -C "$tmp"

echo "== 校验 ELF 架构（必须是 LoongArch, e_machine=258）=="
python - "$tmp"/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so \
         "$tmp"/onnxruntime-1.25.1/lib/Linux/loongarch64/libonnxruntime.so <<'PY'
import sys, struct
bad = []
for p in sys.argv[1:]:
    with open(p, 'rb') as f:
        h = f.read(20)
    if h[:4] != b'\x7fELF':
        print('FAIL(非ELF) ' + p)
        bad.append(p)
        continue
    mach = struct.unpack('<H', h[18:20])[0]
    tag = 'OK  ' if mach == 258 else 'FAIL'
    print('%s %s  e_machine=%d' % (tag, p, mach))
    if mach != 258:
        bad.append(p)
sys.exit(1 if bad else 0)
PY

echo "== 导入到 $THIRD =="
mkdir -p "$THIRD/libOpenCV460/lib/Linux/loongarch64" "$THIRD/onnxruntime-1.25.1"
# 清掉旧的带版本号 OpenCV 文件（.so.4.6 / .so.4.6.0），保证目录里只留单个 libopencv_world.so
rm -f "$THIRD/libOpenCV460/lib/Linux/loongarch64"/libopencv_world.so.*
cp -f "$tmp"/libOpenCV460/lib/Linux/loongarch64/* "$THIRD/libOpenCV460/lib/Linux/loongarch64/"
cp -a "$tmp"/onnxruntime-1.25.1/. "$THIRD/onnxruntime-1.25.1/"

echo
echo "== 导入结果 =="
ls -l "$THIRD/libOpenCV460/lib/Linux/loongarch64/"
ls -l "$THIRD/onnxruntime-1.25.1/lib/Linux/loongarch64/"
echo
echo "完成。现在重新执行 OXiTools 的“龙芯构建”：会自动检测到龙芯版"
echo "OpenCV/ONNX，编译并回传 libFAPAlgo.so（算法库）。"
