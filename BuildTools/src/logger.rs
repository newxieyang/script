//! 文件日志：把界面输出同步落盘到仓库根的 `OXi_buildTools.log`。
//!
//! 轮转规则：写入前若「当前大小 + 本行大小」超过 5MB，就把当前文件另存为
//! `OXi_buildTools_月-日-时-分.log`，再新建空的 `OXi_buildTools.log` 继续写。
//! 写盘失败只回传错误、不影响界面（由调用方忽略或打印）。

use crate::runner::{Line, Stream};

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 主日志文件名
pub const LOG_NAME: &str = "OXi_buildTools.log";
/// 触发轮转的阈值：5MB
pub const DEFAULT_LIMIT: u64 = 5 * 1024 * 1024;

pub struct FileLogger {
    path: PathBuf,
    limit: u64,
}

impl FileLogger {
    /// 在 `dir` 下写主日志，使用 5MB 阈值。
    pub fn new(dir: &Path) -> Self {
        Self::with_limit(dir, DEFAULT_LIMIT)
    }

    /// 仅供测试/特殊场景自定义阈值。
    pub fn with_limit(dir: &Path, limit: u64) -> Self {
        Self {
            path: dir.join(LOG_NAME),
            limit,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 写一行 `HH:MM:SS [INFO|ERR] 文本`。写入前按需轮转。
    pub fn append(&self, line: &Line) -> io::Result<()> {
        let level = if line.stream == Stream::Out {
            "INFO"
        } else {
            "ERR "
        };
        let mut buf = String::with_capacity(line.text.len() + 32);
        buf.push_str(&line.time);
        buf.push_str(" [");
        buf.push_str(level);
        buf.push_str("] ");
        buf.push_str(&line.text);
        buf.push('\n');
        self.write_bytes(buf.as_bytes())
    }

    fn write_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        if let Ok(meta) = fs::metadata(&self.path) {
            // 空文件不轮转（防止单行本身就超过阈值时反复 rename 空文件）
            if meta.len() > 0 && meta.len().saturating_add(bytes.len() as u64) > self.limit {
                // 轮转失败不阻断写入：最多是这次没另存成功，日志仍进主文件
                if let Err(e) = self.rotate() {
                    eprintln!("[日志轮转失败] {e}");
                }
            }
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        file.write_all(bytes)
    }

    /// 把当前主日志另存为带时间戳的名字。
    fn rotate(&self) -> io::Result<PathBuf> {
        let dest = self.rotate_dest(&local_stamp());
        fs::rename(&self.path, &dest)?;
        Ok(dest)
    }

    /// 轮转目标路径；同一分钟内重复轮转时追加 `_2`、`_3` 避免覆盖。
    fn rotate_dest(&self, stamp: &str) -> PathBuf {
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let stem = format!("OXi_buildTools_{stamp}");
        let mut dest = dir.join(format!("{stem}.log"));
        let mut n = 2;
        while dest.exists() {
            dest = dir.join(format!("{stem}_{n}.log"));
            n += 1;
        }
        dest
    }
}

/// 本地东八区时间戳 `月-日-时-分`，用于轮转文件名。
fn local_stamp() -> String {
    const TZ_OFFSET_SECS: u64 = 8 * 3600;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        + TZ_OFFSET_SECS;
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let (_, month, day) = civil_from_days(days);
    format!("{month:02}-{day:02}-{:02}-{:02}", sod / 3600, (sod / 60) % 60)
}

/// 把「自 1970-01-01 起的天数」转成公历 (年, 月, 日)。
/// 用 Howard Hinnant 的 civil_from_days 算法，避免引入 chrono 依赖。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (y + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

/// 统一落盘入口：写失败只打印到 stderr，绝不影响界面日志。
pub(crate) fn persist(logger: &FileLogger, line: &Line) {
    if let Err(e) = logger.append(line) {
        eprintln!("[日志写入失败] {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxi_log_test_{tag}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn civil_date_known_values() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(365), (1971, 1, 1));
    }

    #[test]
    fn local_stamp_format() {
        let s = local_stamp();
        let parts: Vec<&str> = s.split('-').collect();
        assert_eq!(parts.len(), 4, "时间戳应为 月-日-时-分，实际 {s}");
        assert!(parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit())));
    }

    #[test]
    fn rotates_when_over_limit() {
        let dir = unique_dir("rotate");
        let logger = FileLogger::with_limit(&dir, 16);

        // 先写满（10 字节），下一行必超过 16 → 触发轮转
        fs::write(logger.path(), b"0123456789").unwrap();
        logger.append(&Line::new(Stream::Out, "hello")).unwrap();

        let archived: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p != logger.path())
            .collect();
        assert_eq!(archived.len(), 1, "应产生一个带时间戳的归档");
        assert!(archived[0].file_name().unwrap().to_string_lossy().starts_with("OXi_buildTools_"));
        assert_eq!(fs::read(&archived[0]).unwrap(), b"0123456789");
        assert!(fs::read_to_string(logger.path()).unwrap().contains("hello"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_rotate_on_empty_file() {
        let dir = unique_dir("empty");
        let logger = FileLogger::with_limit(&dir, 4);
        // 单行超过阈值，但文件是空的：不应轮转，直接写入
        logger.append(&Line::new(Stream::Err, "a long line")).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert!(fs::read_to_string(logger.path()).unwrap().contains("a long line"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
