//! 脚本嵌入层：把构建/文档脚本在编译期用 include_str! 编进 exe，
//! 运行时释放到 %TEMP%/BuildTools/embedded/，重建出脚本期望的目录结构。
//!
//! 为什么必须重建目录结构：
//!   · PowerShell 脚本靠 `$PSScriptRoot/..` 定位 config/ 与 dot-source 同级脚本
//!   · Python 脚本靠 `__file__` 上溯定位 config/api_config.json
//!   只释放单个脚本会让这些相对路径全部失效。
//!
//! 覆盖策略：仓库里的配置文件若仍存在优先用仓库版（用户改 paths.json 立刻生效），
//! 仓库不可用时才用编译期嵌入的副本 —— 这样 exe 既能自包含，又不锁死配置。

use std::path::{Path, PathBuf};

/// buildOXiAll.ps1 及其 dot-source 依赖链。
/// 少释放任意一个都会在运行期报「找不到 xxx.ps1」。
const PS_FILES: &[(&str, &str)] = &[
    ("buildOXiAll.ps1", include_str!("../../ps/buildOXiAll.ps1")),
    ("OXi.ps1", include_str!("../../ps/OXi.ps1")),
    ("copyUtils.ps1", include_str!("../../ps/copyUtils.ps1")),
    ("fileUtils.ps1", include_str!("../../ps/fileUtils.ps1")),
    ("BuildUtils.ps1", include_str!("../../ps/BuildUtils.ps1")),
    ("env_paths.ps1", include_str!("../../ps/env_paths.ps1")),
    ("BuildWin.ps1", include_str!("../../ps/BuildWin.ps1")),
    ("BuildAndroid.ps1", include_str!("../../ps/BuildAndroid.ps1")),
    ("BuildDemo.ps1", include_str!("../../ps/BuildDemo.ps1")),
];

/// genSDKAPI.py 及其 Python 依赖。
const PY_FILES: &[(&str, &str)] = &[
    ("genSDKAPI.py", include_str!("../../py/genSDKAPI.py")),
    (
        "utils/fileUtils.py",
        include_str!("../../py/utils/fileUtils.py"),
    ),
];

/// WSL 侧构建脚本：env_paths.ps1 用 `$WslBuildScript` 指向它。
const SH_FILES: &[(&str, &str)] = &[
    ("buildOXiAll.sh", include_str!("../../shell/buildOXiAll.sh")),
    ("env_paths.sh", include_str!("../../shell/env_paths.sh")),
];

/// 配置文件：编译期副本，只在仓库不可用时兜底。
const CFG_FILES: &[(&str, &str)] = &[
    ("paths.json", include_str!("../../config/paths.json")),
    ("api_config.json", include_str!("../../config/api_config.json")),
    ("sdk_config.json", include_str!("../../config/sdk_config.json")),
];

/// 嵌入脚本的释放根目录。
pub fn stage_dir() -> PathBuf {
    std::env::temp_dir().join("BuildTools").join("embedded")
}

/// 把编译期嵌入的脚本释放到临时目录，返回释放根目录。
///
/// `repo_root` 为当前定位到的 script 仓库根；其中的配置文件若存在则优先使用，
/// 保证用户改 config/paths.json 后无需重编译 exe 即可生效。
pub fn stage(repo_root: Option<&Path>) -> Result<PathBuf, String> {
    let root = stage_dir();
    let dirs = ["ps", "py", "py/utils", "shell", "config"];
    for d in dirs {
        std::fs::create_dir_all(root.join(d))
            .map_err(|e| format!("创建嵌入脚本目录 {} 失败：{e}", root.join(d).display()))?;
    }

    // 脚本：始终用嵌入版（这是"脚本编进 exe"的核心）
    for (name, content) in PS_FILES {
        write_if_changed(&root.join("ps").join(name), content)?;
    }
    for (name, content) in PY_FILES {
        write_if_changed(&root.join("py").join(name), content)?;
    }
    for (name, content) in SH_FILES {
        write_if_changed(&root.join("shell").join(name), content)?;
    }

    // 配置：仓库版优先，嵌入版兜底
    for (name, content) in CFG_FILES {
        let repo_copy = repo_root.map(|r| r.join("config").join(name));
        let target = root.join("config").join(name);
        if let Some(src) = repo_copy.as_ref().filter(|p| p.is_file()) {
            let bytes = std::fs::read(src)
                .map_err(|e| format!("读取配置 {} 失败：{e}", src.display()))?;
            write_bytes_if_changed(&target, &bytes)?;
        } else {
            write_if_changed(&target, content)?;
        }
    }

    Ok(root)
}

/// 内容相同就不重写：保持时间戳稳定，也避免无谓的磁盘 IO。
fn write_if_changed(path: &Path, content: &str) -> Result<(), String> {
    write_bytes_if_changed(path, content.as_bytes())
}

fn write_bytes_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(old) = std::fs::read(path) {
        if old == bytes {
            return Ok(());
        }
    }
    std::fs::write(path, bytes)
        .map_err(|e| format!("写入嵌入脚本 {} 失败：{e}", path.display()))
}

/// 释放后的 PowerShell 主脚本路径。
pub fn build_script(root: &Path) -> PathBuf {
    root.join("ps").join("buildOXiAll.ps1")
}

/// 释放后的 Python 文档脚本路径。
pub fn api_script(root: &Path) -> PathBuf {
    root.join("py").join("genSDKAPI.py")
}

/// 释放后的 Python 脚本目录（PYTHONPATH 需要指向这里才能 import utils）。
pub fn py_dir(root: &Path) -> PathBuf {
    root.join("py")
}
